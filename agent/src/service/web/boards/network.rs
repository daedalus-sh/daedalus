//! Network (app/src/modules/network/data/): every service read is the
//! controller's input (`network.*`); what Node writes is each tab's skeleton
//! and the facts the exports carry (the web apps' hostnames, the LAN names,
//! the DHCP pool and its reservations, the VPN exits).
use super::super::operations::OpError;
use super::{arr, b, empty_gap, n, o, opt, pending_gap, s, Facts, Load, J, NULL};
use serde_json::Value;

pub(super) async fn load(f: &Facts, tab: &str) -> Load {
    match tab {
        "general" => Ok(general(f).await),
        "wireguard" => Ok(wireguard(f).await),
        "proxy" => Ok(proxy(f).await),
        "dns" => Ok(dns(f).await),
        "dhcp" => Ok(dhcp(f).await),
        "outbound" => Ok(outbound(f).await),
        "intercept" => Ok(intercept(f)),
        _ => Err(OpError::Failed),
    }
}

/// `DAYS` (network/data/shared.ts).
const DAYS: f64 = 14.0;

/// `loadGeneral`.
async fn general(f: &Facts) -> J {
    let hop = |id: &str, label: &str| {
        o(vec![
            ("id", s(id)),
            ("label", s(label)),
            ("up", NULL),
            ("rttMs", NULL),
            ("history", arr()),
        ])
    };
    o(vec![
        ("currentState", s("pending")),
        ("historyState", s("pending")),
        (
            "wire",
            o(vec![
                ("inMbps", NULL),
                ("outMbps", NULL),
                ("inHistory", arr()),
                ("outHistory", arr()),
                ("inDay", NULL),
                ("outDay", NULL),
                ("linkMbps", NULL),
            ]),
        ),
        (
            "line",
            o(vec![
                ("down", NULL),
                ("up", NULL),
                ("ping", NULL),
                ("url", f.web_app_url("myspeed").await),
                ("downHistory", arr()),
                ("upHistory", arr()),
                ("pingHistory", arr()),
            ]),
        ),
        (
            "hops",
            J::Arr(vec![
                hop("gateway", "The router"),
                hop("internet", "Past it"),
            ]),
        ),
        (
            "router",
            o(vec![
                ("model", NULL),
                ("hardware", NULL),
                ("firmware", NULL),
                ("built", NULL),
                ("product", s(&f.env("ROUTER_PRODUCT").unwrap_or_default())),
                (
                    "gateway",
                    s(&f.gateway_ip().await.unwrap_or_else(|| "—".into())),
                ),
                ("lan", s(&f.lan_ip().await)),
                ("wan", NULL),
                ("wanError", NULL),
                (
                    "adminUrl",
                    s(&f.env("ROUTER_ADMIN_URL").unwrap_or_default()),
                ),
            ]),
        ),
        (
            "proxy",
            o(vec![("rpm", NULL), ("routers", NULL), ("spark", arr())]),
        ),
        ("services", arr()),
        (
            "dns",
            o(vec![
                ("queries", NULL),
                ("fromBox", NULL),
                ("topDomains", arr()),
            ]),
        ),
    ])
}

/// `loadInbound`.
async fn wireguard(f: &Facts) -> J {
    let version = f.image_tag("wg-easy");
    let wg = o(vec![
        ("version", opt(version.as_deref())),
        ("gap", pending_gap(opt(version.as_deref()))),
        (
            "counts",
            o(vec![
                ("configured", NULL),
                ("enabled", NULL),
                ("connected", NULL),
            ]),
        ),
        ("peers", arr()),
        ("daily", arr()),
        ("url", f.web_app_url("wg-easy").await),
    ]);
    let tunnel = o(vec![
        ("version", NULL),
        ("gap", empty_gap()),
        ("status", NULL),
        ("connections", NULL),
        ("originIp", NULL),
        ("edges", arr()),
        ("heldForSeconds", NULL),
        ("rttMs", NULL),
        ("requestsPerHour", NULL),
        ("errors", NULL),
        ("inFlight", NULL),
        ("daily", arr()),
        ("published", arr()),
        ("cfError", NULL),
    ]);
    let version = f.env("DDCLIENT_VERSION");
    let interval = f.env("DDNS_INTERVAL").unwrap_or_default();
    // `/^(\d+)s?$/`.
    let digits = interval.strip_suffix('s').unwrap_or(&interval);
    let seconds = (!digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()))
        .then(|| digits.parse::<f64>().ok())
        .flatten();
    let ddns = o(vec![
        ("version", opt(version.as_deref())),
        ("gap", pending_gap(opt(version.as_deref()))),
        ("host", s(&f.env("DDNS_HOST").unwrap_or_default())),
        ("intervalSeconds", seconds.map_or(NULL, n)),
        ("resolved", NULL),
        ("ttl", NULL),
        ("actual", NULL),
        ("lastRunAt", NULL),
        ("nextRunAt", NULL),
        ("history", arr()),
        ("logState", s("pending")),
        (
            "lookupFailures",
            o(vec![("day", NULL), ("week", NULL), ("month", NULL)]),
        ),
        ("monitored", b(false)),
        ("needs", needs(f).await),
    ]);
    o(vec![
        ("wireguard", wg),
        ("tunnel", tunnel),
        ("ddns", ddns),
        ("metricsState", s("pending")),
    ])
}

/// `publishingFacts().directIngress`, by port (a stable sort).
async fn needs(f: &Facts) -> J {
    let rows = f
        .publishing()
        .await
        .and_then(|p| p.get("directIngress").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    let mut rows: Vec<(f64, J)> = rows
        .iter()
        .map(|r| {
            let port = r["port"].as_f64().unwrap_or(0.0);
            (
                port,
                o(vec![
                    ("name", s(r["name"].as_str().unwrap_or_default())),
                    ("port", n(port)),
                    ("proto", s(r["proto"].as_str().unwrap_or_default())),
                    (
                        "note",
                        s(r.get("note").and_then(Value::as_str).unwrap_or("")),
                    ),
                ]),
            )
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    J::Arr(rows.into_iter().map(|(_, r)| r).collect())
}

/// `loadProxy`.
async fn proxy(f: &Facts) -> J {
    o(vec![
        (
            "dashboardUrl",
            s(&format!("{}/dashboard/", f.base("traefik-dashboard").await)),
        ),
        ("version", NULL),
        ("codename", NULL),
        ("gap", empty_gap()),
        ("upSeconds", NULL),
        (
            "counts",
            o(vec![
                ("routers", NULL),
                ("services", NULL),
                ("middlewares", NULL),
                ("errors", n(0.0)),
            ]),
        ),
        ("config", o(vec![("reloadedAgo", NULL), ("reloads", NULL)])),
        (
            "traffic",
            o(vec![
                ("rpm", NULL),
                ("open", NULL),
                ("byEntrypoint", arr()),
                ("byService", arr()),
                ("byCode", arr()),
                ("summaryState", s("pending")),
                ("dailyState", s("pending")),
                ("daily", arr()),
                ("p95Ms", NULL),
            ]),
        ),
        ("routes", arr()),
        ("routerNames", arr()),
        ("windowDays", n(DAYS)),
        ("certs", arr()),
        ("tls", arr()),
    ])
}

/// `stripBaseDomain`.
fn strip_base(domain: &str, host: &str) -> String {
    host.strip_suffix(&format!(".{domain}"))
        .unwrap_or(host)
        .to_owned()
}

/// `loadDns`: the resolver's and the zone's skeletons, and the LAN names
/// against the published ones.
async fn dns(f: &Facts) -> J {
    let version = f.env("PIHOLE_VERSION");
    let zero = || n(0.0);
    let resolver = o(vec![
        ("version", opt(version.as_deref())),
        ("gap", pending_gap(opt(version.as_deref()))),
        ("blocking", o(vec![("on", NULL), ("resumesIn", NULL)])),
        (
            "answered",
            o(vec![
                ("local", zero()),
                ("cached", zero()),
                ("forwarded", zero()),
                ("blocked", zero()),
            ]),
        ),
        (
            "queries",
            o(vec![
                ("total", NULL),
                ("perSecond", NULL),
                ("blockedPct", NULL),
            ]),
        ),
        ("clients", o(vec![("total", NULL), ("active", NULL)])),
        (
            "lists",
            o(vec![("gravity", NULL), ("allowed", NULL), ("denied", NULL)]),
        ),
        (
            "cache",
            o(vec![
                ("size", NULL),
                ("inserted", NULL),
                ("evicted", NULL),
                ("expired", NULL),
            ]),
        ),
        ("upstreams", arr()),
        ("types", arr()),
        ("history", arr()),
        (
            "store",
            o(vec![
                ("queries", NULL),
                ("sinceSeconds", NULL),
                ("bytes", NULL),
            ]),
        ),
    ]);
    let domain = f.base_domain();
    let lan = lan_hosts(f).await;
    let box_ip = f.lan_ip().await;
    let mut lan_set: Vec<&str> = lan.iter().map(|(_, h)| h.as_str()).collect();
    lan_set.sort_unstable();
    lan_set.dedup();
    let mut published: Vec<String> = match f.publishing().await {
        Some(p) => super::super::site::doors::web_app_hostnames(&p)
            .unwrap_or_default()
            .into_iter()
            .map(|(_, h)| h)
            .collect(),
        None => vec![],
    };
    published.sort();
    published.dedup();
    let without_lan: Vec<J> = published
        .iter()
        .filter(|h| lan_set.binary_search(&h.as_str()).is_err())
        .map(|h| s(h))
        .collect();
    let zone = o(vec![
        ("domain", s(&domain)),
        (
            "registration",
            o(vec![
                ("registrar", NULL),
                ("registrarUrl", NULL),
                ("expiresIn", NULL),
                ("expiresOn", NULL),
                ("registeredAgo", NULL),
                ("changedAgo", NULL),
                ("status", arr()),
                ("signed", NULL),
                ("nameservers", arr()),
                (
                    "note",
                    s("The registry\u{2019}s RDAP service did not answer."),
                ),
            ]),
        ),
        (
            "cf",
            o(vec![
                ("status", NULL),
                ("plan", NULL),
                ("dnssec", NULL),
                ("createdAgo", NULL),
                ("records", NULL),
            ]),
        ),
        ("names", arr()),
        ("elsewhere", arr()),
        ("leftovers", arr()),
        ("mail", arr()),
        ("unclassified", arr()),
        (
            "tally",
            o(vec![
                ("total", NULL),
                ("house", zero()),
                ("mail", zero()),
                ("elsewhere", zero()),
                ("leftovers", zero()),
                ("unclassified", zero()),
            ]),
        ),
        ("changed", arr()),
        ("lanOnly", n(lan_set.len() as f64)),
        (
            "drift",
            o(vec![
                ("publishedWithoutLan", J::Arr(without_lan)),
                ("lanWithoutRoute", arr()),
                ("tunnelWithoutApp", arr()),
            ]),
        ),
        ("note", s("Cloudflare did not answer for this zone.")),
    ]);
    let names = lan
        .iter()
        .map(|(ip, host)| {
            o(vec![
                ("fqdn", s(host)),
                ("short", s(&strip_base(&domain, host))),
                ("ip", s(ip)),
                ("elsewhere", b(*ip != box_ip)),
                ("served", NULL),
                ("public", b(false)),
            ])
        })
        .collect();
    o(vec![
        ("resolver", resolver),
        ("zone", zone),
        ("admin", f.web_app_url("pihole").await),
        ("lan", J::Arr(names)),
    ])
}

/// `networkFacts().lanHosts`: `(ip, host)` in the export's order.
async fn lan_hosts(f: &Facts) -> Vec<(String, String)> {
    f.network()
        .await
        .and_then(|v| v.get("lanHosts").and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .iter()
        .map(|h| {
            (
                h["ip"].as_str().unwrap_or_default().to_owned(),
                h["host"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// `Number(s)` for an address part: blank is 0, anything not a decimal NaN.
fn js_number(part: &str) -> f64 {
    let t = part.trim();
    if t.is_empty() {
        return 0.0;
    }
    if t.bytes()
        .any(|c| c.is_ascii_alphabetic() && !matches!(c, b'e' | b'E'))
        || t.contains("inf")
    {
        return f64::NAN;
    }
    t.parse().unwrap_or(f64::NAN)
}
/// `cmpIp`: part by part; a NaN difference is not 0, so it decides (as V8's
/// sort reads a comparator's NaN: not less, so the pair stays).
fn cmp_ip(a: &str, b: &str) -> std::cmp::Ordering {
    let parts = |s: &str| s.split('.').map(js_number).collect::<Vec<_>>();
    let (x, y) = (parts(a), parts(b));
    for i in 0..4 {
        let d = x.get(i).copied().unwrap_or(0.0) - y.get(i).copied().unwrap_or(0.0);
        if d != 0.0 {
            return if d < 0.0 {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
    }
    std::cmp::Ordering::Equal
}

/// The reservations' lines (`loadReservationLines`): the render nix hands
/// the controller, as the app reads its mount. None where it does not read.
async fn reservation_lines() -> Option<Vec<String>> {
    let path = std::env::var_os("DAEDALUS_CONTROLLER_DHCP_HOSTS")?;
    let raw = tokio::fs::read(path).await.ok()?;
    Some(
        String::from_utf8_lossy(&raw)
            .split('\n')
            .map(|l| l.trim().to_owned())
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect(),
    )
}

/// `loadDhcp`.
async fn dhcp(f: &Facts) -> J {
    let cfg = f.network().await.and_then(|v| v.get("dhcp").cloned());
    let text = |k: &str| {
        s(cfg
            .as_ref()
            .and_then(|c| c.get(k))
            .and_then(Value::as_str)
            .unwrap_or(""))
    };
    let active = cfg
        .as_ref()
        .and_then(|c| c.get("active"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let lines = reservation_lines().await;
    let mut reservations: Vec<(String, String, String)> = lines
        .iter()
        .flatten()
        .map(|l| l.split(',').collect::<Vec<_>>())
        .filter(|p| p.len() >= 3)
        .map(|p| (p[0].to_lowercase(), p[1].to_owned(), p[2].to_owned()))
        .collect();
    // A stable sort, as `Array.prototype.sort` is.
    reservations.sort_by(|a, b| cmp_ip(&a.1, &b.1));
    let reservation = |(mac, ip, name): &(String, String, String)| {
        o(vec![("mac", s(mac)), ("ip", s(ip)), ("name", s(name))])
    };
    let device = |(mac, ip, name): &(String, String, String)| {
        o(vec![
            ("name", s(name)),
            ("ip", s(ip)),
            ("mac", s(&mac.to_lowercase())),
            ("queries", n(0.0)),
            ("lastSeenAgo", NULL),
            ("knownForDays", NULL),
            ("reserved", b(true)),
        ])
    };
    let pool = o(vec![
        ("active", b(active)),
        ("router", text("router")),
        ("start", text("start")),
        ("end", text("end")),
        ("leaseTime", text("leaseTime")),
        ("reservationsKnown", b(lines.is_some())),
        (
            "reservations",
            J::Arr(reservations.iter().map(reservation).collect()),
        ),
        (
            "counters",
            o(vec![
                ("offers", NULL),
                ("acks", NULL),
                ("declines", NULL),
                ("nak", NULL),
            ]),
        ),
    ]);
    o(vec![
        ("dhcp", pool),
        ("devices", J::Arr(reservations.iter().map(device).collect())),
        ("version", opt(f.env("PIHOLE_VERSION").as_deref())),
        ("admin", f.web_app_url("pihole").await),
    ])
}

/// `EMPTY_COMMITS` (lib/dashboard/github.ts).
pub(super) fn empty_commits() -> J {
    o(vec![
        ("running", NULL),
        ("builtOn", NULL),
        ("behind", arr()),
        ("note", NULL),
    ])
}

/// `loadOutbound`.
async fn outbound(f: &Facts) -> J {
    let declared = f
        .publishing()
        .await
        .and_then(|p| p.get("vpnEgress").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    if declared.is_empty() {
        return o(vec![
            ("tunnels", arr()),
            ("gluetun", empty_commits()),
            ("exporter", empty_gap()),
            (
                "note",
                s(
                    "No VPN egress declared. The list comes from fleet.vpnEgress, which \
                   mkGluetunInstance fills in. See platform/gluetun-lib.nix.",
                ),
            ),
        ]);
    }
    let now = super::pages::now_ms() as f64;
    let tunnels = declared.iter().map(|d| tunnel(d, now)).collect();
    o(vec![
        ("tunnels", J::Arr(tunnels)),
        ("gluetun", empty_commits()),
        ("exporter", pending_gap(NULL)),
        ("note", NULL),
        ("metricsState", s("pending")),
    ])
}

/// `Date.parse('<day>T00:00:00Z')` for the ISO date forms it reads.
fn day_ms(day: &str) -> Option<f64> {
    let d = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    // Only the strict `YYYY-MM-DD` form: chrono also takes shorter years.
    (day.len() == 10).then_some(())?;
    Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis() as f64)
}

/// `loadTunnel`.
fn tunnel(d: &Value, now: f64) -> J {
    let text = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
    let key_expiry = text("keyExpiry");
    let days = day_ms(&key_expiry).map(|e| js_round((e - now) / 86_400_000.0));
    let tenants = d
        .get("tenants")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|name| o(vec![("name", s(name)), ("up", NULL)]))
        .collect();
    o(vec![
        ("metricsJob", s(&text("job"))),
        ("key", s(&text("container"))),
        ("subject", s(&text("subject"))),
        ("provider", s(&text("provider"))),
        ("container", s(&text("container"))),
        ("exporter", s(&text("exporter"))),
        ("runbook", s(&text("runbook"))),
        (
            "portForwarding",
            b(d.get("portForwarding")
                .and_then(Value::as_bool)
                .unwrap_or(false)),
        ),
        ("up", NULL),
        ("keyExpiry", s(&key_expiry)),
        ("expiryDays", days.map_or(NULL, n)),
        (
            "exit",
            o(vec![
                ("ip", NULL),
                ("country", NULL),
                ("city", NULL),
                ("region", NULL),
                ("org", NULL),
                ("timezone", NULL),
            ]),
        ),
        ("port", NULL),
        ("uptime7d", NULL),
        ("daily", arr()),
        ("tenants", J::Arr(tenants)),
    ])
}

/// `Math.round`: halves go up.
pub(super) fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// `loadIntercept`: the declared tenants, nothing read yet.
fn intercept(f: &Facts) -> J {
    let version = f.env("INTERCEPT_VERSION");
    let declared = parse_tenants(f.env("INTERCEPT_TENANTS").as_deref());
    let gap = match &version {
        None => empty_gap(),
        Some(v) => pending_gap(s(v)),
    };
    let tenants = declared
        .iter()
        .map(|(name, note)| {
            o(vec![
                ("name", s(name)),
                ("note", s(note)),
                ("declared", b(true)),
                ("up", NULL),
                ("flows", n(0.0)),
                ("errors", n(0.0)),
                ("lastSeen", NULL),
                ("avgMs", NULL),
                ("sent", n(0.0)),
                ("received", n(0.0)),
            ])
        })
        .collect();
    o(vec![
        ("version", opt(version.as_deref())),
        ("gap", gap),
        ("metricsState", s("pending")),
        ("reachable", b(false)),
        ("startedAt", NULL),
        ("rules", arr()),
        ("tenants", J::Arr(tenants)),
        ("hosts", arr()),
        ("ca", NULL),
        ("caExpires", NULL),
        ("firstDay", NULL),
        ("recent", arr()),
        ("hourly", arr()),
        ("day", o(vec![("flows", NULL), ("failed", NULL)])),
    ])
}

/// `parseTenants`: the string-valued entries of a JSON object (an array's
/// by index), sorted by name as the loader sorts them (UTF-16 order).
fn parse_tenants(raw: Option<&str>) -> Vec<(String, String)> {
    let Some(v) = raw.and_then(|r| serde_json::from_str::<Value>(r).ok()) else {
        return vec![];
    };
    let mut out: Vec<(String, String)> = match &v {
        Value::Object(m) => m
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
            .collect(),
        Value::Array(a) => a
            .iter()
            .enumerate()
            .filter_map(|(i, v)| Some((i.to_string(), v.as_str()?.to_owned())))
            .collect(),
        _ => vec![],
    };
    out.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    out
}
