//! Fixed network queries only, for the resident metrics reader.
use super::outbound::{fetch, Endpoint};
use daedalus_queries::loki::gaming;
use daedalus_queries::{loki::ddns, summary::Summary, Daily};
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

pub const SOCKET: &str = "/run/queries/metrics.sock";

pub fn daemon() -> io::Result<()> {
    // The longest frame's own budget (a count of the log viewer's) plus a second.
    let longest = daedalus_queries::loki::viewer::counts::LONGEST + 1;
    super::listener::listen(SOCKET, 8, Duration::from_secs(longest), |client| {
        serve(client, SERVICE)
    })
}

async fn serve(mut client: UnixStream, address: &str) -> io::Result<()> {
    let mut frame = [0; 16];
    let start = tokio::time::Instant::now();
    timeout(Duration::from_secs(1), client.read_exact(&mut frame)).await??;
    // Keep the three-second budget for the shipping summary too.
    let is_logs = frame.starts_with(b"LOG") && !frame.starts_with(b"LOGSHIP\n");
    // The error summary counts the whole fleet's lines over up to a week:
    // Loki spends ~12 s on that read alone, so it gets the longer budget.
    let budget = if frame.starts_with(daedalus_queries::loki::diagnostics::MAGIC) {
        daedalus_queries::loki::diagnostics::BUDGET
    } else if frame.starts_with(daedalus_queries::loki::viewer::wire::MAGIC) {
        // For its counts; a page of lines keeps its own shorter time.
        daedalus_queries::loki::viewer::counts::LONGEST
    } else if is_logs || daedalus_queries::loki::access::Query::matches(&frame) {
        11
    } else {
        3
    };
    tokio::time::timeout_at(
        start + Duration::from_secs(budget),
        respond(client, address, frame),
    )
    .await?
}

async fn respond(mut client: UnixStream, address: &str, frame: [u8; 16]) -> io::Result<()> {
    // APP: is a dedicated frame family. Consume and validate its fixed
    // suffix before the cancellation reader competes for the socket.
    use daedalus_queries::app_status;
    let mut suffix = [0; app_status::SIZE];
    let rows = &frame[..8] == app_status::CURRENT || &frame[..8] == app_status::HISTORY;
    use daedalus_queries::health;
    let service = &frame[..8] == health::DAYS || &frame[..8] == health::HOURS;
    if rows || service {
        client.read_exact(&mut suffix).await?;
    }
    use daedalus_queries::loki::diagnostics;
    use daedalus_queries::loki::viewer::wire;
    let viewer = frame.starts_with(wire::MAGIC);
    let mut ops = [0; diagnostics::INPUT];
    let diagnostic = frame.starts_with(diagnostics::MAGIC);
    if viewer {
        timeout(Duration::from_secs(1), client.read_exact(&mut ops)).await??;
    } else if diagnostic {
        // No diagnostic reads on deployed sockets until the caller adapters
        // can supply current, request-bound authority.
        if !cfg!(test) && std::env::var("DAEDALUS_DIAGNOSTIC_READS").as_deref() != Ok("1") {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        timeout(Duration::from_secs(1), client.read_exact(&mut ops)).await??;
    }
    let scope = if frame.starts_with(b"APP:") || &frame[..8] == b"NODECPU\n" {
        let mut bytes = [0; daedalus_queries::scope::SIZE];
        client.read_exact(&mut bytes).await?;
        Some(
            daedalus_queries::scope::Name::decode(bytes)
                .ok_or_else(|| io::Error::other("invalid query scope"))?,
        )
    } else {
        None
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs();
    let request = async {
        if viewer {
            let host = if cfg!(test) { address } else { "loki:3100" };
            return super::viewer::read(host, frame, &ops, now).await;
        }
        if diagnostic {
            let host = if cfg!(test) { address } else { "loki:3100" };
            return super::diagnostics::read(host, frame, &ops, now).await;
        }
        if service {
            let (q, days) = health::Health::decode(frame, &suffix, now)?;
            return q.project(days, &fetch(address, Endpoint::Health(&q, days)).await?);
        }
        if rows {
            let (batch, history) = app_status::Batch::decode(frame, &suffix, now)?;
            batch.project(
                history,
                &fetch(address, Endpoint::Apps(&batch, history)).await?,
            )
        } else if let Some(name) = scope {
            use daedalus_queries::loki::access::{Query, Read};
            if let Some(q) = Query::decode(frame, now, name) {
                // Keep the largest page off the single-threaded socket loop.
                // Retain the slot through decoding even on a client disconnect.
                static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
                let permit = SLOT.try_acquire().ok()?;
                let bound = q.bind(&std::env::var("DAEDALUS_ACCESS_HOSTS").ok()?)?;
                let upstream = if cfg!(test) { address } else { "loki:3100" };
                let bytes = fetch(upstream, Endpoint::Access(&bound, Read::Sample)).await?;
                let (bound, sample, _permit) = tokio::task::spawn_blocking(move || {
                    let sample = bound.sample(&bytes)?;
                    Some((bound, sample, permit))
                })
                .await
                .ok()??;
                let read = |kind| fetch(upstream, Endpoint::Access(&bound, kind));
                if !sample.truncated {
                    return bound.project(sample, None);
                }
                let (total, bad) = tokio::join!(read(Read::Total), read(Read::Rejected));
                return bound.project(sample, Some((&total?, &bad?)));
            }
            if let Some(q) = daedalus_queries::loki::apps::Query::decode(frame, now, name) {
                let upstream = if cfg!(test) { address } else { "loki:3100" };
                return q.project(&fetch(upstream, Endpoint::AppLog(q)).await?);
            }
            if let Some(q) = daedalus_queries::history::History::decode_node(frame, now, name) {
                return q.project(&fetch(address, Endpoint::History(q)).await?);
            }
            if let Some(q) = daedalus_queries::vpn::Query::decode(frame, now, name) {
                let bound = q.bind(&std::env::var("DAEDALUS_VPN_OWNERS").ok()?)?;
                bound.project(&fetch(address, Endpoint::Vpn(&bound)).await?)
            } else if let Some(q) = Summary::decode_app(frame, now, name) {
                q.project(&fetch(address, Endpoint::Summary(q)).await?)
            } else {
                let q = daedalus_queries::history::History::decode_app(frame, now, name)?;
                q.project(&fetch(address, Endpoint::History(q)).await?)
            }
        } else if frame == daedalus_queries::traefik::VERSION
            || frame == daedalus_queries::traefik::OVERVIEW
        {
            // Traefik's API on its bridge; no answer is the app's `null`.
            let upstream = if cfg!(test) { address } else { "traefik:8080" };
            Some(if frame == daedalus_queries::traefik::VERSION {
                daedalus_queries::traefik::version(
                    fetch(upstream, Endpoint::Version).await.as_deref(),
                )
            } else {
                daedalus_queries::traefik::overview(
                    fetch(upstream, Endpoint::Overview).await.as_deref(),
                )
            })
        } else if frame == daedalus_queries::traefik::SERVED {
            // Both router tables, on Traefik's bridge; either missing is `null`.
            let upstream = if cfg!(test) { address } else { "traefik:8080" };
            let (http, tcp) = tokio::join!(
                fetch(upstream, Endpoint::Routers),
                fetch(upstream, Endpoint::TcpRouters)
            );
            Some(daedalus_queries::traefik::served(
                http.as_deref(),
                tcp.as_deref(),
            ))
        } else if frame == daedalus_queries::traefik::ROUTES {
            // The HTTP router table, on Traefik's bridge; missing is `null`.
            let upstream = if cfg!(test) { address } else { "traefik:8080" };
            Some(daedalus_queries::traefik::routes(
                fetch(upstream, Endpoint::Routers).await.as_deref(),
            ))
        } else if let Some(build) = daedalus_queries::buildinfo::Build::decode(frame) {
            // Prometheus's or Loki's own API; no answer is the app's `null`.
            let upstream = match build {
                _ if cfg!(test) => address,
                daedalus_queries::buildinfo::Build::Prometheus => SERVICE,
                daedalus_queries::buildinfo::Build::Loki => "loki:3100",
            };
            Some(build.project(fetch(upstream, Endpoint::BuildInfo(build)).await.as_deref()))
        } else if let Some(series) = daedalus_queries::labels::Series::decode(frame) {
            series.project(&fetch(address, Endpoint::Labels(series)).await?)
        } else if frame == daedalus_queries::targets::FRAME {
            daedalus_queries::targets::project(&fetch(address, Endpoint::Targets).await?)
        } else if let Some(q) = Daily::decode(frame, now) {
            q.project(&fetch(address, Endpoint::Daily(q)).await?)
        } else if let Some(q) = daedalus_queries::history::History::decode(frame, now) {
            q.project(&fetch(address, Endpoint::History(q)).await?)
        } else if let Some(q) = daedalus_queries::broke::Query::decode(frame, now) {
            q.project(&fetch(address, Endpoint::Broke(q)).await?)
        } else if let Some(q) = Summary::decode(frame, now) {
            // LOGSHIP is a Prometheus summary. Never route on a prefix:
            // only a full validated query may choose the upstream.
            q.project(&fetch(address, Endpoint::Summary(q)).await?)
        } else {
            let upstream = if cfg!(test) { address } else { "loki:3100" };
            timeout(Duration::from_secs(10), log_page(upstream, frame, now))
                .await
                .ok()?
        }
    };
    let reply = tokio::select! {
        biased;
        _=client.read_u8()=>return Err(io::Error::other("query cancelled")),
        response=request=>response.ok_or_else(||io::Error::other("metrics unavailable"))?,
    };
    client.write_all(&reply).await?;
    client.shutdown().await
}

// Each log family has its own concurrency bound and one deadline for all reads.
async fn log_page(upstream: &str, frame: [u8; 16], now: u64) -> Option<Vec<u8>> {
    if let Some(q) = daedalus_queries::loki::relay::Query::decode(frame, now) {
        static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
        let _permit = SLOT.try_acquire().ok()?;
        return q.project(&fetch(upstream, Endpoint::Relay(q)).await?);
    }
    if let Some(q) = daedalus_queries::loki::notifier::Query::decode(frame, now) {
        static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let _permit = SLOT.try_acquire().ok()?;
        return q.project(&fetch(upstream, Endpoint::Notifier(q)).await?);
    }
    if let Some(q) = daedalus_queries::loki::platform::Query::decode(frame, now) {
        static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let _permit = SLOT.try_acquire().ok()?;
        return q.project(&fetch(upstream, Endpoint::Platform(q)).await?);
    }
    if let Some(q) = daedalus_queries::loki::banner::Query::decode(frame, now) {
        static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let _permit = SLOT.try_acquire().ok()?;
        return q.project(&fetch(upstream, Endpoint::Banner(q)).await?);
    }
    if let Some(q) = daedalus_queries::loki::bridge::Query::decode(frame, now) {
        static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let _permit = SLOT.try_acquire().ok()?;
        return q.project(&fetch(upstream, Endpoint::Bridge(q)).await?);
    }
    if let Some(q) = daedalus_queries::loki::media::Query::decode(frame, now) {
        static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let _permit = SLOT.try_acquire().ok()?;
        return async {
            // The small fixed windows share a single page budget.
            let mut inputs = Vec::with_capacity(q.reads());
            for i in 0..q.reads() {
                inputs.push(fetch(upstream, Endpoint::Media(q, i)).await?);
            }
            q.project(&inputs.iter().map(AsRef::as_ref).collect::<Vec<_>>())
        }
        .await;
    }
    if let Some(q) = gaming::Query::decode(frame, now) {
        static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let _permit = SLOT.try_acquire().ok()?;
        return async {
            let events = fetch(upstream, Endpoint::Gaming(q, false)).await?;
            let roster = if q.roster() {
                Some(fetch(upstream, Endpoint::Gaming(q, true)).await?)
            } else {
                None
            };
            q.project(&events, roster.as_deref())
        }
        .await;
    }
    if let Some(q) = ddns::Query::decode(frame, now) {
        static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let _permit = SLOT.try_acquire().ok()?;
        return dns_stats(upstream, q).await;
    }
    if let Some(q) = daedalus_queries::loki::Logs::decode(frame, now) {
        // One page at a time. Leave the other slots for Prometheus.
        static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let _permit = SLOT.try_acquire().ok()?;
        return log_stats(upstream, q).await;
    }
    None
}
async fn dns_stats(address: &str, q: ddns::Query) -> Option<Vec<u8>> {
    use ddns::Read::*;
    let get = |read| fetch(address, Endpoint::Ddns(q, read));
    // Two scans at most for this page, one attempt per window.
    let counts = async { Some([get(Day).await?, get(Week).await?, get(Month).await?]) };
    let history = async { Some((get(LastRun).await?, get(Changes).await?)) };
    let (counts, history) = tokio::join!(counts, history);
    let [day, week, month] = counts?;
    let (last, changes) = history?;
    q.project([&day, &week, &month], &changes, &last)
}

async fn log_stats(address: &str, q: daedalus_queries::loki::Logs) -> Option<Vec<u8>> {
    use daedalus_queries::loki::Read::*;
    let get = |read| fetch(address, Endpoint::Loki(q, read));
    let (levels, history, errors, stacks) =
        tokio::join!(get(Levels), get(History), get(Containers), get(Stacks));
    q.project(&levels?, &history?, &errors?, &stacks?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_queries::MAX_BODY;
    use tokio::net::{TcpListener, TcpStream};
    #[tokio::test]
    async fn cancelling_log_stats_drops_four_private_reads_and_releases_slot() {
        timeout(Duration::from_secs(3), async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap().to_string();
            let end = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let frame = daedalus_queries::loki::Logs::new(Daily::now(end).unwrap()).encode();
            for _ in 0..2 {
                let (mut core, reader) = UnixStream::pair().unwrap();
                let host = address.clone();
                let job = tokio::spawn(async move { serve(reader, &host).await });
                core.write_all(&frame).await.unwrap();
                let mut sockets = Vec::new();
                for _ in 0..4 {
                    let (mut socket, _) = listener.accept().await.unwrap();
                    let mut head = vec![];
                    while !head.ends_with(b"\r\n\r\n") {
                        head.push(socket.read_u8().await.unwrap())
                    }
                    let head = String::from_utf8(head).unwrap();
                    assert!(
                        head.starts_with("GET /loki/api/v1/query")
                            && head.contains("host: loki:3100")
                            && !head.contains("token")
                    );
                    sockets.push(socket);
                }
                let (mut other, blocked) = UnixStream::pair().unwrap();
                other.write_all(&frame).await.unwrap();
                assert!(serve(blocked, &address).await.is_err());
                drop(core);
                assert!(job.await.unwrap().is_err());
                for mut socket in sockets {
                    assert_eq!(socket.read(&mut [0]).await.unwrap(), 0)
                }
            }
        })
        .await
        .unwrap()
    }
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
    async fn shipping_summary_uses_prometheus_even_with_log_prefix() {
        timeout(Duration::from_secs(3), async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap().to_string();
            let end = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let (mut core, reader) = UnixStream::pair().unwrap();
            let job = tokio::spawn(async move { serve(reader, &address).await });
            core.write_all(&Summary::logs(Daily::now(end).unwrap()).encode())
                .await
                .unwrap();
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(socket.read_u8().await.unwrap());
            }
            let head = String::from_utf8(head).unwrap();
            assert!(
                head.starts_with("GET /api/v1/query?") && head.contains("host: prometheus:9090")
            );
            drop(core);
            assert!(job.await.unwrap().is_err());
        })
        .await
        .unwrap()
    }
    /// One fixed GET to the named host, its body projected.
    async fn one_read(frame: [u8; 16], path: &str, host: &str, body: &[u8]) -> Vec<u8> {
        timeout(Duration::from_secs(3), async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap().to_string();
            let (mut core, reader) = UnixStream::pair().unwrap();
            let job = tokio::spawn(async move { serve(reader, &address).await });
            core.write_all(&frame).await.unwrap();
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(socket.read_u8().await.unwrap());
            }
            let head = String::from_utf8(head).unwrap();
            assert!(
                head.starts_with(&format!("GET {path} HTTP/1.1\r\n")),
                "{head}"
            );
            assert!(head.contains(&format!("host: {host}")), "{head}");
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            socket.write_all(body).await.unwrap();
            let mut reply = Vec::new();
            core.read_to_end(&mut reply).await.unwrap();
            job.await.unwrap().unwrap();
            reply
        })
        .await
        .unwrap()
    }
    #[tokio::test]
    async fn served_reads_both_router_tables() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (mut core, reader) = UnixStream::pair().unwrap();
        let job = tokio::spawn(async move { serve(reader, &address).await });
        core.write_all(&daedalus_queries::traefik::SERVED)
            .await
            .unwrap();
        for _ in 0..2 {
            let (mut socket, _) = timeout(Duration::from_secs(3), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(socket.read_u8().await.unwrap());
            }
            let head = String::from_utf8(head).unwrap();
            assert!(head.contains("host: traefik:8080"), "{head}");
            let body: &[u8] = if head.starts_with("GET /api/http/routers HTTP/1.1") {
                br#"[{"name":"a","rule":"Host(`a.example`)","service":"s"}]"#
            } else {
                assert!(head.starts_with("GET /api/tcp/routers HTTP/1.1"), "{head}");
                br#"[{"rule":"HostSNI(`pg.example`)"}]"#
            };
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            socket.write_all(body).await.unwrap();
        }
        let mut reply = Vec::new();
        core.read_to_end(&mut reply).await.unwrap();
        job.await.unwrap().unwrap();
        assert_eq!(reply, br#"["a.example","pg.example"]"#);
    }
    #[tokio::test]
    async fn traefik_and_build_frames_read_their_own_api() {
        use daedalus_queries::{buildinfo::Build, traefik};
        let version = one_read(
            traefik::VERSION,
            "/api/version",
            "traefik:8080",
            br#"{"Version":"3.6.2","Codename":"ramequin","startDate":"2026-12-17T00:00:00Z","x":1}"#,
        )
        .await;
        assert_eq!(
            version,
            br#"{"Codename":"ramequin","Version":"3.6.2","startDate":"2026-12-17T00:00:00Z"}"#
        );
        let overview = one_read(
            traefik::OVERVIEW,
            "/api/overview",
            "traefik:8080",
            br#"{"http":{"routers":{"total":4,"warnings":0,"errors":1}},"tcp":{}}"#,
        )
        .await;
        assert_eq!(overview, br#"{"http":{"routers":{"errors":1,"total":4}}}"#);
        let prom = one_read(
            Build::Prometheus.frame(),
            "/api/v1/status/buildinfo",
            "prometheus:9090",
            br#"{"status":"success","data":{"version":"3.8.0"}}"#,
        )
        .await;
        assert_eq!(prom, br#"{"version":"3.8.0"}"#);
        let loki = one_read(
            Build::Loki.frame(),
            "/loki/api/v1/status/buildinfo",
            "loki:3100",
            br#"{"version":"3.6.3"}"#,
        )
        .await;
        assert_eq!(loki, br#"{"version":"3.6.3"}"#);
    }
    #[tokio::test]
    async fn targets_frame_reads_one_fixed_path_and_projects() {
        timeout(Duration::from_secs(3), async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap().to_string();
            let (mut core, reader) = UnixStream::pair().unwrap();
            let job = tokio::spawn(async move { serve(reader, &address).await });
            core.write_all(&daedalus_queries::targets::FRAME)
                .await
                .unwrap();
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(socket.read_u8().await.unwrap());
            }
            let head = String::from_utf8(head).unwrap();
            assert!(head.starts_with("GET /api/v1/targets?state=active HTTP/1.1\r\n"));
            assert!(head.contains("host: prometheus:9090"));
            let body = br#"{"data":{"activeTargets":[{"health":"down","labels":{"job":"a","instance":"b"},"scrapeUrl":"http://private.invalid"}]}}"#;
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            socket.write_all(body).await.unwrap();
            let mut reply = Vec::new();
            core.read_to_end(&mut reply).await.unwrap();
            job.await.unwrap().unwrap();
            assert_eq!(
                reply,
                br#"{"down":1,"list":[{"error":"no error reported","instance":"b","job":"a"}],"up":0}"#
            );
        })
        .await
        .unwrap()
    }
    #[tokio::test]
    async fn diagnostic_scope_and_reply_are_bound() {
        use daedalus_queries::loki::diagnostics::{Reply, Request};
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let time = Daily::now(now).unwrap();
        let req = Request::Search {
            container: "demo".into(),
            hours: 1,
            text: "fixture".into(),
            limit: 1,
        };
        let nonce = [7; 16];
        let frame = req.encode(time, nonce).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        for scope in ["other", "demo"] {
            let address = listener.local_addr().unwrap().to_string();
            let (mut core, reader) = UnixStream::pair().unwrap();
            let job = tokio::spawn(async move { serve(reader, &address).await });
            core.write_all(&frame).await.unwrap();
            let (mut upstream, _) = timeout(Duration::from_secs(2), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut data = [0; 1024];
            let n = upstream.read(&mut data).await.unwrap();
            assert!(std::str::from_utf8(&data[..n])
                .unwrap()
                .contains("limit=1&direction=backward"));
            let body=serde_json::json!({"status":"success","data":{"resultType":"streams","result":[{"stream":{"container":scope},"values":[[format!("{now}000000000"),"fixture"]]}]}}).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            upstream.write_all(response.as_bytes()).await.unwrap();
            let mut out = vec![];
            timeout(Duration::from_secs(2), core.read_to_end(&mut out))
                .await
                .unwrap()
                .unwrap();
            if scope == "other" {
                assert!(job.await.unwrap().is_err() && out.is_empty());
                continue;
            }
            job.await.unwrap().unwrap();
            assert!(req.verify(time, [8; 16], &out).is_none());
            assert!(
                matches!(req.verify(time,nonce,&out),Some(Reply::Search(lines)) if lines==[(now*1000,"fixture".into())])
            );
        }
    }
    #[tokio::test]
    async fn summary_reads_its_resets_beside_the_window_count() {
        use daedalus_queries::loki::diagnostics::{Reply, Request};
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let time = Daily::now(now).unwrap();
        let req = Request::Summary {
            hours: 24,
            offsets: vec![3600],
            samples: false,
        };
        let nonce = [5; 16];
        let frame = req.encode(time, nonce).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (mut core, reader) = UnixStream::pair().unwrap();
        let job = tokio::spawn(async move { serve(reader, &address).await });
        core.write_all(&frame).await.unwrap();
        // Both reads arrive before either is answered: the long count does
        // not hold the reset windows back.
        let mut open = vec![];
        for _ in 0..2 {
            let (mut socket, _) = timeout(Duration::from_secs(2), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(socket.read_u8().await.unwrap());
            }
            let head = String::from_utf8(head).unwrap();
            assert!(
                head.contains("%7C%7E%20%22%28%3Fi%29%28error%7Cfatal"),
                "{head}"
            );
            open.push((head.contains("offset%203600s"), socket));
        }
        assert_eq!(open.iter().filter(|(reset, _)| *reset).count(), 1);
        for (reset, mut socket) in open {
            let n = if reset { 3 } else { 8 };
            let body = serde_json::json!({"status":"success","data":{"resultType":"vector","result":[{"metric":{"container":"demo"},"value":[time.as_of(),n.to_string()]}]}}).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
        let mut out = vec![];
        timeout(Duration::from_secs(2), core.read_to_end(&mut out))
            .await
            .unwrap()
            .unwrap();
        job.await.unwrap().unwrap();
        match req.verify(time, nonce, &out) {
            Some(Reply::Summary {
                excluded,
                containers,
                samples,
                ..
            }) => {
                assert_eq!(excluded, 3);
                assert_eq!(
                    serde_json::to_value(&containers).unwrap(),
                    serde_json::json!([{"label":"demo","value":5}])
                );
                assert!(samples.is_empty());
            }
            _ => panic!("summary did not verify"),
        }
    }
    #[tokio::test]
    async fn viewer_scope_and_reply_are_bound() {
        use daedalus_queries::loki::viewer::{
            wire::{Range, Request},
            Source,
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let req = Request {
            source: Source::Container("demo".into()),
            range: Range::Since(now - 3),
            filter: "fixture".into(),
            levels: vec![],
            count: false,
        };
        let allowed = std::collections::BTreeSet::from([req.source.clone()]);
        let nonce = [7; 16];
        let frame = req.encode(&allowed, now, nonce).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        for scope in ["other", "demo"] {
            let address = listener.local_addr().unwrap().to_string();
            let (mut core, reader) = UnixStream::pair().unwrap();
            let job = tokio::spawn(async move { serve(reader, &address).await });
            core.write_all(&frame).await.unwrap();
            let (mut upstream, _) = timeout(Duration::from_secs(2), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut data = [0; 1024];
            let n = upstream.read(&mut data).await.unwrap();
            assert!(std::str::from_utf8(&data[..n])
                .unwrap()
                .contains("direction=backward&limit=201"));
            let body=serde_json::json!({"status":"success","data":{"resultType":"streams","result":[{"stream":{"container":scope},"values":[[format!("{}000000000",now-3),"fixture"]]}]}}).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            upstream.write_all(response.as_bytes()).await.unwrap();
            let mut out = vec![];
            timeout(Duration::from_secs(2), core.read_to_end(&mut out))
                .await
                .unwrap()
                .unwrap();
            if scope == "other" {
                assert!(job.await.unwrap().is_err() && out.is_empty());
                continue;
            }
            job.await.unwrap().unwrap();
            assert!(req.verify(&allowed, now, [8; 16], &out).is_none());
            let page = req.verify(&allowed, now, nonce, &out).unwrap();
            assert_eq!(page.entries[0].line, "fixture");
        }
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
    async fn scoped_reads_reject_malformed_suffixes_and_cancel_on_disconnect() {
        use daedalus_queries::scope::Name;
        let time = Daily::now(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        )
        .unwrap();
        let name = Name::parse("demo").unwrap();
        let frame = name.frame(Summary::app(time, name, false).encode());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (mut core, reader) = UnixStream::pair().unwrap();
        let mut bad = frame;
        bad[17] = b'|';
        core.write_all(&bad).await.unwrap();
        assert!(timeout(Duration::from_secs(1), serve(reader, &address))
            .await
            .unwrap()
            .is_err());
        let (mut core, reader) = UnixStream::pair().unwrap();
        let job = tokio::spawn(async move { serve(reader, &address).await });
        core.write_all(&frame).await.unwrap();
        let (mut upstream, _) = timeout(Duration::from_secs(2), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(upstream.read_u8().await.unwrap());
        }
        let head = String::from_utf8(head).unwrap();
        assert_eq!(head.matches("app%2Ddemo").count(), 7);
        assert!(!head.contains("datname"));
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
