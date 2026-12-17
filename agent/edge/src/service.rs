//! Single local proxy binding. The process gets no credential, inbound
//! listener or choice of destination. The request is length-prefixed.
pub(super) mod arr;
use super::outbound::{fetch, Endpoint};
use daedalus_queries::service::{counts, version, Input, OptionalInput, Proxy, ProxyRead};
use std::{io, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    time::timeout,
};

pub fn run() -> io::Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            timeout(Duration::from_secs(5), async {
                let client = UnixStream::connect("/run/queries/service.sock").await?;
                serve(client, "traefik:8080").await
            })
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
        })
}

async fn input<T>(
    address: &str,
    endpoint: Endpoint<'_>,
    project: fn(&[u8]) -> Option<T>,
) -> Input<T> {
    timeout(Duration::from_secs(2), fetch(address, endpoint))
        .await
        .ok()
        .flatten()
        .and_then(|b| project(&b))
        .map_or(Input::Failed, Input::Ready)
}
fn router_reply(result: &impl serde::Serialize) -> Result<Vec<u8>, io::ErrorKind> {
    let bytes = serde_json::to_vec(result).map_err(|_| io::ErrorKind::InvalidData)?;
    if bytes.len() > daedalus_queries::service::ROUTER_REPLY {
        return Err(io::ErrorKind::InvalidData);
    }
    Ok(bytes)
}

async fn serve(mut client: UnixStream, address: &str) -> io::Result<()> {
    let mut frame = [0; 128];
    let length = client.read_u8().await? as usize;
    let data = frame.get_mut(..length).ok_or(io::ErrorKind::InvalidInput)?;
    client.read_exact(data).await?;
    let read = ProxyRead::decode(data).ok_or(io::ErrorKind::InvalidInput)?;
    let load = async {
        let overview = match read {
            ProxyRead::Traefik { overview } => overview,
            ProxyRead::Routers {} => {
                let result = input(
                    address,
                    Endpoint::Routers,
                    daedalus_queries::service::routes,
                )
                .await;
                return router_reply(&result);
            }
            ProxyRead::ServedHosts {} => {
                use daedalus_queries::service::host_names;
                let (http, tcp) = tokio::join!(
                    input(address, Endpoint::Routers, host_names),
                    input(address, Endpoint::TcpRouters, host_names)
                );
                let result = match (http, tcp) {
                    (Input::Ready(mut names), Input::Ready(other)) => {
                        names.extend(other);
                        Input::Ready(names)
                    }
                    _ => Input::Failed,
                };
                return router_reply(&result);
            }
        };
        let (version, overview) = tokio::join!(input(address, Endpoint::Version, version), async {
            match overview {
                OptionalInput::Absent => Input::Absent,
                OptionalInput::Disabled => Input::Disabled,
                OptionalInput::Enabled => input(address, Endpoint::Overview, counts).await,
            }
        });
        Proxy { version, overview }
            .encode()
            .ok_or(io::ErrorKind::InvalidData)
    };
    let bytes = tokio::select! {
        biased;
        _=client.read_u8()=>return Err(io::ErrorKind::ConnectionAborted.into()),
        result=load=>result?,
    };
    client.write_all(&bytes).await?;
    client.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    #[tokio::test]
    async fn projection_isolated_from_optional_failure() {
        for state in ["absent", "disabled", "enabled"] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap().to_string();
            let (mut client, peer) = UnixStream::pair().unwrap();
            let job = tokio::spawn(async move { serve(peer, &address).await });
            let frame =
                format!(r#"{{"operation":"network.proxy.traefik.v1","overview":"{state}"}}"#);
            client.write_u8(frame.len() as u8).await.unwrap();
            client.write_all(frame.as_bytes()).await.unwrap();
            for _ in 0..if state == "enabled" { 2 } else { 1 } {
                let (mut stream, _) = timeout(Duration::from_secs(2), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    head.push(stream.read_u8().await.unwrap());
                }
                let head = String::from_utf8(head).unwrap();
                assert!(head.contains("host: traefik:8080"));
                let (status, body) = if head.starts_with("GET /api/version HTTP/1.1") {
                    ("200 OK", r#"{"Version":"3.0.0","key":"secret"}"#)
                } else {
                    assert!(head.starts_with("GET /api/overview HTTP/1.1"));
                    ("302 Found\r\nLocation: https://other.invalid", "")
                };
                stream
                    .write_all(
                        format!(
                            "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
            }
            let mut bytes = Vec::new();
            client.read_to_end(&mut bytes).await.unwrap();
            job.await.unwrap().unwrap();
            let out = String::from_utf8(bytes).unwrap();
            assert!(!out.contains("secret"));
            assert!(out.contains("3.0.0"));
            let expected = if state == "enabled" { "failed" } else { state };
            assert!(out.contains(&format!(r#""overview":{{"state":"{expected}"}}"#)));
        }
    }
}
