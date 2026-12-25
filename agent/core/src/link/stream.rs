//! A proven connection (tls.rs) that carries bytes instead of lines, both
//! ways at once: a phone's visit to an app of its home (card 10.4). The TLS is
//! one state for both directions, so it is locked for as long as it works on
//! bytes that are here, and never while the network is waited for.

use std::io::{self, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use super::tls::Tls;
use crate::net::Sock;
use crate::util::LockExt;

/// How long a cut may take to say goodbye.
const BYE: Duration = Duration::from_millis(50);

/// A handle on it; a clone is another one on the same connection.
#[derive(Clone)]
pub struct Stream(Arc<Inner>);

struct Inner {
    tls: Mutex<rustls::Connection>,
    /// Held from the bytes' making to their sending, so that they go out in
    /// order.
    out: Mutex<Sock>,
    from: Mutex<From>,
    sock: Sock,
}

/// What came and the TLS has not been given yet: it takes no more than it can
/// hold opened.
struct From {
    sock: Sock,
    came: Vec<u8>,
    given: usize,
}

impl Stream {
    /// What was read of it before has to be whole lines (`Tls::into_parts`).
    pub fn new(tls: Tls) -> io::Result<Self> {
        let (tls, sock) = tls.into_parts()?;
        Ok(Self(Arc::new(Inner {
            tls: Mutex::new(tls),
            out: Mutex::new(sock.try_clone()?),
            from: Mutex::new(From {
                sock: sock.try_clone()?,
                came: vec![0; 16 * 1024],
                given: 16 * 1024,
            }),
            sock,
        })))
    }

    pub fn set_read_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        self.0.sock.set_read_timeout(d)
    }
    pub fn set_write_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        self.0.sock.set_write_timeout(d)
    }

    /// `Both` is a cut: it does not wait for the other side to read.
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        let bye = |tls: &mut rustls::Connection| {
            tls.send_close_notify();
            Ok(0)
        };
        match how {
            Shutdown::Read => {}
            Shutdown::Write => {
                self.send(self.0.out.lock_ok(), bye)?;
            }
            Shutdown::Both => {
                if let Ok(out) = self.0.out.try_lock() {
                    let _ = self.0.sock.set_write_timeout(Some(BYE));
                    let _ = self.send(out, bye);
                }
            }
        }
        self.0.sock.shutdown(how)
    }

    /// Works on the TLS, and sends what it has to say then.
    fn send(
        &self,
        mut out: MutexGuard<Sock>,
        work: impl FnOnce(&mut rustls::Connection) -> io::Result<usize>,
    ) -> io::Result<usize> {
        let mut bytes = Vec::new();
        let done = {
            let mut tls = self.0.tls.lock_ok();
            let done = work(&mut tls)?;
            while tls.wants_write() {
                tls.write_tls(&mut bytes)?;
            }
            done
        };
        out.write_all(&bytes)?;
        Ok(done)
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let part = &buf[..buf.len().min(16 * 1024)];
        self.send(self.0.out.lock_ok(), |tls| tls.writer().write(part))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut from = self.0.from.lock_ok();
        let from = &mut *from;
        loop {
            match self.0.tls.lock_ok().reader().read(buf) {
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                // An end the other side did not say is a connection cut.
                read => return read,
            }
            if from.given == from.came.len() {
                from.came.resize(16 * 1024, 0);
                let n = from.sock.read(&mut from.came);
                from.came.truncate(n.as_ref().map_or(0, |n| *n));
                from.given = 0;
                n?;
            }
            let says = {
                let mut tls = self.0.tls.lock_ok();
                // Nothing is an end, and the TLS is told that too.
                from.given += tls.read_tls(&mut &from.came[from.given..])?;
                tls.process_new_packets()
                    .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
                tls.wants_write()
            };
            if says {
                self.send(self.0.out.lock_ok(), |_| Ok(0))?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::{digest, Identity};
    use crate::link::tls::{server_config, Client};
    use std::net::{TcpListener, TcpStream};

    fn pair() -> (Stream, Stream) {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let (home, phone) = (Identity::generate(), Identity::generate());
        let within = Duration::from_secs(10);
        let config = server_config(&home).unwrap();
        let at = door.local_addr().unwrap();
        let there = std::thread::spawn(move || {
            Tls::server(door.accept().unwrap().0, config, within).unwrap()
        });
        let client = Client::new(&phone).unwrap();
        let sock = TcpStream::connect(at).unwrap();
        let pin = digest(home.public_key().as_bytes());
        let Ok(here) = client.connect(sock, pin, within) else {
            panic!("no connection");
        };
        let there = there.join().unwrap();
        (Stream::new(here).unwrap(), Stream::new(there).unwrap())
    }

    /// Both ways at once, more than any buffer holds, whole and to the end.
    #[test]
    fn it_carries_both_ways_at_once_and_ends_each_by_itself() {
        let (a, b) = pair();
        const PARTS: usize = 2000;
        std::thread::scope(|s| {
            for (one, own) in [(&a, 1u8), (&b, 2)] {
                let (mut to, mut from) = (one.clone(), one.clone());
                s.spawn(move || {
                    for _ in 0..PARTS {
                        to.write_all(&[own; 10_000]).unwrap();
                    }
                    to.shutdown(Shutdown::Write).unwrap();
                });
                s.spawn(move || {
                    let mut all = Vec::new();
                    from.read_to_end(&mut all).unwrap();
                    assert_eq!(all.len(), PARTS * 10_000);
                    assert!(all.iter().all(|b| *b == 3 - own));
                });
            }
        });
    }

    /// The other side reads nothing, and a write waits for it.
    #[test]
    fn a_cut_does_not_wait() {
        let (a, _b) = pair();
        let mut to = a.clone();
        let writes = std::thread::spawn(move || while to.write_all(&[1; 16_000]).is_ok() {});
        std::thread::sleep(Duration::from_millis(300));
        let since = std::time::Instant::now();
        let _ = a.shutdown(Shutdown::Both);
        writes.join().unwrap();
        assert!(since.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_cut_is_not_an_end() {
        let (mut a, b) = pair();
        b.0.sock.shutdown(Shutdown::Both).unwrap();
        assert!(a.read(&mut [0; 8]).is_err());
    }
}
