//! One service, no inbound network listener. Only the trusted launcher
//! mounts the private peer and credential. Requests have no arguments.
use super::outbound::{indexer, IndexerRead};
use std::{
    io::{self, Read},
    net::SocketAddrV4,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    time::timeout,
};

fn mounted(path: &str) -> io::Result<String> {
    let mut value = String::new();
    std::fs::File::open(path)?
        .take(130)
        .read_to_string(&mut value)?;
    if value.len() > 129 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(value.strip_suffix('\n').unwrap_or(&value).to_owned())
}

fn binding(peer: &str, key: &str) -> io::Result<SocketAddrV4> {
    let addr: SocketAddrV4 = peer.parse().map_err(|_| io::ErrorKind::InvalidData)?;
    if !addr.ip().is_private()
        || addr.port() == 0
        || key.len() != 32
        || !key.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(addr)
}

pub(super) const SOCKET: &str = "/run/queries/indexer.sock";

fn config() -> io::Result<(SocketAddrV4, String)> {
    let key = mounted("/run/binding/prowlarr-key")?;
    let addr = binding(&mounted("/run/binding/prowlarr-peer")?, &key)?;
    Ok((addr, key))
}

// A single slot per immutable peer and key. Only validated, projected
// bytes survive. A short lifetime covers adjacent polls too.
#[derive(Default)]
struct Batch(tokio::sync::Mutex<Option<(Instant, Arc<[u8]>)>>);

pub(super) fn daemon() -> io::Result<()> {
    let (addr, key) = config()?;
    let key = Arc::new(key);
    let batch = Arc::new(Batch::default());
    super::listener::listen(SOCKET, 2, Duration::from_secs(5), move |client| {
        let key = key.clone();
        let batch = batch.clone();
        async move { serve(client, addr, &key, batch).await }
    })
}

pub(super) fn run() -> io::Result<()> {
    let (addr, key) = config()?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            timeout(Duration::from_secs(5), async {
                let client = UnixStream::connect(SOCKET).await?;
                serve(client, addr, &key, Arc::default()).await
            })
            .await
            .map_err(|_| io::ErrorKind::TimedOut)?
        })
}

#[derive(serde::Deserialize)]
#[serde(tag = "operation", deny_unknown_fields)]
enum ReadRequest {
    #[serde(rename = "media.indexer.prowlarr.v1")]
    Prowlarr {},
}

async fn serve(
    mut client: UnixStream,
    addr: SocketAddrV4,
    key: &str,
    batch: Arc<Batch>,
) -> io::Result<()> {
    let mut frame = [0; 128];
    let size = client.read_u8().await? as usize;
    let data = frame.get_mut(..size).ok_or(io::ErrorKind::InvalidInput)?;
    client.read_exact(data).await?;
    let _: ReadRequest = serde_json::from_slice(data).map_err(|_| io::ErrorKind::InvalidInput)?;

    let load = async {
        let mut slot = batch.0.lock().await;
        if let Some((completed, reply)) = slot.as_ref() {
            if completed.elapsed() < Duration::from_secs(2) {
                return Ok(reply.clone());
            }
        }
        *slot = None;
        use IndexerRead::*;
        let read = |op| async move {
            timeout(Duration::from_secs(2), indexer(addr, key, op))
                .await
                .ok()
                .flatten()
        };
        let (a, b, c, d) = tokio::join!(read(Status), read(Health), read(Stats), read(Indexers));
        let projected = daedalus_queries::service::indexer::project(
            a.as_deref(),
            b.as_deref(),
            c.as_deref(),
            d.as_deref(),
        )
        .ok_or(io::ErrorKind::InvalidData)?;
        let reply = serde_json::to_vec(&projected).map_err(|_| io::ErrorKind::InvalidData)?;
        if reply
            .windows(key.len())
            .any(|w| w.eq_ignore_ascii_case(key.as_bytes()))
        {
            return Err(io::ErrorKind::InvalidData);
        }
        let reply: Arc<[u8]> = reply.into();
        *slot = Some((Instant::now(), reply.clone()));
        Ok(reply)
    };
    let reply = tokio::select! {
        biased;
        _=client.read_u8()=>return Err(io::ErrorKind::ConnectionAborted.into()),
        data=load=>data?,
    };
    client.write_all(&reply).await?;
    client.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    const DUMMY: &str = "00112233445566778899aabbccddeeff";
    const OP: &str = r#"{"operation":"media.indexer.prowlarr.v1"}"#;
    #[test]
    fn only_mounted_private_peers() {
        for address in [
            "127.0.0.1:9696",
            "10.0.0.1:0",
            "host:9696",
            "192.0.2.1:9696",
            "169.254.169.254:80",
        ] {
            assert!(binding(address, DUMMY).is_err())
        }
        assert!(binding("10.2.3.4:9696", DUMMY).is_ok());
        assert!(binding("10.2.3.4:9696", "").is_err());
        assert!(binding("10.2.3.4:9696", &format!("{DUMMY}\r")).is_err());
    }
    async fn start(
        listener: &TcpListener,
        op: &str,
        batch: Arc<Batch>,
    ) -> (UnixStream, tokio::task::JoinHandle<io::Result<()>>) {
        let addr = listener.local_addr().unwrap().to_string().parse().unwrap();
        let (mut reader, sock) = UnixStream::pair().unwrap();
        let task = tokio::spawn(serve(sock, addr, DUMMY, batch));
        reader.write_u8(op.len() as u8).await.unwrap();
        reader.write_all(op.as_bytes()).await.unwrap();
        (reader, task)
    }
    #[tokio::test]
    async fn reject_arguments_before_connect() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        for op in [
            r#"{"operation":"media.indexer.prowlarr.v1","port":443}"#,
            r#"{"operation":"other"}"#,
        ] {
            let (_reader, task) = start(&listener, op, Arc::default()).await;
            assert_eq!(
                task.await.unwrap().unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
        assert!(timeout(Duration::from_millis(30), listener.accept())
            .await
            .is_err());
    }
    #[tokio::test]
    async fn disconnect_cancels_every_slow_provider() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (reader, task) = start(&listener, OP, Arc::default()).await;
        let mut sockets = Vec::new();
        for _ in 0..4 {
            let (sock, _) = timeout(Duration::from_secs(1), listener.accept())
                .await
                .unwrap()
                .unwrap();
            sockets.push(sock);
        }
        drop(reader);
        assert_eq!(
            timeout(Duration::from_secs(1), task)
                .await
                .unwrap()
                .unwrap()
                .unwrap_err()
                .kind(),
            io::ErrorKind::ConnectionAborted
        );
        for mut sock in sockets {
            let mut request = Vec::new();
            timeout(Duration::from_secs(1), sock.read_to_end(&mut request))
                .await
                .unwrap()
                .unwrap();
        }
    }

    #[tokio::test]
    async fn overlapping_reads_share_one_projection_then_refresh() {
        timeout(Duration::from_secs(2), async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let batch = Arc::<Batch>::default();
            let (mut a, first) = start(&listener, OP, batch.clone()).await;
            let (mut b, second) = start(&listener, OP, batch.clone()).await;
            for _ in 0..4 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(socket.read_u8().await.unwrap());
                }
                socket
                    .write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\n\r\n")
                    .await
                    .unwrap();
            }
            first.await.unwrap().unwrap();
            second.await.unwrap().unwrap();
            let (mut left, mut right) = (Vec::new(), Vec::new());
            a.read_to_end(&mut left).await.unwrap();
            b.read_to_end(&mut right).await.unwrap();
            assert!(!left.is_empty());
            assert_eq!(left, right);
            assert!(timeout(Duration::from_millis(30), listener.accept())
                .await
                .is_err());
            let (mut cached, hit) = start(&listener, OP, batch.clone()).await;
            hit.await.unwrap().unwrap();
            let mut bytes = Vec::new();
            cached.read_to_end(&mut bytes).await.unwrap();
            assert_eq!(bytes, left);
            batch.0.lock().await.as_mut().unwrap().0 -= Duration::from_secs(2);
            let (reader, next) = start(&listener, OP, batch).await;
            let _live = listener.accept().await.unwrap();
            drop(reader);
            assert!(next.await.unwrap().is_err());
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn refuse_oversized_response() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string().parse().unwrap();
        let job = tokio::spawn(indexer(addr, DUMMY, IndexerRead::Health));
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            request.push(sock.read_u8().await.unwrap());
        }
        sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1048577\r\n\r\n")
            .await
            .unwrap();
        let _ = sock.write_all(&vec![b'x'; 1048577]).await;
        assert!(timeout(Duration::from_secs(1), job)
            .await
            .unwrap()
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn bounded_authenticated_reads() {
        for echo in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let (mut reader, task) = start(&listener, OP, Arc::default()).await;
            let mut paths = std::collections::BTreeSet::new();
            for _ in 0..4 {
                let (mut sock, _) = timeout(Duration::from_secs(1), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    assert!(request.len() < 4096);
                    request.push(sock.read_u8().await.unwrap());
                }
                let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
                assert!(request.contains(&format!("\r\nx-api-key: {DUMMY}\r\n")));
                let path = request
                    .lines()
                    .next()
                    .unwrap()
                    .strip_prefix("get /api/v1/")
                    .unwrap()
                    .strip_suffix(" http/1.1")
                    .unwrap();
                assert!(paths.insert(path.to_owned()));
                let body = match path {
                    "system/status" => r#"{"version":"1.2.3"}"#,
                    "health" if echo => {
                        r#"[{"type":"warning","message":"00112233445566778899aabbccddeeff"}]"#
                    }
                    "health" => "[]",
                    "indexerstats" => {
                        sock.write_all(b"HTTP/1.1 302 Found\r\nLocation: /elsewhere\r\nContent-Length: 0\r\n\r\n").await.unwrap();
                        continue;
                    }
                    "indexer" => r#"[{"fields":[{"value":"private"}],"enable":true}]"#,
                    _ => panic!("unexpected endpoint"),
                };
                sock.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            }
            let mut reply = String::new();
            reader.read_to_string(&mut reply).await.unwrap();
            let result = task.await.unwrap();
            if echo {
                assert!(result.is_err() && reply.is_empty());
            } else {
                result.unwrap();
                assert!(!reply.contains("private"));
                let out: serde_json::Value = serde_json::from_str(&reply).unwrap();
                assert_eq!(out["unavailable"], serde_json::json!(["stats"]));
                assert_eq!(out["data"]["counts"]["enabled"], 1);
            }
        }
    }
}
