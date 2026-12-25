//! Byte relay for a single private HTTP service. It has no service
//! discovery, secret, path mapping, or choice of upstream. The controller
//! checks the authority and origin. Legacy verifies the ingress proof.
use std::{io, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, UnixStream},
    sync::Semaphore,
    time::{sleep, timeout},
};
pub(crate) const SOCKET: &str = "/run/web/web.sock";
/// A relay that moves no byte either way for this long is closed, so a
/// client that connects and goes quiet frees its slot. The controller's web
/// adapter answers one request per connection, refuses headers slower than
/// 5 s and a handler slower than 25 s, and serves no event stream that idles
/// (no SSE or long poll goes through it): a live response always moves bytes
/// well inside this.
const IDLE: Duration = Duration::from_secs(120);

/// The container's health check for the relay's upstream: one real request
/// through the web socket. The Host is `DAEDALUS_WEB_HOST` when the
/// container is given it, and the controller then forwards the request to the
/// app's `/api/healthz`; otherwise a placeholder, which the adapter refuses
/// with 421 before routing, still proving that it accepts and answers. Any
/// HTTP answer below 500 passes.
pub(crate) fn check() -> io::Result<()> {
    let host = std::env::var("DAEDALUS_WEB_HOST").unwrap_or_else(|_| "edge-check.invalid".into());
    probe(std::path::Path::new(SOCKET), &host)
}

fn probe(socket: &std::path::Path, host: &str) -> io::Result<()> {
    use std::io::{Read, Write};
    if host.is_empty() || !host.bytes().all(|c| c.is_ascii_graphic()) {
        return Err(io::Error::other("invalid web host"));
    }
    let mut stream = std::os::unix::net::UnixStream::connect(socket)?;
    let limit = Some(Duration::from_secs(2));
    stream.set_read_timeout(limit)?;
    stream.set_write_timeout(limit)?;
    write!(
        stream,
        "GET /api/healthz HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )?;
    let mut head = [0u8; 12];
    stream.read_exact(&mut head)?;
    let status = std::str::from_utf8(&head)
        .ok()
        .and_then(|h| h.strip_prefix("HTTP/1.1 ").or(h.strip_prefix("HTTP/1.0 ")))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| io::Error::other("web adapter: not an HTTP answer"))?;
    if (100..500).contains(&status) {
        Ok(())
    } else {
        Err(io::Error::other(format!("web adapter answered {status}")))
    }
}

pub fn run() -> io::Result<()> {
    carry(SOCKET, 64, IDLE)
}

/// Carries every connection to this container's port to one socket of the
/// controller, `slots` at once.
pub(crate) fn carry(socket: &'static str, slots: usize, idle: Duration) -> io::Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(serve(socket, slots, idle))
}

async fn serve(socket: &'static str, slots: usize, idle: Duration) -> io::Result<()> {
    let listener = TcpListener::bind(("0.0.0.0", 8080)).await?;
    let slots = Arc::new(Semaphore::new(slots));
    loop {
        // An accept error (EMFILE, ENFILE, ENOBUFS, a reset connection) is
        // about one connection or a passing shortage, never the listener:
        // wait a moment and accept again rather than end the relay.
        let mut client = match listener.accept().await {
            Ok((client, _)) => client,
            Err(error) => {
                eprintln!("ingress accept failed: {error}");
                sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            continue;
        };
        tokio::spawn(async move {
            let _slot = slot;
            let _ = timeout(Duration::from_secs(3600), async {
                let mut upstream = UnixStream::connect(socket).await?;
                relay(&mut client, &mut upstream, idle).await
            })
            .await;
        });
    }
}

/// Copies both ways until both sides have ended, or until no byte has moved
/// in either direction for `idle` (a write that cannot finish in `idle`
/// counts as no progress too); then fails with `TimedOut`.
pub(crate) async fn relay<A, B>(a: &mut A, b: &mut B, idle: Duration) -> io::Result<()>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    let (mut a_read, mut a_write) = tokio::io::split(a);
    let (mut b_read, mut b_write) = tokio::io::split(b);
    let (mut a_buf, mut b_buf) = (vec![0u8; 16 * 1024], vec![0u8; 16 * 1024]);
    let (mut a_open, mut b_open) = (true, true);
    let stalled = || io::Error::from(io::ErrorKind::TimedOut);
    while a_open || b_open {
        tokio::select! {
            read = a_read.read(&mut a_buf), if a_open => {
                let n = read?;
                let write = async {
                    if n == 0 {
                        a_open = false;
                        b_write.shutdown().await
                    } else {
                        b_write.write_all(&a_buf[..n]).await
                    }
                };
                timeout(idle, write).await.map_err(|_| stalled())??;
            }
            read = b_read.read(&mut b_buf), if b_open => {
                let n = read?;
                let write = async {
                    if n == 0 {
                        b_open = false;
                        a_write.shutdown().await
                    } else {
                        a_write.write_all(&b_buf[..n]).await
                    }
                };
                timeout(idle, write).await.map_err(|_| stalled())??;
            }
            () = sleep(idle) => return Err(stalled()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::relay;
    use std::{io, time::Duration};
    use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};

    const IDLE: Duration = Duration::from_millis(200);

    #[tokio::test]
    async fn keeps_a_stream_that_moves_bytes_past_the_idle_limit() {
        let (mut client, mut client_end) = duplex(1024);
        let (mut upstream_end, mut upstream) = duplex(1024);
        let task =
            tokio::spawn(async move { relay(&mut client_end, &mut upstream_end, IDLE).await });
        client.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
        let mut request = [0u8; 18];
        upstream.read_exact(&mut request).await.unwrap();
        assert_eq!(&request, b"GET / HTTP/1.1\r\n\r\n");
        // Ten chunks 100 ms apart: a second in all, five times the limit.
        for _ in 0..10 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            upstream.write_all(b"data: x\n\n").await.unwrap();
            let mut event = [0u8; 9];
            client.read_exact(&mut event).await.unwrap();
            assert_eq!(&event, b"data: x\n\n");
        }
        upstream.shutdown().await.unwrap();
        client.shutdown().await.unwrap();
        let mut rest = Vec::new();
        client.read_to_end(&mut rest).await.unwrap();
        assert!(rest.is_empty());
        task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn closes_a_quiet_relay() {
        let (_client, mut client_end) = duplex(1024);
        let (mut upstream_end, _upstream) = duplex(1024);
        let started = std::time::Instant::now();
        let ended = relay(&mut client_end, &mut upstream_end, IDLE).await;
        assert_eq!(ended.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn closes_a_client_left_half_open_after_the_answer() {
        let (mut client, mut client_end) = duplex(1024);
        let (mut upstream_end, mut upstream) = duplex(1024);
        let task =
            tokio::spawn(async move { relay(&mut client_end, &mut upstream_end, IDLE).await });
        upstream.write_all(b"HTTP/1.1 421\r\n\r\n").await.unwrap();
        upstream.shutdown().await.unwrap();
        let mut answer = Vec::new();
        client.read_to_end(&mut answer).await.unwrap();
        assert_eq!(answer, b"HTTP/1.1 421\r\n\r\n");
        // The client never ends its side: the slot is freed anyway.
        let ended = tokio::time::timeout(Duration::from_secs(2), task).await;
        let kind = ended.unwrap().unwrap().unwrap_err().kind();
        assert_eq!(kind, io::ErrorKind::TimedOut);
    }

    #[test]
    fn the_health_probe_asks_the_web_socket_and_reads_its_status() {
        use std::io::{Read, Write};
        let dir = std::env::temp_dir().join(format!("edge-probe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("web.sock");
        let _ = std::fs::remove_file(&socket);
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let answers: [&[u8]; 4] = [
            b"HTTP/1.1 200 OK\r\n\r\n",
            b"HTTP/1.1 421 Misdirected Request\r\n\r\n",
            b"HTTP/1.1 502 Bad Gateway\r\n\r\n",
            b"SSH-2.0-nope\r\n",
        ];
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for answer in answers {
                let (mut peer, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut byte = [0u8; 1];
                while !request.ends_with(b"\r\n\r\n") {
                    peer.read_exact(&mut byte).unwrap();
                    request.push(byte[0]);
                }
                peer.write_all(answer).unwrap();
                requests.push(String::from_utf8(request).unwrap());
            }
            requests
        });
        assert!(super::probe(&socket, "box.example.test").is_ok());
        assert!(super::probe(&socket, "edge-check.invalid").is_ok());
        assert!(super::probe(&socket, "box.example.test").is_err());
        assert!(super::probe(&socket, "box.example.test").is_err());
        let requests = server.join().unwrap();
        assert_eq!(
            requests[0],
            "GET /api/healthz HTTP/1.1\r\nHost: box.example.test\r\nConnection: close\r\n\r\n"
        );
        assert!(super::probe(&socket, "a\r\nX: y").is_err());
        assert!(super::probe(&dir.join("absent.sock"), "box.example.test").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
