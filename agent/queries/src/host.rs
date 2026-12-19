//! The host reader's reads: Pi-hole's FTL API on the host's loopback and the
//! LAN router's onboarding page (`app/src/modules/network/data/`:
//! `dns-resolver.ts`, `general.ts`'s `loadAsked` and `loadRouter`,
//! `dhcp.ts`). A fixed frame per read, a fixed path, and a closed
//! projection: each answer cut to the fields the app's loaders read, with
//! the type they read them as. An answer that is missing, not JSON or of
//! another shape is `null`, as `getJson` gives.
use serde_json::{Map, Value};

/// FTL's webserver on the host (`nix/modules/pihole`, `webserver.port`).
pub const FTL: &str = "127.0.0.1:8080";
/// The reply crossing the reader's socket, at most.
pub const REPLY: usize = 256 * 1024;
/// Both General inputs were selected for one socket. A single session,
/// two fixed GETs. This frame cannot identify any other pair or path.
pub const LOOKUPS: [u8; 16] = *b"HOST\nlookups\0\0\0\0";
/// FTL's answer to one read, at most (the device table is the largest).
pub const BODY: usize = 2 * 1024 * 1024;
/// The router's page, at most.
pub const PAGE: usize = 512 * 1024;
/// A kept string longer than this is cut out (`null`).
pub(crate) const TEXT: usize = 256;
/// A kept prose string (a rule's summary) longer than this is cut out.
const PROSE: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    Upstreams,
    Summary,
    Ftl,
    Cache,
    Metrics,
    QueryTypes,
    History,
    Database,
    Blocking,
    TopDomains,
    TopClients,
    Devices,
    /// The router's `/webpages/onboarding.html`, reduced to its version stamp.
    Router,
}

pub const ALL: [Read; 13] = [
    Read::Upstreams,
    Read::Summary,
    Read::Ftl,
    Read::Cache,
    Read::Metrics,
    Read::QueryTypes,
    Read::History,
    Read::Database,
    Read::Blocking,
    Read::TopDomains,
    Read::TopClients,
    Read::Devices,
    Read::Router,
];

/// What a projection keeps of an answer.
pub(crate) enum Shape {
    Num,
    Str,
    Bool,
    /// A JSON object with these keys, each kept when present and of its shape.
    Obj(&'static [(&'static str, Shape)]),
    /// An array of one shape; elements of another shape are dropped.
    List(&'static Shape),
    /// A longer string (prose the page shows whole).
    Prose,
    /// An array cut to its first element of this shape (`alerts?.[0]`).
    First(&'static Shape),
    /// An array, kept as its length alone (`contacts?.length`).
    Len,
    /// `null` kept as `null`, or the shape (a field the app passes through
    /// whole, where an explicit `null` and an absent key differ).
    Opt(&'static Shape),
    /// An object of this shape under any key (a record by name).
    Map(&'static Shape),
}
use Shape::*;

const UPSTREAM: Shape = Obj(&[
    ("ip", Str),
    ("name", Str),
    ("count", Num),
    ("statistics", Obj(&[("response", Num)])),
]);
const BUCKET: Shape = Obj(&[
    ("timestamp", Num),
    ("total", Num),
    ("cached", Num),
    ("blocked", Num),
    ("forwarded", Num),
]);
const DEVICE_IP: Shape = Obj(&[("ip", Str), ("name", Str), ("lastSeen", Num)]);
const DEVICE: Shape = Obj(&[
    ("hwaddr", Str),
    ("interface", Str),
    ("firstSeen", Num),
    ("lastQuery", Num),
    ("numQueries", Num),
    ("ips", List(&DEVICE_IP)),
]);
const TOTAL: Shape = Obj(&[("total", Num)]);

impl Read {
    pub const fn frame(self) -> [u8; 16] {
        match self {
            Self::Upstreams => *b"HOST\nupstreams\0\0",
            Self::Summary => *b"HOST\nsummary\0\0\0\0",
            Self::Ftl => *b"HOST\nftl\0\0\0\0\0\0\0\0",
            Self::Cache => *b"HOST\ncache\0\0\0\0\0\0",
            Self::Metrics => *b"HOST\nmetrics\0\0\0\0",
            Self::QueryTypes => *b"HOST\nquerytypes\0",
            Self::History => *b"HOST\nhistory\0\0\0\0",
            Self::Database => *b"HOST\ndatabase\0\0\0",
            Self::Blocking => *b"HOST\nblocking\0\0\0",
            Self::TopDomains => *b"HOST\ntopdomains\0",
            Self::TopClients => *b"HOST\ntopclients\0",
            Self::Devices => *b"HOST\ndevices\0\0\0\0",
            Self::Router => *b"HOST\nrouter\0\0\0\0\0",
        }
    }
    pub fn decode(frame: [u8; 16]) -> Option<Self> {
        ALL.into_iter().find(|r| r.frame() == frame)
    }
    /// The fixed path, on FTL or (for `Router`) on the gateway.
    pub const fn path(self) -> &'static str {
        match self {
            Self::Upstreams => "/api/stats/upstreams",
            Self::Summary => "/api/stats/summary",
            Self::Ftl => "/api/info/ftl",
            Self::Cache | Self::Metrics => "/api/info/metrics",
            Self::QueryTypes => "/api/stats/query_types",
            Self::History => "/api/history",
            Self::Database => "/api/info/database",
            Self::Blocking => "/api/dns/blocking",
            Self::TopDomains => "/api/stats/top_domains?count=12",
            Self::TopClients => "/api/stats/top_clients?count=20",
            Self::Devices => "/api/network/devices?max_devices=200&max_addresses=4",
            Self::Router => "/webpages/onboarding.html",
        }
    }
    /// Whether the app sends FTL's session id with this read (`piholeSid`:
    /// the reads that carry identities, and DHCP's metrics).
    pub const fn session(self) -> bool {
        matches!(
            self,
            Self::TopDomains | Self::TopClients | Self::Devices | Self::Metrics
        )
    }
    pub const fn limit(self) -> usize {
        match self {
            Self::Router => PAGE,
            _ => BODY,
        }
    }
    const fn shape(self) -> Shape {
        match self {
            Self::Upstreams => Obj(&[
                ("upstreams", List(&UPSTREAM)),
                ("total_queries", Num),
                ("forwarded_queries", Num),
            ]),
            Self::Summary => Obj(&[
                (
                    "queries",
                    Obj(&[("total", Num), ("blocked", Num), ("percent_blocked", Num)]),
                ),
                ("gravity", Obj(&[("domains_being_blocked", Num)])),
            ]),
            Self::Ftl => Obj(&[(
                "ftl",
                Obj(&[
                    ("clients", Obj(&[("total", Num), ("active", Num)])),
                    ("query_frequency", Num),
                    (
                        "database",
                        Obj(&[("domains", Obj(&[("allowed", TOTAL), ("denied", TOTAL)]))]),
                    ),
                ]),
            )]),
            Self::Cache => Obj(&[(
                "metrics",
                Obj(&[(
                    "dns",
                    Obj(&[(
                        "cache",
                        Obj(&[
                            ("size", Num),
                            ("inserted", Num),
                            ("evicted", Num),
                            ("expired", Num),
                        ]),
                    )]),
                )]),
            )]),
            Self::Metrics => Obj(&[(
                "metrics",
                Obj(&[(
                    "dhcp",
                    Obj(&[("offer", Num), ("ack", Num), ("decline", Num), ("nak", Num)]),
                )]),
            )]),
            Self::QueryTypes => Num, // ordered counts; see `project`
            Self::History => Obj(&[("history", List(&BUCKET))]),
            Self::Database => Obj(&[
                ("size", Num),
                ("queries_disk", Num),
                ("earliest_timestamp_disk", Num),
            ]),
            Self::Blocking => Obj(&[("blocking", Str), ("timer", Num)]),
            Self::TopDomains => Obj(&[
                ("domains", List(&Obj(&[("domain", Str), ("count", Num)]))),
                ("total_queries", Num),
            ]),
            Self::TopClients => Obj(&[("clients", List(&Obj(&[("ip", Str), ("count", Num)])))]),
            Self::Devices => Obj(&[("devices", List(&DEVICE))]),
            Self::Router => Num, // not JSON; see `project`
        }
    }
    /// The reply for this read's answer (`None`: no answer).
    pub fn project(self, body: Option<&[u8]>) -> Vec<u8> {
        let reply = match (self, body) {
            (Self::QueryTypes, Some(body)) => project_types(body),
            (Self::Router, Some(html)) => stamp(&String::from_utf8_lossy(html)),
            (_, Some(body)) => match serde_json::from_slice::<Value>(body) {
                Ok(v @ Value::Object(_)) => keep(&v, &self.shape()).unwrap_or(Value::Null),
                _ => Value::Null,
            },
            (_, None) => Value::Null,
        };
        serde_json::to_vec(&reply).unwrap_or_else(|_| b"null".to_vec())
    }
}

/// Read only the numeric counts, retaining the order used by Object.entries.
/// A normal serde_json map would sort labels before the controller can break
/// ties. Keep the object for older readers, and send order only when needed.
fn project_types(body: &[u8]) -> Value {
    if body.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Value::Null;
    }
    #[derive(serde::Deserialize)]
    struct Reply {
        #[serde(default, deserialize_with = "ordered_counts")]
        types: Value,
    }
    match serde_json::from_slice::<Reply>(body) {
        Ok(Reply { types: Value::Null }) => Value::Object(Map::new()),
        Ok(reply) => reply.types,
        Err(_) => Value::Null,
    }
}

fn ordered_counts<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Value, D::Error> {
    struct Counts;
    impl<'de> serde::de::Visitor<'de> for Counts {
        type Value = Value;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object of DNS query counts")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
            let mut entries = std::collections::BTreeMap::new();
            while let Some((key, value)) = input.next_entry::<String, Value>()? {
                if key.len() <= TEXT {
                    let pos = entries.len();
                    entries.entry(key).or_insert((pos, Value::Null)).1 = value;
                }
            }
            let mut counts = Map::new();
            let mut labels = Vec::new();
            for (key, (pos, value)) in entries {
                if value.is_number() {
                    // Canonical array indices enumerate first in JavaScript.
                    let index = key
                        .parse::<u32>()
                        .ok()
                        .filter(|n| n.to_string() == key)
                        .unwrap_or(u32::MAX);
                    labels.push((index, pos, key.clone()));
                    counts.insert(key, value);
                }
            }
            labels.sort_unstable();
            let mut out = Map::new();
            if counts.keys().ne(labels.iter().map(|(_, _, key)| key)) {
                out.insert(
                    "order".into(),
                    Value::Array(
                        labels
                            .into_iter()
                            .map(|(_, _, key)| Value::String(key))
                            .collect(),
                    ),
                );
            }
            out.insert("types".into(), Value::Object(counts));
            Ok(Value::Object(out))
        }
    }
    input.deserialize_map(Counts)
}

/// `value` cut to `shape`, or `None` where it is of another type.
pub(crate) fn keep(value: &Value, shape: &Shape) -> Option<Value> {
    match (shape, value) {
        (Num, Value::Number(_)) => Some(value.clone()),
        (Str, Value::String(s)) if s.len() <= TEXT => Some(value.clone()),
        (Obj(fields), Value::Object(o)) => {
            let mut kept = Map::new();
            for (key, shape) in *fields {
                if let Some(v) = o.get(*key).and_then(|v| keep(v, shape)) {
                    kept.insert((*key).into(), v);
                }
            }
            Some(Value::Object(kept))
        }
        (List(shape), Value::Array(items)) => Some(Value::Array(
            items.iter().filter_map(|i| keep(i, shape)).collect(),
        )),
        (Bool, Value::Bool(_)) => Some(value.clone()),
        (Prose, Value::String(s)) if s.len() <= PROSE => Some(value.clone()),
        (First(shape), Value::Array(items)) => Some(Value::Array(
            items
                .iter()
                .find_map(|i| keep(i, shape))
                .into_iter()
                .collect(),
        )),
        (Len, Value::Array(items)) => Some(items.len().into()),
        (Opt(_), Value::Null) => Some(Value::Null),
        (Opt(shape), _) => keep(value, shape),
        (Map(shape), Value::Object(o)) => Some(Value::Object(
            o.iter()
                .filter(|(k, _)| k.len() <= TEXT)
                .filter_map(|(k, v)| Some((k.clone(), keep(v, shape)?)))
                .collect(),
        )),
        _ => None,
    }
}

/// `ROUTER_STAMP` (`/name="version"\s+content="([^"_]+?)_([^"_]+)_([^"]+)"/`)
/// on the page: its three captures, or `null`.
fn stamp(html: &str) -> Value {
    let mut at = 0;
    while let Some(found) = html[at..].find("name=\"version\"") {
        let start = at + found + "name=\"version\"".len();
        at = start;
        let rest = &html[start..];
        let spaced = rest.len() - rest.trim_start().len();
        if spaced == 0 {
            continue;
        }
        let Some(content) = rest[spaced..].strip_prefix("content=\"") else {
            continue;
        };
        let Some(end) = content.find('"') else {
            continue;
        };
        let value = &content[..end];
        // The first capture is lazy and the second excludes `_`: the first
        // two `_`-separated pieces, then everything after.
        let mut parts = value.splitn(3, '_');
        let (Some(a), Some(b), Some(c)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if a.is_empty() || b.is_empty() || c.is_empty() || a.len() + b.len() + c.len() > TEXT {
            continue;
        }
        return serde_json::json!([a, b, c]);
    }
    Value::Null
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn frames_are_distinct_and_decode() {
        assert_eq!(Read::decode(LOOKUPS), None);
        for r in ALL {
            assert_eq!(Read::decode(r.frame()), Some(r));
            assert!(r.path().starts_with('/'));
        }
        let mut frames: Vec<_> = ALL.iter().map(|r| r.frame()).collect();
        frames.sort();
        frames.dedup();
        assert_eq!(frames.len(), ALL.len());
    }

    #[test]
    fn cache_and_dhcp_read_only_their_own_fields() {
        let body = br#"{"metrics":{"dns":{"cache":{"size":11}},"dhcp":{"ack":6}}}"#;
        assert!(!Read::Cache.session());
        assert!(Read::Metrics.session());
        assert_eq!(Read::Metrics.path(), Read::Cache.path());
        assert_eq!(
            Read::Cache.project(Some(body)),
            br#"{"metrics":{"dns":{"cache":{"size":11}}}}"#
        );
        assert_eq!(
            Read::Metrics.project(Some(body)),
            br#"{"metrics":{"dhcp":{"ack":6}}}"#
        );
    }

    #[test]
    fn ties_have_wire_order_and_only_kept_labels() {
        let raw=br#"{"types":{"TXT":3,"AAAA":4,"discard":false,"A":4,"TXT":4,"12":4,"2":4},"order":["discard"]}"#;
        assert_eq!(
            serde_json::from_slice::<Value>(&Read::QueryTypes.project(Some(raw))).unwrap(),
            json!({"types":{"TXT":4,"AAAA":4,"A":4,"12":4,"2":4},"order":["2","12","TXT","AAAA","A"]})
        );
        assert_eq!(Read::QueryTypes.project(None), b"null");
        assert_eq!(Read::QueryTypes.project(Some(b"[]")), b"null");
        assert_eq!(Read::QueryTypes.project(Some(b"{}")), b"{}");
    }

    #[test]
    fn answers_are_cut_to_what_the_app_reads() {
        let body = json!({
            "upstreams": [
                {"ip": "8.8.8.8", "name": "dns.google", "port": 53, "count": 10,
                 "statistics": {"response": 0.012, "variance": 1}},
                "junk",
                {"ip": "cache", "count": "x"}
            ],
            "total_queries": 30, "forwarded_queries": 10, "took": 0.1
        });
        let reply: Value =
            serde_json::from_slice(&Read::Upstreams.project(Some(body.to_string().as_bytes())))
                .unwrap();
        assert_eq!(
            reply,
            json!({"upstreams": [
                {"ip": "8.8.8.8", "name": "dns.google", "count": 10, "statistics": {"response": 0.012}},
                {"ip": "cache"}
            ], "total_queries": 30, "forwarded_queries": 10})
        );
        let types = json!({"types": {"A": 5, "AAAA": 0, "x": "no"}});
        assert_eq!(
            Read::QueryTypes.project(Some(types.to_string().as_bytes())),
            br#"{"types":{"A":5,"AAAA":0}}"#
        );
        assert_eq!(Read::Summary.project(None), b"null");
        assert_eq!(Read::Summary.project(Some(b"[1]")), b"null");
        assert_eq!(Read::Summary.project(Some(b"<html>")), b"null");
    }

    #[test]
    fn the_router_page_gives_its_stamp_alone() {
        let page = br#"<html><meta name="version" content="AXE75v1_1.2.0 Build 20240101_2024-01-02 10:11:12"><p>secret</p>"#;
        assert_eq!(
            Read::Router.project(Some(page)),
            br#"["AXE75v1","1.2.0 Build 20240101","2024-01-02 10:11:12"]"#
        );
        assert_eq!(Read::Router.project(Some(b"<html></html>")), b"null");
        assert_eq!(
            Read::Router.project(Some(br#"name="version"content="a_b_c""#)),
            b"null"
        );
        assert_eq!(Read::Router.project(None), b"null");
    }
}
