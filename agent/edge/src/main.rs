//! Service adapters run here. Until the first adapter lands, the only
//! traffic is a readiness probe on a dedicated, read-only socket mount.
#![forbid(unsafe_code)]
use std::{io, os::unix::net::UnixStream, time::Duration};
fn check() -> io::Result<()> {
    let stream = UnixStream::connect("/run/edge/core.sock")?;
    let timeout = Some(Duration::from_secs(2));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    daedalus_edge_protocol::probe(stream)
}
fn main() -> io::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--check") {
        return check();
    }
    let mut previous = None;
    loop {
        let result = check();
        if previous != Some(result.is_ok()) {
            match &result {
                Ok(()) => eprintln!("controller connected"),
                Err(err) => eprintln!("controller unavailable: {err}"),
            }
            previous = Some(result.is_ok());
        }
        std::thread::sleep(Duration::from_secs(if result.is_ok() { 30 } else { 5 }));
    }
}
