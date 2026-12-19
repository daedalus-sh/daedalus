//! The Cloudflare inputs, read by the sealed `daedalus-cloudflare` reader
//! (`agent/edge/src/cloudflare.rs`), each reply carrying the read's outcome
//! class (`daedalus_queries::cloudflare`): Network › General's WAN address,
//! the inbound tab's tunnel and its ingress rules (`network/data/general.ts`,
//! `wireguard.ts`), and Network › DNS's zone, DNSSEC and records
//! (`dns-zone.ts`, with the rules of `lib/dns-zone.ts` in `zone.rs`).
use super::{feed, put, services::num, Path, Result, Value};
use anyhow::ensure;
use daedalus_queries::cloudflare::{Read, REPLY};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
};

pub(super) mod sample;
mod zone;

/// One read, from the reader serving `socket`, which runs as the Cloudflare
/// adapter's uid (`DAEDALUS_CLOUDFLARE_UID`).
async fn read(socket: &Path, read: Read) -> Result<Value> {
    ensure!(socket.is_absolute(), "missing cloudflare socket");
    let mut reader = UnixStream::connect(socket).await?;
    let peer = crate::service::edge::adapter_uid("CLOUDFLARE");
    ensure!(
        peer.is_some() && Some(reader.peer_cred()?.uid()) == peer,
        "unexpected cloudflare peer"
    );
    reader.write_all(&read.frame()).await?;
    let mut body = Vec::new();
    reader.take(REPLY as u64 + 1).read_to_end(&mut body).await?;
    ensure!(body.len() <= REPLY, "oversized cloudflare reply");
    let reply: Value = serde_json::from_slice(&body)?;
    ensure!(reply.is_object(), "no cloudflare reply");
    Ok(reply)
}

/// The answer of a read that succeeded (`getJson`'s body; `null` otherwise).
fn value(reply: &Value) -> &Value {
    &reply["value"]
}

/// What Cloudflare's tunnel reads need of the token (`CF_TUNNEL_READ`).
const TUNNEL_READ: &str = "Account › Cloudflare One Connector: cloudflared › Read";

/// `cfReadError(ctx, r, needs)` (`network/data/shared.ts`): why a read came
/// back empty, or `null` when it did not fail.
fn cf_error(reply: &Value, needs: &str) -> Value {
    if !value(reply).is_null() {
        return Value::Null;
    }
    if reply["error"] == "token" {
        return json!("No Cloudflare API token in this container. See daedalus-dashboard-keys.");
    }
    match reply["status"].as_u64() {
        Some(401 | 403) => json!(format!("Cloudflare refused the token: it needs {needs}")),
        Some(status) => json!(format!("Cloudflare answered HTTP {status}")),
        None if reply["error"] == "malformed" => {
            json!("Cloudflare answered with something that is not JSON")
        }
        None => json!("Cloudflare did not answer"),
    }
}

/// The address the edge saw the tunnel's first connection arrive from.
fn origin_ip(tunnel: &Value) -> Value {
    match value(tunnel)["result"]["connections"][0]["origin_ip"].as_str() {
        Some(ip) => json!(ip),
        None => Value::Null,
    }
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

/// `Date.parse(iso)` of Cloudflare's RFC 3339 times, in milliseconds.
fn parse(iso: &str) -> Option<f64> {
    chrono::DateTime::parse_from_rfc3339(iso)
        .ok()
        .map(|t| t.timestamp_millis() as f64)
}

/// Network › General: `router.wan` and `router.wanError` (`loadGeneral`).
pub(super) async fn wan(data: &mut Value, socket: &Path) -> Result<()> {
    let tunnel = read(socket, Read::Tunnel).await?;
    put(data, "/router/wan", origin_ip(&tunnel));
    put(data, "/router/wanError", cf_error(&tunnel, TUNNEL_READ));
    Ok(())
}

/// The inbound tab's tunnel as Cloudflare sees it (`loadCfTunnel`,
/// `summariseTunnel`), its version's gap, the error either Cloudflare read
/// gave, and `ddns.actual` (`loadDdns`).
pub(super) async fn tunnel(data: &mut Value, socket: &Path) -> Result<()> {
    let (tunnel, ingress) = tokio::join!(read(socket, Read::Tunnel), sample::ingress(socket));
    let (tunnel, ingress) = (tunnel?, ingress?);
    let version = value(&tunnel)["result"]["connections"][0]["client_version"]
        .as_str()
        .map(str::to_owned);
    let gap = feed(&daedalus_queries::release::wire::Request::Gap(
        daedalus_queries::release::wire::GapQuery {
            binding: "cloudflared".into(),
            running: version,
        },
    ))
    .await?;
    set_tunnel(
        data,
        &tunnel,
        &ingress,
        super::without_partial(gap),
        now_ms(),
    );
    Ok(())
}

fn set_tunnel(data: &mut Value, tunnel: &Value, ingress: &Value, gap: Value, now: f64) {
    let t = &value(tunnel)["result"];
    let found = t.is_object();
    let conns: &[Value] = t["connections"].as_array().map_or(&[], Vec::as_slice);
    // Edge datacentres, by count, first seen first among equals.
    let mut edges: Vec<(String, u64)> = vec![];
    for c in conns {
        let colo = c["colo_name"].as_str().unwrap_or("?");
        match edges.iter_mut().find(|(name, _)| name == colo) {
            Some((_, n)) => *n += 1,
            None => edges.push((colo.to_owned(), 1)),
        }
    }
    edges.sort_by_key(|e| std::cmp::Reverse(e.1));
    let oldest = conns
        .iter()
        .filter_map(|c| c["opened_at"].as_str().and_then(parse))
        .fold(None, |m: Option<f64>, t| Some(m.map_or(t, |m| m.min(t))));
    let first = |key: &str| match conns.first().and_then(|c| c[key].as_str()) {
        Some(s) => json!(s),
        None => Value::Null,
    };
    put(data, "/tunnel/version", first("client_version"));
    put(data, "/tunnel/gap", gap);
    put(
        data,
        "/tunnel/status",
        t["status"].as_str().map_or(Value::Null, |s| json!(s)),
    );
    put(
        data,
        "/tunnel/connections",
        if found {
            json!(conns.len())
        } else {
            Value::Null
        },
    );
    put(data, "/tunnel/originIp", first("origin_ip"));
    put(
        data,
        "/tunnel/edges",
        json!(edges
            .iter()
            .map(|(colo, count)| json!({"colo": colo, "count": count}))
            .collect::<Vec<_>>()),
    );
    put(
        data,
        "/tunnel/heldForSeconds",
        oldest.map_or(Value::Null, |o| num((now - o) / 1000.0)),
    );
    let error = match cf_error(tunnel, TUNNEL_READ) {
        Value::Null => cf_error(ingress, TUNNEL_READ),
        e => e,
    };
    put(data, "/tunnel/cfError", error);
    put(data, "/ddns/actual", origin_ip(tunnel));
}

/// The inbound tab's "Published to the world": the ingress rules' names
/// (`loadCfTunnel`'s `published`), the catch-all dropped.
pub(super) async fn ingress(data: &mut Value, socket: &Path) -> Result<()> {
    let ingress = sample::ingress(socket).await?;
    put(data, "/tunnel/published", published(&ingress));
    Ok(())
}

fn published(ingress: &Value) -> Value {
    let rules: &[Value] = value(ingress)["result"]["config"]["ingress"]
        .as_array()
        .map_or(&[], Vec::as_slice);
    let mut names: Vec<(String, String)> = rules
        .iter()
        .filter_map(|r| {
            let host = r["hostname"].as_str().filter(|h| !h.is_empty())?;
            Some((
                host.to_owned(),
                r["service"].as_str().unwrap_or_default().to_owned(),
            ))
        })
        .collect();
    names.sort_by(|a, b| zone::locale_cmp(&a.0, &b.0));
    json!(names
        .into_iter()
        .map(|(hostname, service)| json!({"hostname": hostname, "service": service}))
        .collect::<Vec<_>>())
}

/// Network › DNS: the zone's status, plan and age (`loadZone`'s `cf`).
pub(super) async fn zone(data: &mut Value, socket: &Path) -> Result<()> {
    let zone = read(socket, Read::Zone).await?;
    let z = &value(&zone)["result"];
    let text = |v: &Value| v.as_str().map_or(Value::Null, |s| json!(s));
    put(data, "/zone/cf/status", text(&z["status"]));
    put(data, "/zone/cf/plan", text(&z["plan"]["name"]));
    let now = now_ms();
    put(
        data,
        "/zone/cf/createdAgo",
        z["created_on"]
            .as_str()
            .and_then(parse)
            .map_or(Value::Null, |t| num((now - t) / 1000.0)),
    );
    Ok(())
}

/// Network › DNS: DNSSEC's status (`loadZone`'s `cf.dnssec`).
pub(super) async fn dnssec(data: &mut Value, socket: &Path) -> Result<()> {
    let dnssec = read(socket, Read::Dnssec).await?;
    put(
        data,
        "/zone/cf/dnssec",
        value(&dnssec)["result"]["status"]
            .as_str()
            .map_or(Value::Null, |s| json!(s)),
    );
    Ok(())
}

/// Network › DNS: everything the records give (`loadZone`, `loadDns`'s
/// `lan[].public`), sorted by `lib/dns-zone.ts`'s rules (`zone.rs`). The
/// published names are the export's webApps (`publishingFacts`).
pub(super) async fn records(data: &mut Value, socket: &Path) -> Result<()> {
    let records = read(socket, Read::Records).await?;
    let published = zone::published().await;
    zone::fill(data, &records, &published, now_ms());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(value: Value) -> Value {
        json!({"status": null, "error": null, "value": value})
    }

    #[test]
    fn errors_are_cf_read_error_s() {
        let needs = TUNNEL_READ;
        assert_eq!(cf_error(&ok(json!({})), needs), Value::Null);
        for (reply, said) in [
            (
                json!({"status": null, "error": "token", "value": null}),
                "No Cloudflare API token in this container. See daedalus-dashboard-keys."
                    .to_owned(),
            ),
            (
                json!({"status": 403, "error": null, "value": null}),
                format!("Cloudflare refused the token: it needs {needs}"),
            ),
            (
                json!({"status": 401, "error": null, "value": null}),
                format!("Cloudflare refused the token: it needs {needs}"),
            ),
            (
                json!({"status": 502, "error": null, "value": null}),
                "Cloudflare answered HTTP 502".to_owned(),
            ),
            (
                json!({"status": null, "error": "malformed", "value": null}),
                "Cloudflare answered with something that is not JSON".to_owned(),
            ),
            (
                json!({"status": null, "error": "timeout", "value": null}),
                "Cloudflare did not answer".to_owned(),
            ),
            (
                json!({"status": null, "error": "unreachable", "value": null}),
                "Cloudflare did not answer".to_owned(),
            ),
        ] {
            assert_eq!(cf_error(&reply, needs), json!(said), "{reply}");
        }
    }

    #[test]
    fn the_tunnel_is_summarise_tunnel_s() {
        let tunnel = ok(json!({"result": {"status": "healthy", "connections": [
            {"colo_name": "eze02", "origin_ip": "203.0.113.9", "opened_at": "2026-12-17T10:00:00Z", "client_version": "2026.12.1"},
            {"colo_name": "eze01", "origin_ip": "203.0.113.9", "opened_at": "2026-12-17T09:00:00.500Z"},
            {"colo_name": "eze02", "opened_at": "nope"},
            {"origin_ip": "x"}]}}));
        let refused = json!({"status": 403, "error": null, "value": null});
        let mut data = json!({"tunnel": {"rttMs": null}, "ddns": {"actual": null}});
        let now = parse("2026-12-17T10:00:00.500Z").unwrap();
        set_tunnel(
            &mut data,
            &tunnel,
            &refused,
            json!({"installed": "2026.12.1"}),
            now,
        );
        assert_eq!(
            data,
            json!({"tunnel": {"rttMs": null, "version": "2026.12.1", "gap": {"installed": "2026.12.1"},
                "status": "healthy", "connections": 4, "originIp": "203.0.113.9",
                "edges": [{"colo": "eze02", "count": 2}, {"colo": "eze01", "count": 1}, {"colo": "?", "count": 1}],
                "heldForSeconds": 3600,
                "cfError": format!("Cloudflare refused the token: it needs {TUNNEL_READ}")},
                "ddns": {"actual": "203.0.113.9"}})
        );
        // Refused: nothing known, and said why.
        let mut data = json!({});
        set_tunnel(&mut data, &refused, &ok(json!({})), json!({}), now);
        assert_eq!(data["tunnel"]["connections"], Value::Null);
        assert_eq!(data["tunnel"]["status"], Value::Null);
        assert_eq!(data["tunnel"]["edges"], json!([]));
        assert_eq!(data["tunnel"]["heldForSeconds"], Value::Null);
        assert_eq!(data["ddns"]["actual"], Value::Null);
        assert_eq!(
            data["tunnel"]["cfError"],
            json!(format!(
                "Cloudflare refused the token: it needs {TUNNEL_READ}"
            ))
        );
        // An answer without a result: no connections either.
        let mut data = json!({});
        set_tunnel(&mut data, &ok(json!({})), &ok(json!({})), json!({}), now);
        assert_eq!(data["tunnel"]["connections"], Value::Null);
        assert_eq!(data["tunnel"]["cfError"], Value::Null);
    }

    #[test]
    fn published_names_drop_the_catch_all_and_sort_as_node_does() {
        let ingress = ok(json!({"result": {"config": {"ingress": [
            {"hostname": "b.example.org", "service": "http://traefik:8888"},
            {"hostname": "a-b.example.org"},
            {"hostname": "", "service": "x"},
            {"hostname": "a.example.org", "service": "http://traefik:8888"},
            {"service": "http_status:404"}]}}}));
        assert_eq!(
            published(&ingress),
            json!([{"hostname": "a-b.example.org", "service": ""},
                   {"hostname": "a.example.org", "service": "http://traefik:8888"},
                   {"hostname": "b.example.org", "service": "http://traefik:8888"}])
        );
        assert_eq!(published(&json!({"status": 403, "value": null})), json!([]));
    }
}
