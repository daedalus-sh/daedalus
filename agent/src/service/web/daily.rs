//! Dormant operator check. No HTTP route or dispatch override. Use the existing
//! controller to authorize the exact tab, never its bootstrap list. The check
//! exercises two reads deliberately and returns only aggregate diagnostics.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{Local, TimeZone};
use daedalus_controller_core::operations::{Endpoint, Mode, Owner, Policy};
use daedalus_queries::{Daily, Point, MAX_REPLY};
use rand_core::{OsRng, RngCore};
use serde_json::{json, Value};
use std::{
    io::Read,
    os::unix::fs::MetadataExt,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const TAB: &str = "tab.read";
const SOCKET: &str = "/run/daedalus-web/web.sock";

// Not serializable or cloneable. Consume the grant in the same bounded
// call that obtained it. Never pass cookies or the token to the reader.
struct Authorized(Daily, Value);

fn compare<T: TimeZone>(zone: &T, legacy: &Value, points: &[Point]) -> Result<()> {
    let rows = legacy
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("missing legacy series"))?;
    ensure!(rows.len() == points.len(), "different sample count");
    ensure!(
        !rows.is_empty(),
        "legacy empty or unavailable, comparison inconclusive"
    );
    for (row, point) in rows.iter().zip(points) {
        let day = label(zone, point).ok_or_else(|| anyhow::anyhow!("invalid site date"))?;
        ensure!(row["date"] == day.to_string(), "different site date");
        let matches = match (row.get("requests"), point.requests) {
            (Some(Value::Null), None) => true,
            (Some(v), Some(n)) => v.as_f64().is_some_and(|x| (x - n).abs() <= n.abs() * 1e-12),
            _ => false,
        };
        ensure!(matches, "different sample value");
    }
    Ok(())
}

fn authorized(query: Daily, id: &str, reply: &Value) -> Result<Authorized> {
    ensure!(
        reply["version"] == 1 && reply["requestId"] == id,
        "unrelated controller reply"
    );
    let value = &reply["value"];
    ensure!(
        value["kind"] == "network"
            && value.get("off").is_none()
            && value["data"]["tab"] == "proxy"
            && value["data"]["windowDays"] == 14
            && value["data"]["traffic"]["daily"].is_array(),
        "daily series unavailable"
    );
    Ok(Authorized(query, value["data"]["traffic"]["daily"].clone()))
}

async fn authorize(
    socket: UnixStream,
    host: &str,
    revision: &str,
    token: &str,
) -> Result<Authorized> {
    ensure!(
        Some(socket.peer_cred()?.uid()) == crate::os::own_uid(),
        "unexpected controller peer"
    );
    let catalog = Catalog::load().map_err(anyhow::Error::msg)?;
    ensure!(
        catalog
            .lookup(&Endpoint::Browser, TAB)
            .is_some_and(|a| a.mode == Mode::Read
                && a.policy == Policy::Session
                && a.owner == Owner::Legacy),
        "unexpected tab policy"
    );
    let end = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let query = Daily::now(end).ok_or_else(|| anyhow::anyhow!("invalid clock"))?;
    let n = OsRng.next_u64();
    let id = format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        n as u32,
        (n >> 32) as u16,
        n >> 52,
        (n >> 48) & 0xfff,
        OsRng.next_u64() & 0xffffffffffff
    );
    let msg = json!({"version":1,"revision":revision,"id":TAB,"requestId":id,"input":{"module":"network","tab":"proxy"}});
    let mut credential = header::HeaderValue::from_str(token)?;
    credential.set_sensitive(true);
    let request = Request::get("/operations/tab.read")
        .header("host", host)
        .header("x-reader-token", credential)
        .header("x-controller-read", STANDARD.encode(msg.to_string()))
        .body(full(""))?;
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(socket)).await?;
    let receive = async {
        let response = tx.send_request(request).await?;
        ensure!(
            response.status() == StatusCode::OK,
            "controller refused tab ({})",
            response.status()
        );
        let bytes = Limited::new(response.into_body(), 2 * 1024 * 1024)
            .collect()
            .await
            .map_err(|_| anyhow::anyhow!("invalid tab reply"))?
            .to_bytes();
        let reply: Value =
            serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("invalid tab JSON"))?;
        authorized(query, &id, &reply)
    };
    tokio::pin!(receive);
    tokio::select! {
        result=&mut receive=>result,
        result=conn=>{result?; receive.await}
    }
}
async fn read(grant: Authorized, mut edge: UnixStream) -> Result<(Vec<Point>, Value)> {
    ensure!(
        Some(edge.peer_cred()?.uid()) == crate::os::own_uid(),
        "unexpected query peer"
    );
    edge.write_all(&grant.0.encode()).await?;
    let mut bytes = Vec::new();
    edge.take(MAX_REPLY as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    grant
        .0
        .reply(&bytes)
        .map(|points| (points, grant.1))
        .ok_or_else(|| anyhow::anyhow!("metrics unavailable"))
}
fn label<T: TimeZone>(zone: &T, point: &Point) -> Option<chrono::NaiveDate> {
    Some(
        zone.timestamp_opt(point.at.try_into().ok()?, 0)
            .single()?
            .date_naive(),
    )
}

pub fn check_daily(args: &[String]) -> Result<()> {
    let (dir, parity) = match args {
        [dir] => (dir, false),
        [dir, flag] if flag == "--compare" => (dir, true),
        _ => anyhow::bail!("usage: check-daily PRIVATE_DIRECTORY [--compare] < reader-token"),
    };
    let dir = Path::new(dir);
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir() && meta.mode() & 0o077 == 0 && Some(meta.uid()) == crate::os::own_uid(),
        "private directory required"
    );
    let path = dir.join("daily.sock");
    let mut token = String::new();
    std::io::stdin().take(1024).read_to_string(&mut token)?;
    let token = token.trim();
    ensure!(
        !token.is_empty() && token.len() < 1024,
        "reader credential required"
    );
    let host = env::var("DAEDALUS_WEB_HOST")?;
    let assets = env::var("DAEDALUS_WEB_ASSETS")?;
    let revision = Path::new(&assets)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| anyhow::anyhow!("missing revision"))?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let listener = UnixListener::bind(&path)?;
        let result = timeout(Duration::from_secs(18), async {
            let (edge, _) = listener.accept().await?;
            // Legacy chooses its own epoch second. Only accept a comparison
            // when the entire tab read fits in one second on the same host.
            if parity {
                let elapsed = SystemTime::now().duration_since(UNIX_EPOCH)?;
                tokio::time::sleep(
                    Duration::from_secs(1) - Duration::from_nanos(elapsed.subsec_nanos() as u64),
                )
                .await;
            }
            let started = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
            let grant = timeout(
                Duration::from_secs(5),
                authorize(UnixStream::connect(SOCKET).await?, &host, revision, token),
            )
            .await??;
            ensure!(
                !parity || SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() == started,
                "legacy window crossed a second, comparison inconclusive"
            );
            let (points, legacy) = timeout(Duration::from_secs(3), read(grant, edge)).await??;
            if parity {
                compare(&Local, &legacy, &points)?;
            }
            for p in &points {
                ensure!(label(&Local, p).is_some(), "invalid site date")
            }
            println!(
                "network.proxy.daily: {} samples, {} nonfinite",
                points.len(),
                points.iter().filter(|p| p.requests.is_none()).count()
            );
            Ok(())
        })
        .await;
        std::fs::remove_file(path)?;
        result?
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use hyper::Method;

    fn answer() -> Value {
        json!({"version":1,"requestId":"id","value":{"kind":"network","data":{
            "tab":"proxy","windowDays":14,"traffic":{"daily":[]}
        }}})
    }
    #[test]
    fn no_grant_for_other_calls_or_disabled_targets() {
        let q = Daily::now(1800000000).unwrap();
        assert!(authorized(q, "id", &answer()).is_ok());
        for (key, value) in [
            ("/requestId", json!("other")),
            ("/version", json!(2)),
            ("/value/kind", json!("other")),
            ("/value/data/tab", json!("dns")),
            ("/value/data/windowDays", json!(7)),
            ("/value/data/traffic/daily", json!(null)),
        ] {
            let mut bad = answer();
            *bad.pointer_mut(key).unwrap() = value;
            assert!(authorized(q, "id", &bad).is_err());
        }
        let mut off = answer();
        off["value"]["off"] = json!(true);
        assert!(authorized(q, "id", &off).is_err());
    }
    #[test]
    fn parity_preserves_gaps_zero_fractions_and_nulls() {
        let rows = json!([{"date":"2025-12-28","requests":0},{"date":"2025-12-30","requests":2.5},{"date":"2025-12-31","requests":null}]);
        let site = FixedOffset::west_opt(10800).unwrap();
        let points = [(3, Some(0.)), (1, Some(2.5)), (0, None)].map(|(days, requests)| Point {
            at: 1767225600 - days * 86400,
            requests,
        });
        compare(&site, &rows, &points).unwrap();
        assert!(compare(&chrono::Utc, &rows, &points).is_err());
        assert!(compare(&site, &json!([]), &[]).is_err());
        assert!(compare(&site, &rows, &points[..2]).is_err());
        for (i, v) in [(0, json!(1e-14)), (1, json!(2)), (2, json!(0))] {
            let mut bad = rows.clone();
            bad[i]["requests"] = v;
            assert!(compare(&site, &bad, &points).is_err());
        }
    }
    #[test]
    fn site_day_uses_the_offset_at_each_sample() {
        let p = Point {
            at: 1_767_225_600,
            requests: Some(1.),
        };
        assert_eq!(
            label(&FixedOffset::west_opt(3 * 3600).unwrap(), &p)
                .unwrap()
                .to_string(),
            "2025-12-31"
        );
        assert_eq!(label(&chrono::Utc, &p).unwrap().to_string(), "2026-01-01");
    }
    #[tokio::test]
    async fn private_reader_must_get_a_matching_authority_reply() {
        for status in [200, 401, 403, 503] {
            let (client, server) = UnixStream::pair().unwrap();
            let backend = tokio::spawn(async move {
                let handler = service_fn(move |r: Request<Incoming>| async move {
                    assert_eq!(r.method(), Method::GET);
                    assert_eq!(r.uri(), "/operations/tab.read");
                    assert_eq!(r.headers()["x-reader-token"], "fixture");
                    assert!(!r.headers().contains_key("cookie"));
                    let body = STANDARD
                        .decode(r.headers()["x-controller-read"].as_bytes())
                        .unwrap();
                    let msg: Envelope = serde_json::from_slice(&body).unwrap();
                    assert_eq!(msg.input, json!({"module":"network","tab":"proxy"}));
                    assert!(valid_uuid(&msg.request_id));
                    assert_eq!(msg.revision, "one");
                    assert_eq!(msg.id, TAB);
                    let mut response = answer();
                    response["requestId"] = json!(msg.request_id);
                    Ok::<_, Infallible>(
                        Response::builder()
                            .status(status)
                            .body(full(response.to_string()))
                            .unwrap(),
                    )
                });
                hyper::server::conn::http1::Builder::new()
                    .keep_alive(false)
                    .serve_connection(TokioIo::new(server), handler)
                    .await
                    .unwrap();
            });
            assert_eq!(
                authorize(client, "controller.invalid", "one", "fixture")
                    .await
                    .is_ok(),
                status == 200
            );
            backend.await.unwrap();
        }
    }
    #[tokio::test]
    async fn no_authority_or_invalid_projection_fails_closed() {
        let (client, peer) = UnixStream::pair().unwrap();
        drop(peer);
        assert!(authorize(client, "controller.invalid", "one", "fixture")
            .await
            .is_err());
        let (core, mut edge) = UnixStream::pair().unwrap();
        let job = tokio::spawn(async move {
            let mut bytes = [0; 16];
            edge.read_exact(&mut bytes).await.unwrap();
            edge.write_all(b"not metrics").await.unwrap();
        });
        assert!(read(
            Authorized(Daily::now(1800000000).unwrap(), Value::Null),
            core
        )
        .await
        .is_err());
        job.await.unwrap();
    }
}
