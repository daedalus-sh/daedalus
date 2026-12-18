//! Whole-tab composers: a tab's whole document built in the controller, for
//! a tool that answers with it (`dns.records` is `loadDns`). A composer is
//! three steps, the same for every tab:
//!
//! 1. the base: what the app's loader writes itself when the controller
//!    reads every input of the tab, read here from what the host publishes
//!    (the export, the env nix gives the controller, the feed reader);
//! 2. the tab's inputs, filled over it in their table's order
//!    (`daily::inputs::fill_tab`), the same fills the tab's own reads use;
//! 3. the keys put back in the app's order (`Order`): serde's maps sort
//!    them, and an answer compared with the app's is compared byte for byte.
use super::daily::inputs;
use super::feeds::{decode_site, snapshot};
use super::reports::J;
use serde_json::{json, Value};
use std::path::Path;

/// The keys of an object in the order the app's code writes them; a key the
/// shape does not name follows, in the order it came.
pub(super) enum Order {
    Leaf,
    Obj(&'static [(&'static str, Order)]),
    Arr(&'static Order),
}
use Order::{Arr, Leaf, Obj};

/// One tab a composer answers for: the inputs' `module` and `tab`, and its
/// document's order.
pub(super) struct Tab {
    pub(super) module: &'static str,
    pub(super) tab: &'static str,
    pub(super) order: &'static Order,
}

/// The tab's document over `base` (an object): filled, then in the app's
/// order.
pub(super) async fn compose(tab: &Tab, mut base: Value) -> J {
    if let Some(o) = base.as_object_mut() {
        o.insert("tab".into(), json!(tab.tab));
    }
    // An input that fails keeps the base's value and is logged by id.
    let _ = inputs::fill_tab(&mut base, tab.module, tab.tab).await;
    if let Some(o) = base.as_object_mut() {
        o.remove("tab");
    }
    order(&base, tab.order)
}

/// `v` as the app's value, its objects' keys in `shape`'s order.
pub(super) fn order(v: &Value, shape: &Order) -> J {
    let utf16 = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    match v {
        Value::Null => J::Null,
        Value::Bool(b) => J::Bool(*b),
        Value::Number(n) => n.as_f64().map_or(J::Null, J::Num),
        Value::String(s) => J::Str(utf16(s)),
        Value::Array(items) => {
            let item = match shape {
                Arr(item) => item,
                _ => &Leaf,
            };
            J::Arr(items.iter().map(|v| order(v, item)).collect())
        }
        Value::Object(map) => {
            let keys: &[(&str, Order)] = match shape {
                Obj(keys) => keys,
                _ => &[],
            };
            let named = keys
                .iter()
                .filter_map(|(k, sub)| Some((utf16(k), order(map.get(*k)?, sub))));
            let rest = map
                .iter()
                .filter(|(k, _)| !keys.iter().any(|(n, _)| n == k))
                .map(|(k, v)| (utf16(k), order(v, &Leaf)));
            J::Obj(named.chain(rest).collect())
        }
    }
}

// ── Network › DNS (`loadDns`, network/data/dns.ts) ──────────────────────────

const GAP: Order = Obj(&[
    ("installed", Leaf),
    ("latest", Leaf),
    ("behind", Leaf),
    (
        "releases",
        Arr(&Obj(&[
            ("version", Leaf),
            ("date", Leaf),
            ("url", Leaf),
            ("sections", Arr(&Obj(&[("name", Leaf), ("items", Leaf)]))),
            ("truncated", Leaf),
        ])),
    ),
    ("note", Leaf),
]);
/// `ZoneRecord` (`toRecord`, lib/dns-zone.ts).
const RECORD: Order = Obj(&[
    ("fqdn", Leaf),
    ("short", Leaf),
    ("type", Leaf),
    ("content", Leaf),
    ("proxied", Leaf),
    ("comment", Leaf),
    ("changedAgo", Leaf),
]);
const RESOLVER: Order = Obj(&[
    ("version", Leaf),
    ("gap", GAP),
    ("blocking", Obj(&[("on", Leaf), ("resumesIn", Leaf)])),
    (
        "answered",
        Obj(&[
            ("local", Leaf),
            ("cached", Leaf),
            ("forwarded", Leaf),
            ("blocked", Leaf),
        ]),
    ),
    (
        "queries",
        Obj(&[("total", Leaf), ("perSecond", Leaf), ("blockedPct", Leaf)]),
    ),
    ("clients", Obj(&[("total", Leaf), ("active", Leaf)])),
    (
        "lists",
        Obj(&[("gravity", Leaf), ("allowed", Leaf), ("denied", Leaf)]),
    ),
    (
        "cache",
        Obj(&[
            ("size", Leaf),
            ("inserted", Leaf),
            ("evicted", Leaf),
            ("expired", Leaf),
        ]),
    ),
    (
        "upstreams",
        Arr(&Obj(&[
            ("ip", Leaf),
            ("name", Leaf),
            ("count", Leaf),
            ("replyMs", Leaf),
            ("declared", Leaf),
        ])),
    ),
    ("types", Arr(&Obj(&[("label", Leaf), ("value", Leaf)]))),
    (
        "history",
        Arr(&Obj(&[
            ("label", Leaf),
            ("total", Leaf),
            ("blocked", Leaf),
            ("forwarded", Leaf),
        ])),
    ),
    (
        "store",
        Obj(&[("queries", Leaf), ("sinceSeconds", Leaf), ("bytes", Leaf)]),
    ),
]);
const ZONE: Order = Obj(&[
    ("domain", Leaf),
    (
        "registration",
        Obj(&[
            ("registrar", Leaf),
            ("registrarUrl", Leaf),
            ("expiresIn", Leaf),
            ("expiresOn", Leaf),
            ("registeredAgo", Leaf),
            ("changedAgo", Leaf),
            ("status", Leaf),
            ("signed", Leaf),
            ("nameservers", Leaf),
            ("note", Leaf),
        ]),
    ),
    (
        "cf",
        Obj(&[
            ("status", Leaf),
            ("plan", Leaf),
            ("dnssec", Leaf),
            ("createdAgo", Leaf),
            ("records", Leaf),
        ]),
    ),
    (
        "names",
        Arr(&Obj(&[
            ("short", Leaf),
            ("fqdn", Leaf),
            ("atHome", Leaf),
            ("away", Leaf),
            ("proxied", Leaf),
            ("managed", Leaf),
            ("changedAgo", Leaf),
        ])),
    ),
    ("elsewhere", Arr(&RECORD)),
    ("leftovers", Arr(&RECORD)),
    (
        "mail",
        Arr(&Obj(&[
            ("records", Arr(&RECORD)),
            ("domain", Leaf),
            ("mx", Leaf),
            ("spf", Obj(&[("include", Leaf), ("qualifier", Leaf)])),
            ("dkim", Leaf),
            ("dmarc", Obj(&[("policy", Leaf)])),
        ])),
    ),
    ("unclassified", Arr(&RECORD)),
    (
        "tally",
        Obj(&[
            ("total", Leaf),
            ("house", Leaf),
            ("mail", Leaf),
            ("elsewhere", Leaf),
            ("leftovers", Leaf),
            ("unclassified", Leaf),
        ]),
    ),
    ("changed", Arr(&RECORD)),
    ("lanOnly", Leaf),
    (
        "drift",
        Obj(&[
            ("publishedWithoutLan", Leaf),
            ("lanWithoutRoute", Leaf),
            ("tunnelWithoutApp", Leaf),
        ]),
    ),
    ("note", Leaf),
]);
/// `DnsData`.
const DNS: Order = Obj(&[
    ("resolver", RESOLVER),
    ("zone", ZONE),
    ("admin", Leaf),
    (
        "lan",
        Arr(&Obj(&[
            ("fqdn", Leaf),
            ("short", Leaf),
            ("ip", Leaf),
            ("elsewhere", Leaf),
            ("served", Leaf),
            ("public", Leaf),
        ])),
    ),
]);
pub(super) const DNS_TAB: Tab = Tab {
    module: "network",
    tab: "dns",
    order: &DNS,
};

/// What the export says the DNS tab's base is built from.
#[derive(Default)]
struct Facts {
    /// `ctx.site.baseDomain`.
    domain: String,
    /// `lanIp()`: this box, as the LAN addresses it.
    lan_ip: String,
    /// `networkFacts().lanHosts`: pi-hole's hosts entries, `(host, ip)`.
    lan_hosts: Vec<(String, String)>,
    /// `publishingFacts().webApps[*].hostname`, and pi-hole's.
    published: Vec<String>,
    pihole: Option<String>,
}

async fn facts(export: Option<&Path>) -> Facts {
    let Some(dir) = export else {
        return Facts::default();
    };
    let (site_path, network_path, publishing_path) = (
        dir.join("site.json"),
        dir.join("network.json"),
        dir.join("publishing.json"),
    );
    let site = snapshot(&site_path, Some(&[1.0]), |v| {
        decode_site(v)?;
        let o = v?;
        let text = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        Some((text("baseDomain"), text("lanIp")))
    });
    let network = snapshot(&network_path, Some(&[1.0]), |v| {
        let hosts = match v?.get("lanHosts") {
            None => return Some(vec![]),
            Some(h) => h.as_array()?,
        };
        hosts
            .iter()
            .map(|h| {
                let text = |k: &str| h.get(k)?.as_str().map(str::to_owned);
                Some((text("host")?, text("ip")?))
            })
            .collect()
    });
    let publishing = snapshot(&publishing_path, Some(&[1.0]), |v| {
        let apps = v?.get("webApps")?.as_object()?;
        let hostname = |w: &Value| w.get("hostname").and_then(Value::as_str).map(str::to_owned);
        Some((
            apps.values().filter_map(hostname).collect::<Vec<_>>(),
            apps.get("pihole").and_then(hostname),
        ))
    });
    let (site, network, publishing) = tokio::join!(site, network, publishing);
    let (domain, lan_ip) = site.unwrap_or_default();
    let (published, pihole) = publishing.unwrap_or_default();
    Facts {
        domain,
        lan_ip,
        lan_hosts: network.unwrap_or_default(),
        published,
        pihole,
    }
}

/// `dns.records`: the whole of `loadDns`.
pub(super) async fn dns(export: Option<&Path>) -> J {
    let version = std::env::var("DAEDALUS_PIHOLE_VERSION").ok();
    let (facts, gap) = tokio::join!(
        facts(export),
        inputs::release_gap("pihole-ftl", version.clone())
    );
    let gap = gap.unwrap_or_else(|_| {
        json!({"installed": version, "latest": null, "behind": [], "releases": [], "note": null})
    });
    compose(&DNS_TAB, dns_base(&facts, version, gap)).await
}

/// `loadDns` with every input the controller's: the resolver's reads all
/// null, the zone's records unread, the served names unknown.
fn dns_base(f: &Facts, version: Option<String>, gap: Value) -> Value {
    let short = |host: &str| {
        host.strip_suffix(&format!(".{}", f.domain))
            .unwrap_or(host)
            .to_owned()
    };
    let lan_set: std::collections::BTreeSet<&str> =
        f.lan_hosts.iter().map(|(h, _)| h.as_str()).collect();
    let utf16 = |s: &String| s.encode_utf16().collect::<Vec<u16>>();
    // `[...published].filter(…).sort()`: a set, in code-unit order.
    let mut without_lan: Vec<String> = f
        .published
        .iter()
        .filter(|h| !lan_set.contains(h.as_str()))
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    without_lan.sort_by_key(utf16);
    json!({
        "resolver": {
            "version": version,
            "gap": gap,
            "blocking": {"on": null, "resumesIn": null},
            "answered": {"local": 0, "cached": 0, "forwarded": 0, "blocked": 0},
            "queries": {"total": null, "perSecond": null, "blockedPct": null},
            "clients": {"total": null, "active": null},
            "lists": {"gravity": null, "allowed": null, "denied": null},
            "cache": {"size": null, "inserted": null, "evicted": null, "expired": null},
            "upstreams": [],
            "types": [],
            "history": [],
            "store": {"queries": null, "sinceSeconds": null, "bytes": null},
        },
        "zone": {
            "domain": f.domain,
            "registration": {
                "registrar": null, "registrarUrl": null, "expiresIn": null, "expiresOn": null,
                "registeredAgo": null, "changedAgo": null, "status": [], "signed": null,
                "nameservers": [], "note": "The registry\u{2019}s RDAP service did not answer.",
            },
            "cf": {"status": null, "plan": null, "dnssec": null, "createdAgo": null, "records": null},
            "names": [],
            "elsewhere": [],
            "leftovers": [],
            "mail": [],
            "unclassified": [],
            "tally": {"total": null, "house": 0, "mail": 0, "elsewhere": 0, "leftovers": 0, "unclassified": 0},
            "changed": [],
            "lanOnly": lan_set.len(),
            "drift": {"publishedWithoutLan": without_lan, "lanWithoutRoute": [], "tunnelWithoutApp": []},
            "note": "Cloudflare did not answer for this zone.",
        },
        "admin": f.pihole.as_ref().map(|h| format!("https://{h}")),
        "lan": f.lan_hosts.iter().map(|(host, ip)| json!({
            "fqdn": host,
            "short": short(host),
            "ip": ip,
            "elsewhere": *ip != f.lan_ip,
            "served": null,
            "public": false,
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::reports::stringify;
    use super::*;

    #[test]
    fn order_is_the_app_s_and_unnamed_keys_follow() {
        const SHAPE: Order = Obj(&[("b", Leaf), ("a", Arr(&Obj(&[("y", Leaf), ("x", Leaf)])))]);
        let v = json!({"a": [{"x": 1, "y": 2.5}], "b": null, "c": "z"});
        assert_eq!(
            stringify(Some(&order(&v, &SHAPE))),
            r#"{"b":null,"a":[{"y":2.5,"x":1}],"c":"z"}"#
        );
    }

    #[test]
    fn the_dns_base_is_load_dns_with_every_input_the_controller_s() {
        let facts = Facts {
            domain: "example.org".into(),
            lan_ip: "10.0.0.2".into(),
            lan_hosts: vec![
                ("films.example.org".into(), "10.0.0.2".into()),
                ("nas.example.org".into(), "10.0.0.9".into()),
                ("films.example.org".into(), "10.0.0.2".into()),
            ],
            published: vec![
                "zeta.example.org".into(),
                "films.example.org".into(),
                "Alpha.example.org".into(),
                "zeta.example.org".into(),
            ],
            pihole: Some("dns.example.org".into()),
        };
        let gap =
            json!({"installed": "6.9", "latest": null, "behind": [], "releases": [], "note": null});
        let out = order(&dns_base(&facts, Some("6.9".into()), gap), &DNS);
        let text = stringify(Some(&out));
        assert!(text.starts_with(r#"{"resolver":{"version":"6.9","gap":{"installed":"6.9""#));
        assert!(text.contains(r#""lanOnly":2,"drift":{"publishedWithoutLan":["Alpha.example.org","zeta.example.org"],"lanWithoutRoute":[],"tunnelWithoutApp":[]},"note":"Cloudflare did not answer for this zone."},"admin":"https://dns.example.org","lan":[{"fqdn":"films.example.org","short":"films","ip":"10.0.0.2","elsewhere":false,"served":null,"public":false},{"fqdn":"nas.example.org","short":"nas","ip":"10.0.0.9","elsewhere":true,"#));
        assert!(text.contains(
            r#""answered":{"local":0,"cached":0,"forwarded":0,"blocked":0},"queries":{"total":null"#
        ));
    }
}
