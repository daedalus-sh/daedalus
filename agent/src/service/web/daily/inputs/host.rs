//! The host reader's inputs: Pi-hole's FTL and the LAN router, read from the
//! host's own network namespace by `daedalus-host-reader`
//! (`agent/edge/src/host.rs`). Each fill is the app's own shaping of one
//! read (`network/data/`: `dns-resolver.ts`, `general.ts`, `dhcp.ts`), over
//! the closed projection the reader answers with (`daedalus_queries::host`).
use super::{put, Path, Result, Value};
use anyhow::{ensure, Context};
use daedalus_queries::host::{Read, REPLY};
use serde_json::json;
use std::{
    os::unix::fs::MetadataExt,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
};

/// One read, from the reader serving `socket`. The reader runs as a dynamic
/// user, so its uid is not bound ahead: it is the owner of the socket's
/// directory, which systemd creates for that unit alone, and is neither root
/// nor this process's own.
pub(super) async fn read(socket: &Path, read: Read) -> Result<Value> {
    read_frame(socket, read.frame()).await
}
async fn read_frame(socket: &Path, frame: [u8; 16]) -> Result<Value> {
    ensure!(socket.is_absolute(), "missing host socket");
    let dir = socket.parent().context("no host directory")?;
    let owner = tokio::fs::metadata(dir).await?.uid();
    let own = tokio::fs::metadata("/proc/self").await?.uid();
    let mut reader = UnixStream::connect(socket).await?;
    let peer = reader.peer_cred()?.uid();
    ensure!(
        owner != 0 && owner != own && peer == owner,
        "unexpected host peer"
    );
    reader.write_all(&frame).await?;
    let mut body = Vec::new();
    reader.take(REPLY as u64 + 1).read_to_end(&mut body).await?;
    ensure!(body.len() <= REPLY, "oversized host reply");
    Ok(serde_json::from_slice(&body)?)
}

/// A JavaScript number as `JSON.stringify` writes it: integral values as
/// integers, a non-finite one as `null`.
fn num(n: f64) -> Value {
    if !n.is_finite() {
        Value::Null
    } else if n.fract() == 0.0 && n.abs() < 9e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

/// `x ?? null` for a number.
fn or_null(v: &Value) -> Value {
    if v.is_number() {
        v.clone()
    } else {
        Value::Null
    }
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// The resolvers Pi-hole is declared to forward to (`networkFacts()`'s
/// `dnsUpstreams`), from the export's `network.json`; none when it cannot
/// be read, as the app's `EMPTY`.
async fn declared() -> Vec<String> {
    let Some(dir) = std::env::var_os("DAEDALUS_CONTROLLER_EXPORT") else {
        return vec![];
    };
    super::feeds::snapshot(
        &Path::new(&dir).join("network.json"),
        None,
        |data: Option<&Value>| {
            Some(match data?.get("dnsUpstreams") {
                None => vec![],
                Some(list) => list
                    .as_array()?
                    .iter()
                    .map(|v| v.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()?,
            })
        },
    )
    .await
    .unwrap_or_default()
}

/// DNS's upstreams read (`/api/stats/upstreams`): `answered`,
/// `queries.total` and `upstreams`.
pub(super) async fn upstreams(data: &mut Value, socket: &Path) -> Result<()> {
    let (reply, declared) = tokio::join!(read(socket, Read::Upstreams), declared());
    resolver_upstreams(data, &reply?, &declared);
    Ok(())
}

fn resolver_upstreams(data: &mut Value, reply: &Value, declared: &[String]) {
    let rows = reply["upstreams"].as_array().cloned().unwrap_or_default();
    let total = reply["total_queries"].as_f64();
    let forwarded = reply["forwarded_queries"].as_f64().unwrap_or(0.0);
    let count_of = |ip: &str| {
        rows.iter()
            .find(|u| u["ip"] == ip)
            .and_then(|u| u["count"].as_f64())
            .unwrap_or(0.0)
    };
    let (cached, blocked) = (count_of("cache"), count_of("blocklist"));
    let local = total.map_or(0.0, |t| (t - cached - blocked - forwarded).max(0.0));
    put(
        data,
        "/resolver/answered",
        json!({"local": num(local), "cached": num(cached), "forwarded": num(forwarded), "blocked": num(blocked)}),
    );
    put(
        data,
        "/resolver/queries/total",
        total.map_or(Value::Null, num),
    );
    let mut list: Vec<Value> = rows
        .iter()
        .filter(|u| u["ip"].is_string() && u["ip"] != "cache" && u["ip"] != "blocklist")
        .map(|u| {
            let ip = u["ip"].as_str().unwrap_or_default();
            let reply_ms = u["statistics"]["response"]
                .as_f64()
                .filter(|r| *r != 0.0)
                .map_or(Value::Null, |r| num(r * 1000.0));
            json!({
                "ip": ip,
                "name": u["name"].as_str().unwrap_or_default(),
                "count": u["count"].as_f64().map_or(json!(0), num),
                "replyMs": reply_ms,
                "declared": declared.iter().any(|d| d == ip),
            })
        })
        .collect();
    list.sort_by(|a, b| {
        let count = |v: &Value| v["count"].as_f64().unwrap_or(0.0);
        count(b).total_cmp(&count(a))
    });
    put(data, "/resolver/upstreams", Value::Array(list));
}

/// DNS's summary read: `queries.blockedPct` and `lists.gravity`.
pub(super) async fn summary(data: &mut Value, socket: &Path) -> Result<()> {
    let reply = read(socket, Read::Summary).await?;
    put(
        data,
        "/resolver/queries/blockedPct",
        or_null(&reply["queries"]["percent_blocked"]),
    );
    put(
        data,
        "/resolver/lists/gravity",
        or_null(&reply["gravity"]["domains_being_blocked"]),
    );
    Ok(())
}

/// DNS's FTL read: `queries.perSecond`, `clients`, `lists.allowed` and
/// `lists.denied`.
pub(super) async fn ftl(data: &mut Value, socket: &Path) -> Result<()> {
    let reply = read(socket, Read::Ftl).await?;
    let ftl = &reply["ftl"];
    put(
        data,
        "/resolver/queries/perSecond",
        or_null(&ftl["query_frequency"]),
    );
    put(
        data,
        "/resolver/clients",
        json!({"total": or_null(&ftl["clients"]["total"]), "active": or_null(&ftl["clients"]["active"])}),
    );
    let domains = &ftl["database"]["domains"];
    put(
        data,
        "/resolver/lists/allowed",
        or_null(&domains["allowed"]["total"]),
    );
    put(
        data,
        "/resolver/lists/denied",
        or_null(&domains["denied"]["total"]),
    );
    Ok(())
}

/// DNS's metrics read: the cache.
pub(super) async fn cache(data: &mut Value, socket: &Path) -> Result<()> {
    let reply = read(socket, Read::Cache).await?;
    let cache = &reply["metrics"]["dns"]["cache"];
    put(
        data,
        "/resolver/cache",
        json!({
            "size": or_null(&cache["size"]),
            "inserted": or_null(&cache["inserted"]),
            "evicted": or_null(&cache["evicted"]),
            "expired": or_null(&cache["expired"]),
        }),
    );
    Ok(())
}

/// DNS's query types (`queryTypes`): those asked at all, most asked first.
pub(super) async fn types(data: &mut Value, socket: &Path) -> Result<()> {
    let reply = read(socket, Read::QueryTypes).await?;
    put(data, "/resolver/types", query_types(&reply));
    Ok(())
}

fn query_types(reply: &Value) -> Value {
    let mut rows: Vec<(String, f64, Value)> = reply["types"]
        .as_object()
        .map(|o| {
            o.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_f64()?, v.clone())))
                .filter(|(_, n, _)| *n > 0.0)
                .collect()
        })
        .unwrap_or_default();
    // Stable count sorting preserves FTL object order for equal counts.
    // The metadata can only order existing numeric entries, never add one.
    let position: std::collections::BTreeMap<_, _> = reply["order"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, k)| Some((k.as_str()?, i)))
        .collect();
    rows.sort_by(|a, b| {
        b.1.total_cmp(&a.1).then_with(|| {
            let rank = |key: &str| position.get(key).copied().unwrap_or(usize::MAX);
            rank(&a.0).cmp(&rank(&b.0))
        })
    });
    Value::Array(
        rows.into_iter()
            .map(|(label, _, value)| json!({"label": label, "value": value}))
            .collect(),
    )
}

/// DNS's history (`hourly`): FTL's ten-minute buckets summed into hours, the
/// newest 24, each labelled with its local hour.
pub(super) async fn history(data: &mut Value, socket: &Path) -> Result<()> {
    let reply = read(socket, Read::History).await?;
    put(
        data,
        "/resolver/history",
        hourly(&reply, |hour| {
            use chrono::TimeZone;
            chrono::Local
                .timestamp_opt(hour, 0)
                .single()
                .map(|t| t.format("%H:%M").to_string())
        }),
    );
    Ok(())
}

fn hourly(reply: &Value, label: impl Fn(i64) -> Option<String>) -> Value {
    let mut by: std::collections::BTreeMap<i64, [f64; 3]> = Default::default();
    for bucket in reply["history"].as_array().into_iter().flatten() {
        let Some(ts) = bucket["timestamp"].as_f64() else {
            continue;
        };
        let hour = (ts / 3600.0).floor() as i64 * 3600;
        let acc = by.entry(hour).or_default();
        // A count FTL left out makes the hour's sum NaN, as `+= undefined`.
        for (i, key) in ["total", "blocked", "forwarded"].into_iter().enumerate() {
            acc[i] += bucket[key].as_f64().unwrap_or(f64::NAN);
        }
    }
    let skip = by.len().saturating_sub(24);
    Value::Array(
        by.into_iter()
            .skip(skip)
            .map(|(hour, [total, blocked, forwarded])| {
                json!({
                    "label": label(hour),
                    "total": num(total),
                    "blocked": num(blocked),
                    "forwarded": num(forwarded),
                })
            })
            .collect(),
    )
}

/// DNS's database read: `store`.
pub(super) async fn store(data: &mut Value, socket: &Path) -> Result<()> {
    let reply = read(socket, Read::Database).await?;
    put(data, "/resolver/store", resolver_store(&reply, now()));
    Ok(())
}

fn resolver_store(reply: &Value, now: f64) -> Value {
    json!({
        "queries": or_null(&reply["queries_disk"]),
        "sinceSeconds": reply["earliest_timestamp_disk"].as_f64().map_or(Value::Null, |t| num(now - t)),
        "bytes": or_null(&reply["size"]),
    })
}

/// DNS's blocking read: `blocking`.
pub(super) async fn blocking(data: &mut Value, socket: &Path) -> Result<()> {
    let reply = read(socket, Read::Blocking).await?;
    put(data, "/resolver/blocking", resolver_blocking(&reply));
    Ok(())
}

fn resolver_blocking(reply: &Value) -> Value {
    json!({
        "on": reply["blocking"].as_str().map(|b| b == "enabled"),
        "resumesIn": or_null(&reply["timer"]),
    })
}

/// Only simultaneous ownership of both fields on the same reader permits
/// the one-session General read. Independent and comparison fills stay single.
pub(super) async fn lookups(data: &mut Value, socket: &Path) -> Result<()> {
    let reply = read_frame(socket, daedalus_queries::host::LOOKUPS).await?;
    let Some([domains, clients]) = reply.as_array().map(Vec::as_slice) else {
        anyhow::bail!("invalid host lookups reply")
    };
    fill_domains(data, domains);
    fill_clients(data, clients);
    Ok(())
}

/// General's top lookups (`loadAsked`): `dns.queries` and `dns.topDomains`.
pub(super) async fn domains(data: &mut Value, socket: &Path) -> Result<()> {
    fill_domains(data, &read(socket, Read::TopDomains).await?);
    Ok(())
}
fn fill_domains(data: &mut Value, reply: &Value) {
    put(data, "/dns/queries", or_null(&reply["total_queries"]));
    let top: Vec<Value> = reply["domains"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| {
            json!({
                "label": d["domain"].as_str().unwrap_or("?"),
                "value": d["count"].as_f64().map_or(json!(0), num),
            })
        })
        .collect();
    put(data, "/dns/topDomains", Value::Array(top));
}

/// General's lookups from the box itself (`loadAsked`): `dns.fromBox`, the
/// loopback client's count.
pub(super) async fn clients(data: &mut Value, socket: &Path) -> Result<()> {
    fill_clients(data, &read(socket, Read::TopClients).await?);
    Ok(())
}
fn fill_clients(data: &mut Value, reply: &Value) {
    let from_box = reply["clients"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["ip"] == "127.0.0.1")
        .map_or(Value::Null, |c| or_null(&c["count"]));
    put(data, "/dns/fromBox", from_box);
}

/// General's router (`loadRouter`): model, hardware revision, firmware and
/// build date from the router's own version stamp.
pub(super) async fn router(data: &mut Value, socket: &Path) -> Result<()> {
    let reply = read(socket, Read::Router).await?;
    router_stamp(data, &reply);
    Ok(())
}

fn router_stamp(data: &mut Value, reply: &Value) {
    let parts: Option<Vec<&str>> = reply
        .as_array()
        .filter(|a| a.len() == 3)
        .and_then(|a| a.iter().map(Value::as_str).collect());
    let (model, hardware, firmware, built) = match parts.as_deref() {
        Some([first, firmware, stamp]) => {
            // `/^(.*?)(v\d+)$/`: the lazy first group leaves the revision
            // the earliest `v` after which only digits follow.
            let revision = (0..first.len()).find(|&i| {
                let rest = &first.as_bytes()[i..];
                rest.len() > 1 && rest[0] == b'v' && rest[1..].iter().all(u8::is_ascii_digit)
            });
            let (model, hardware) = match revision {
                Some(i) => (json!(&first[..i]), json!(&first[i..])),
                None => (json!(first), Value::Null),
            };
            let built: String = stamp.chars().take(10).collect();
            (
                model,
                hardware,
                json!(firmware),
                if built.is_empty() {
                    Value::Null
                } else {
                    json!(built)
                },
            )
        }
        _ => (Value::Null, Value::Null, Value::Null, Value::Null),
    };
    put(data, "/router/model", model);
    put(data, "/router/hardware", hardware);
    put(data, "/router/firmware", firmware);
    put(data, "/router/built", built);
}

/// DHCP's counters (`dhcpConfig`'s `counters`), from FTL's metrics.
pub(super) async fn counters(data: &mut Value, socket: &Path) -> Result<()> {
    let reply = read(socket, Read::Metrics).await?;
    let dhcp = &reply["metrics"]["dhcp"];
    put(
        data,
        "/dhcp/counters",
        json!({
            "offers": or_null(&dhcp["offer"]),
            "acks": or_null(&dhcp["ack"]),
            "declines": or_null(&dhcp["decline"]),
            "nak": or_null(&dhcp["nak"]),
        }),
    );
    Ok(())
}

/// DHCP's devices (`loadDevices`): FTL's network table merged with the
/// declared reservations the tab already carries (`dhcp.reservations`).
pub(super) async fn devices(data: &mut Value, socket: &Path) -> Result<()> {
    let reply = read(socket, Read::Devices).await?;
    let merged = merge_devices(&reply, &data["dhcp"]["reservations"], now());
    put(data, "/devices", merged);
    Ok(())
}

fn merge_devices(reply: &Value, reservations: &Value, now: f64) -> Value {
    let reservations = reservations.as_array().cloned().unwrap_or_default();
    let lower = |v: &Value| v.as_str().unwrap_or_default().to_lowercase();
    let fixed = |mac: &str| reservations.iter().rev().find(|r| lower(&r["mac"]) == mac);
    let mut seen: Vec<Value> = reply["devices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["interface"] != "lo")
        .map(|d| {
            let ips: Vec<&Value> = d["ips"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|a| a["ip"].as_str().is_some_and(|ip| !ip.contains(':')))
                .collect();
            // The newest address; the first of equals, as a stable sort.
            let mut best: Option<&Value> = None;
            for a in &ips {
                let at = a["lastSeen"].as_f64().unwrap_or(0.0);
                if best.is_none_or(|b| at > b["lastSeen"].as_f64().unwrap_or(0.0)) {
                    best = Some(a);
                }
            }
            let mac = d["hwaddr"].as_str().unwrap_or("?").to_lowercase();
            let res = fixed(&mac);
            let announced = best
                .and_then(|b| b["name"].as_str())
                .filter(|n| !n.is_empty());
            let name = match res {
                Some(r) => r["name"].clone(),
                None => json!(announced),
            };
            json!({
                "name": name,
                "ip": best.and_then(|b| b["ip"].as_str()).unwrap_or("?"),
                "mac": mac,
                "queries": d["numQueries"].as_f64().map_or(json!(0), num),
                "lastSeenAgo": num(now - d["lastQuery"].as_f64().unwrap_or(0.0)),
                "knownForDays": num((now - d["firstSeen"].as_f64().unwrap_or(now)) / 86400.0),
                "reserved": res.is_some(),
            })
        })
        .collect();
    let known: std::collections::BTreeSet<String> = seen
        .iter()
        .filter_map(|d| d["mac"].as_str().map(str::to_owned))
        .collect();
    seen.extend(
        reservations
            .iter()
            .filter(|r| !known.contains(&lower(&r["mac"])))
            .map(|r| {
                json!({
                    "name": r["name"], "ip": r["ip"], "mac": lower(&r["mac"]),
                    "queries": 0, "lastSeenAgo": null, "knownForDays": null, "reserved": true,
                })
            }),
    );
    seen.sort_by(|a, b| {
        let age = |v: &Value| v["lastSeenAgo"].as_f64().unwrap_or(f64::INFINITY);
        age(a).total_cmp(&age(b))
    });
    Value::Array(seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstreams_split_what_ftl_answered() {
        let mut data = json!({});
        let reply = json!({
            "upstreams": [
                {"ip": "cache", "count": 40},
                {"ip": "8.8.4.4", "name": "dns.google", "count": 5, "statistics": {"response": 0}},
                {"ip": "blocklist", "count": 10},
                {"ip": "8.8.8.8", "name": "dns.google", "count": 30, "statistics": {"response": 0.0125}},
                {"name": "no ip", "count": 99}
            ],
            "total_queries": 100, "forwarded_queries": 35
        });
        resolver_upstreams(&mut data, &reply, &["8.8.8.8".into()]);
        assert_eq!(
            data["resolver"],
            json!({
                "answered": {"local": 15, "cached": 40, "forwarded": 35, "blocked": 10},
                "queries": {"total": 100},
                "upstreams": [
                    {"ip": "8.8.8.8", "name": "dns.google", "count": 30, "replyMs": 12.5, "declared": true},
                    {"ip": "8.8.4.4", "name": "dns.google", "count": 5, "replyMs": null, "declared": false}
                ]
            })
        );
        // FTL did not answer: what `loadResolver` gives from a null read.
        let mut data = json!({});
        resolver_upstreams(&mut data, &Value::Null, &[]);
        assert_eq!(
            data["resolver"],
            json!({"answered": {"local": 0, "cached": 0, "forwarded": 0, "blocked": 0},
                   "queries": {"total": null}, "upstreams": []})
        );
    }

    #[test]
    fn types_history_store_and_blocking_are_the_app_s() {
        assert_eq!(
            query_types(&json!({"types": {"A": 5, "AAAA": 9, "MX": 0}})),
            json!([{"label": "AAAA", "value": 9}, {"label": "A", "value": 5}])
        );
        assert_eq!(
            query_types(
                &json!({"types":{"TXT":3,"AAAA":3,"A":5},"order":["TXT","discard","AAAA","A"]})
            ),
            json!([{"label":"A","value":5},{"label":"TXT","value":3},{"label":"AAAA","value":3}])
        );
        let buckets: Vec<Value> = (0..156)
            .map(|i| json!({"timestamp": 3600 * 10 + i * 600, "total": 2, "cached": 1, "blocked": 1, "forwarded": 0}))
            .collect();
        let hours = hourly(&json!({"history": buckets}), |h| {
            Some(format!("{}", h / 3600))
        });
        let hours = hours.as_array().unwrap();
        assert_eq!(hours.len(), 24);
        assert_eq!(
            hours[23],
            json!({"label": "35", "total": 12, "blocked": 6, "forwarded": 0})
        );
        assert_eq!(hours[0]["label"], "12");
        assert_eq!(
            hourly(&json!({"history": [{"timestamp": 0, "total": 1}]}), |_| {
                None
            }),
            json!([{"label": null, "total": 1, "blocked": null, "forwarded": null}])
        );
        assert_eq!(
            resolver_store(
                &json!({"size": 4096, "queries_disk": 7, "earliest_timestamp_disk": 100}),
                160.5
            ),
            json!({"queries": 7, "sinceSeconds": 60.5, "bytes": 4096})
        );
        assert_eq!(
            resolver_store(&Value::Null, 1.0),
            json!({"queries": null, "sinceSeconds": null, "bytes": null})
        );
        assert_eq!(
            resolver_blocking(&json!({"blocking": "disabled", "timer": 30})),
            json!({"on": false, "resumesIn": 30})
        );
        assert_eq!(
            resolver_blocking(&Value::Null),
            json!({"on": null, "resumesIn": null})
        );
    }

    #[test]
    fn the_router_stamp_splits_as_load_router_does() {
        let mut data = json!({"router": {"product": "kept"}});
        router_stamp(
            &mut data,
            &json!(["AXE75v1", "1.10.5", "2025-11-26T09:34:41.954Z"]),
        );
        assert_eq!(
            data["router"],
            json!({"product": "kept", "model": "AXE75", "hardware": "v1", "firmware": "1.10.5", "built": "2025-11-26"})
        );
        // The lazy group: the earliest `v` that only digits follow.
        router_stamp(&mut data, &json!(["Av2v3", "f", "d"]));
        assert_eq!(data["router"]["model"], "Av2");
        assert_eq!(data["router"]["hardware"], "v3");
        router_stamp(&mut data, &json!(["Archer", "f", "d"]));
        assert_eq!(data["router"]["model"], "Archer");
        assert_eq!(data["router"]["hardware"], Value::Null);
        router_stamp(&mut data, &Value::Null);
        assert_eq!(
            data["router"],
            json!({"product": "kept", "model": null, "hardware": null, "firmware": null, "built": null})
        );
    }

    #[test]
    fn devices_merge_the_reservations_on_the_hardware_address() {
        let reply = json!({"devices": [
            {"hwaddr": "00:00:00:00:00:00", "interface": "lo", "lastQuery": 99, "numQueries": 9},
            {"hwaddr": "AA:BB:CC:00:00:01", "interface": "enp3s0", "firstSeen": 0, "lastQuery": 900, "numQueries": 3,
             "ips": [{"ip": "192.168.0.9", "name": "old", "lastSeen": 1},
                     {"ip": "fe80::1", "name": "v6", "lastSeen": 5},
                     {"ip": "192.168.0.10", "name": "", "lastSeen": 2}]},
            {"hwaddr": "aa:bb:cc:00:00:02", "interface": "enp3s0", "firstSeen": 86400, "lastQuery": 990,
             "ips": [{"ip": "192.168.0.11", "name": "phone", "lastSeen": 3}]}
        ]});
        let reservations = json!([
            {"mac": "aa:bb:cc:00:00:01", "ip": "192.168.0.10", "name": "printer"},
            {"mac": "aa:bb:cc:00:00:03", "ip": "192.168.0.12", "name": "tv"}
        ]);
        assert_eq!(
            merge_devices(&reply, &reservations, 1000.0),
            json!([
                {"name": "phone", "ip": "192.168.0.11", "mac": "aa:bb:cc:00:00:02", "queries": 0,
                 "lastSeenAgo": 10, "knownForDays": num((1000.0 - 86400.0) / 86400.0), "reserved": false},
                {"name": "printer", "ip": "192.168.0.10", "mac": "aa:bb:cc:00:00:01", "queries": 3,
                 "lastSeenAgo": 100, "knownForDays": num(1000.0 / 86400.0), "reserved": true},
                {"name": "tv", "ip": "192.168.0.12", "mac": "aa:bb:cc:00:00:03", "queries": 0,
                 "lastSeenAgo": null, "knownForDays": null, "reserved": true}
            ])
        );
        assert_eq!(merge_devices(&Value::Null, &Value::Null, 1.0), json!([]));
    }

    #[tokio::test]
    async fn a_reader_owned_by_this_uid_is_refused() {
        let dir = std::env::temp_dir().join(format!("host-read-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("host.sock");
        let _ = std::fs::remove_file(&socket);
        let _listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let refused = read(&socket, Read::Summary).await.unwrap_err();
        assert!(refused.to_string().contains("unexpected host peer"));
        assert!(read(Path::new("host.sock"), Read::Summary).await.is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
