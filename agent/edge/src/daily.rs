//! One-shot egress role. Only the private query directory is mounted.
//! One outstanding request, no inbound port, redirects, retries or credentials.
use super::outbound::{fetch, Endpoint};
use daedalus_queries::Daily;
use std::{
    io,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    time::timeout,
};

const SERVICE: &str = "prometheus:9090";

pub fn run() -> io::Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            timeout(Duration::from_secs(8), async {
                let client = UnixStream::connect("/run/queries/daily.sock").await?;
                serve(client, SERVICE).await
            })
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
        })
}

async fn serve(mut client: UnixStream, address: &str) -> io::Result<()> {
    let mut frame = [0; 16];
    client.read_exact(&mut frame).await?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs();
    let q = Daily::decode(frame, now).ok_or_else(|| io::Error::other("invalid query"))?;
    let reply = tokio::select! {
        biased;
        _=client.read_u8()=>return Err(io::Error::other("query cancelled")),
        response=fetch(address,Endpoint::Daily(q))=>response.and_then(|bytes|q.project(&bytes)).ok_or_else(||io::Error::other("metrics unavailable"))?,
    };
    client.write_all(&reply).await?;
    client.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_queries::MAX_BODY;
    use tokio::net::{TcpListener, TcpStream};
    async fn setup() -> (
        UnixStream,
        TcpStream,
        tokio::task::JoinHandle<io::Result<()>>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (mut core, reader) = UnixStream::pair().unwrap();
        let job = tokio::spawn(async move { serve(reader, &address).await });
        let end = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        core.write_all(&Daily::now(end).unwrap().encode())
            .await
            .unwrap();
        let (mut upstream, _) = timeout(Duration::from_secs(2), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(upstream.read_u8().await.unwrap());
        }
        let head = String::from_utf8(head).unwrap();
        assert!(head.starts_with(
            "GET /api/v1/query_range?query=sum%28increase%28traefik_entrypoint_requests_total"
        ));
        assert!(head.contains("host: prometheus:9090"));
        assert!(!head.contains("token"));
        (core, upstream, job)
    }
    #[tokio::test]
    async fn bounded_one_shot() {
        for (status, body, ok) in [
            (
                200,
                r#"{"status":"success","data":{"resultType":"matrix","result":[]}}"#.to_owned(),
                true,
            ),
            (200, "x".repeat(MAX_BODY + 1), false),
            (302, "".to_owned(), false),
            (503, "".to_owned(), false),
        ] {
            let (mut core, mut upstream, job) = setup().await;
            let reply = format!(
                "HTTP/1.1 {status} test\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            upstream.write_all(reply.as_bytes()).await.unwrap();
            let mut out = Vec::new();
            timeout(Duration::from_secs(2), core.read_to_end(&mut out))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(job.await.unwrap().is_ok(), ok);
            assert_eq!(out, if ok { b"[]".as_slice() } else { b"" });
        }
    }
    #[tokio::test]
    async fn disconnect_cancels_stalled_read() {
        let (core, mut upstream, job) = setup().await;
        drop(core);
        assert_eq!(
            timeout(Duration::from_secs(2), upstream.read(&mut [0]))
                .await
                .unwrap()
                .unwrap(),
            0
        );
        assert!(job.await.unwrap().is_err());
    }
}
