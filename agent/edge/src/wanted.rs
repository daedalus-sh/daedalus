//! One-shot comparisons only. The process receives one credential and one
//! private peer, and cannot be redirected to its sibling by the caller.
use super::{
    outbound::{wanted, WantedRead},
    service::arr,
};
use chrono::{DateTime, Local, TimeDelta, TimeZone, Utc};
use std::{io, net::SocketAddrV4, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    time::timeout,
};

#[derive(Clone, Copy)]
pub(super) enum App {
    Sonarr,
    Radarr,
}

impl App {
    fn name(self) -> &'static str {
        match self {
            Self::Sonarr => "sonarr",
            Self::Radarr => "radarr",
        }
    }
}

pub(super) fn run(app: App) -> io::Result<()> {
    let (addr, key) = arr::config(app.name())?;
    let socket = format!("/run/queries/{}.sock", app.name());
    let tv = std::env::var("DAEDALUS_STORAGE_TV").ok();
    let mut paths = vec!["/data"];
    if let Some(path) = tv.as_deref() {
        paths.push(path);
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            timeout(Duration::from_secs(5), async {
                let client = UnixStream::connect(socket).await?;
                serve(client, app, addr, &key, &paths, Utc::now, Local).await
            })
            .await
            .map_err(|_| io::ErrorKind::TimedOut)?
        })
}

async fn serve<T: TimeZone>(
    mut client: UnixStream,
    app: App,
    addr: SocketAddrV4,
    key: &str,
    paths: &[&str],
    clock: impl FnOnce() -> DateTime<Utc>,
    zone: T,
) -> io::Result<()> {
    arr::authorize(&mut client, &format!("media.wanted.{}.v1", app.name())).await?;
    let load = async {
        use WantedRead::*;
        let now = clock();
        // Node adds 14 elapsed days before converting each instant to
        // the controller's local date. The offsets may differ across DST.
        let start = now.with_timezone(&zone).date_naive();
        let end = (now + TimeDelta::days(14))
            .with_timezone(&zone)
            .date_naive();
        let items = match app {
            App::Sonarr => Series,
            App::Radarr => Movie,
        };
        let read = |op| async move {
            timeout(Duration::from_secs(2), wanted(addr, key, op))
                .await
                .ok()
                .flatten()
        };
        let (a, b, c, d, e, f, g, h) = tokio::join!(
            read(Status),
            read(Health),
            read(items),
            read(Missing),
            read(Queue),
            read(Calendar(start, end)),
            read(History),
            read(Disk)
        );
        let replies = [a, b, c, d, e, f, g, h];
        let projected = daedalus_queries::service::wanted::project(
            app.name(),
            now.timestamp_millis(),
            replies.each_ref().map(|body| body.as_deref()),
            paths,
        )
        .ok_or(io::ErrorKind::InvalidData)?;
        arr::encode(&projected, key)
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
    use chrono::FixedOffset;
    use serde_json::json;
    use tokio::net::TcpListener;

    const KEY: &str = "00112233445566778899aabbccddeeff";
    async fn start(
        listener: &TcpListener,
        app: App,
        request: &str,
    ) -> (UnixStream, tokio::task::JoinHandle<io::Result<()>>) {
        let addr = listener.local_addr().unwrap().to_string().parse().unwrap();
        let (mut writer, client) = UnixStream::pair().unwrap();
        let task = tokio::spawn(serve(
            client,
            app,
            addr,
            KEY,
            &["/data", "/library"],
            || "2024-03-01T01:00:00Z".parse().unwrap(),
            FixedOffset::west_opt(10800).unwrap(),
        ));
        writer.write_u8(request.len() as u8).await.unwrap();
        writer.write_all(request.as_bytes()).await.unwrap();
        (writer, task)
    }

    #[tokio::test]
    async fn wrong_role_arguments_and_duplicate_operations_never_dial() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        for op in [
            r#"{"operation":"media.wanted.radarr.v1"}"#,
            r#"{"operation":"media.wanted.sonarr.v1","path":"/api/v3/config"}"#,
            r#"{"operation":"media.wanted.sonarr.v1","operation":"media.wanted.sonarr.v1"}"#,
            r#"["media.wanted.sonarr.v1"]"#,
            &" ".repeat(129),
        ] {
            let (_writer, task) = start(&listener, App::Sonarr, op).await;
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
    async fn disconnect_cancels_all_eight_requests() {
        timeout(Duration::from_secs(2), async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let (writer, task) = start(
                &listener,
                App::Radarr,
                r#"{"operation":"media.wanted.radarr.v1"}"#,
            )
            .await;
            let mut sockets = vec![];
            for _ in 0..8 {
                sockets.push(listener.accept().await.unwrap().0);
            }
            drop(writer);
            assert_eq!(
                task.await.unwrap().unwrap_err().kind(),
                io::ErrorKind::ConnectionAborted
            );
            for mut sock in sockets {
                sock.read_to_end(&mut Vec::new()).await.unwrap();
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn fixed_reads_use_local_days_refuse_redirects_and_bound_the_reply() {
        for (app, echo) in [
            (App::Sonarr, false),
            (App::Radarr, false),
            (App::Radarr, true),
        ] {
            timeout(Duration::from_secs(3), exercise(app, echo))
                .await
                .unwrap();
        }
    }

    async fn exercise(app: App, echo: bool) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let op = json!({"operation":format!("media.wanted.{}.v1", app.name())});
        let (mut writer, task) = start(&listener, app, &op.to_string()).await;
        let mut paths = std::collections::HashSet::new();
        for _ in 0..8 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = vec![];
            while !bytes.ends_with(b"\r\n\r\n") {
                assert!(bytes.len() < 4096);
                bytes.push(socket.read_u8().await.unwrap());
            }
            let request = String::from_utf8(bytes).unwrap();
            assert_eq!(request.matches(KEY).count(), 1);
            assert!(request.contains(&format!("\r\nx-api-key: {KEY}\r\n")));
            let path = request
                .lines()
                .next()
                .unwrap()
                .strip_prefix("GET /api/v3/")
                .unwrap()
                .strip_suffix(" HTTP/1.1")
                .unwrap();
            assert!(paths.insert(path.to_owned()));
            let body = match path {
                "system/status" => r#"{"version":"4.2.0","extra":"private"}"#,
                "health" if echo => {
                    r#"[{"type":"warning","message":"00112233445566778899AABBCCDDEEFF"}]"#
                }
                "health" => "[]",
                "series" if matches!(app, App::Sonarr) => r#"[{"monitored":true}]"#,
                "movie" if matches!(app, App::Radarr) => "[]",
                "wanted/missing?pageSize=1" => r#"{"totalRecords":0}"#,
                "queue?pageSize=20&includeEpisode=true&includeSeries=true&includeMovie=true" => {
                    socket
                        .write_all(
                            b"HTTP/1.1 302 Found\r\nLocation: /other\r\nContent-Length: 0\r\n\r\n",
                        )
                        .await
                        .unwrap();
                    continue;
                }
                "calendar?start=2024-02-29&end=2024-03-14&includeSeries=true" => "[]",
                "history?pageSize=12&sortKey=date&sortDirection=descending" => {
                    socket
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1048577\r\n\r\n")
                        .await
                        .unwrap();
                    let _ = socket.write_all(&vec![b' '; 1048577]).await;
                    continue;
                }
                "diskspace" => r#"[{"path":"/library"},{"path":"/private"}]"#,
                _ => panic!("unexpected request"),
            };
            socket
                .write_all(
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
        writer.read_to_string(&mut reply).await.unwrap();
        let result = task.await.unwrap();
        if echo {
            assert!(result.is_err() && reply.is_empty());
        } else {
            result.unwrap();
            assert!(!reply.contains("private"));
            let value: serde_json::Value = serde_json::from_str(&reply).unwrap();
            assert_eq!(value["unavailable"], json!(["queue", "history"]));
            assert_eq!(value["data"]["app"], app.name());
            assert_eq!(
                value["data"]["counts"]["library"],
                usize::from(matches!(app, App::Sonarr))
            );
            assert_eq!(value["data"]["counts"]["wanted"], 0);
            assert_eq!(value["data"]["disk"][0]["path"], "/library");
        }
    }
}
