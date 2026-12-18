//! Declared calls (D19): the GETs a module declares for its own page, served
//! by the modules reader (`agent/edge/src/modules.rs`) with no code of the
//! service's own. Each module declares, in its own repo, the services it
//! reads (where, and how the key is sent) and its calls (a fixed GET path
//! with typed inputs, and the fields of the answer that may cross); nix
//! renders them into one table (`fleet.daedalus.calls`,
//! `nix/stacks/daedalus/modules-reader.nix`), which the reader and the
//! controller read at start.
//!
//! What crosses the reader's socket is the answer cut down to the declared
//! fields (`cut`), or a text answer's first bytes: never a header, a key or
//! a field nobody declared. A call that is not declared, or whose inputs are
//! not of their declared kind, is never made.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// A call request, at most.
pub const CALL_REQUEST: usize = 2048;
/// Fields one call may declare, at most.
const FIELDS: usize = 64;
/// A text call's answer, at most.
pub const TEXT: usize = 64 * 1024;

/// How a service takes its key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Auth {
    /// No key: the service answers unauthenticated.
    None,
    /// `authorization: Bearer <key>`.
    Bearer,
    /// `authorization: Basic <key>`, the key already encoded.
    Basic,
    /// The key as the value of this header.
    Header { name: String },
    /// The key put into a header's value: `{key}` marks it, once.
    Template { name: String, template: String },
    /// A login first: one form POST to `path` of the user and password the
    /// key encodes (`user:password`, base64), under the form's field names;
    /// the session cookie it answers (`cookie`) is the GET's credential.
    /// Nothing else is ever posted.
    FormLogin {
        path: String,
        user: String,
        password: String,
        cookie: String,
    },
}

/// A service a module's calls go to: where it is dialled, the name it is
/// asked under, how its key goes, and the fixed headers it wants beside.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    /// `name:port`: a container on the reader's bridge, a private address
    /// (a VPN exit's end of its link) or, for the host instance, 127.0.0.1.
    pub address: String,
    /// The published name it answers to, when not its address.
    #[serde(default)]
    pub host: Option<String>,
    /// Served by the host instance, on the loopback.
    #[serde(default)]
    pub on_host: bool,
    pub auth: Auth,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

/// One input's kind: what a value must be before it is put in a path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Kind {
    /// Decimal digits, at most 18.
    Int,
    /// `YYYY-MM-DD`.
    Date,
    /// Letters, digits and `+/=._~-`, at most 256: an opaque cursor or name.
    Token,
    /// One of these values.
    Enum { values: Vec<String> },
}

/// One call: a fixed GET to one service, its typed inputs, and what of the
/// answer crosses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    /// The service's id in the table.
    pub service: String,
    /// The path; `{name}` marks an input, each input once.
    pub path: String,
    #[serde(default)]
    pub inputs: BTreeMap<String, Kind>,
    /// JSON pointers into the answer; `*` is every element of an array or
    /// every member of an object. Only what they reach crosses.
    #[serde(default)]
    pub fields: Vec<String>,
    /// A text answer: its first this many bytes cross, as a string, and no
    /// field. Read until they are in, then the connection is closed.
    #[serde(default)]
    pub text: Option<usize>,
}

/// The table: every service by its id (`<module>.<name>`), and each
/// module's calls by name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    #[serde(default)]
    pub services: BTreeMap<String, Service>,
    #[serde(default)]
    pub calls: BTreeMap<String, BTreeMap<String, Call>>,
}

/// What a page asks: one module's call, with its inputs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallRequest {
    pub module: String,
    pub call: String,
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
}

/// The line on the reader's socket: `{"call": …}`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    call: CallRequest,
}

impl CallRequest {
    pub fn encode(&self) -> Vec<u8> {
        let mut line = serde_json::to_vec(&Line { call: self.clone() }).unwrap_or_default();
        line.push(b'\n');
        line
    }
    pub fn decode(line: &[u8]) -> Option<Self> {
        if line.len() > CALL_REQUEST {
            return None;
        }
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        serde_json::from_slice::<Line>(line).ok().map(|l| l.call)
    }
}

/// A name in the table: a lowercase label.
pub fn name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// A service's id: `<module>.<name>`.
pub fn service_id(s: &str) -> bool {
    s.split_once('.').is_some_and(|(m, n)| name(m) && name(n))
}

/// A header a module may name: a lowercase token, and never one a proxy or
/// a sign-in sets, which a header-trusting app would take as a signed-in
/// user, nor one the connection itself owns.
pub fn header_allowed(header: &str) -> bool {
    const OWNED: &[&str] = &[
        "host",
        "connection",
        "cookie",
        "content-length",
        "content-type",
        "transfer-encoding",
        "te",
        "upgrade",
        "forwarded",
        "x-real-ip",
        "referer",
        "origin",
    ];
    const PROXY: &[&str] = &[
        "remote-",
        "x-remote-",
        "x-forwarded-",
        "x-auth",
        "x-user",
        "x-email",
        "x-webauth",
        "x-authentik",
        "x-pomerium",
        "x-vouch",
        "x-tailscale",
        "proxy-",
        "cf-",
    ];
    !header.is_empty()
        && header.len() <= 64
        && header
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !OWNED.contains(&header)
        && !PROXY.iter().any(|p| header.starts_with(p))
}

fn value_allowed(v: &str) -> bool {
    !v.is_empty() && v.len() <= 256 && v.bytes().all(|b| (0x20..0x7f).contains(&b))
}

fn path_allowed(p: &str) -> bool {
    p.starts_with('/')
        && p.len() <= 512
        && p.bytes()
            .all(|b| b.is_ascii_graphic() && !b"\"<>\\^`|#".contains(&b))
}

/// The `{name}` markers of a path, in order; `None` when a brace is unpaired.
fn markers(path: &str) -> Option<Vec<&str>> {
    let mut out = vec![];
    let mut rest = path;
    while let Some(open) = rest.find('{') {
        let close = rest[open..].find('}')? + open;
        out.push(&rest[open + 1..close]);
        rest = &rest[close + 1..];
    }
    (!rest.contains('}')).then_some(out)
}

/// A field pointer's tokens, unescaped (RFC 6901), `*` kept as a wildcard.
fn tokens(pointer: &str) -> Option<Vec<String>> {
    let rest = pointer.strip_prefix('/')?;
    rest.split('/')
        .map(|t| (!t.is_empty() && t.len() <= 128).then(|| t.replace("~1", "/").replace("~0", "~")))
        .collect()
}

impl Table {
    /// The table as rendered by nix; `None` unless every part of it is
    /// well-formed.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let table: Self = serde_json::from_slice(bytes).ok()?;
        table.valid().then_some(table)
    }

    fn valid(&self) -> bool {
        self.services.iter().all(|(id, s)| {
            service_id(id)
                && s.headers.len() <= 8
                && s.headers
                    .iter()
                    .all(|(h, v)| header_allowed(h) && value_allowed(v))
                && match &s.auth {
                    Auth::None | Auth::Bearer | Auth::Basic => true,
                    Auth::Header { name } => header_allowed(name),
                    Auth::Template { name, template } => {
                        (name == "authorization" || header_allowed(name))
                            && template.matches("{key}").count() == 1
                            && value_allowed(template)
                    }
                    Auth::FormLogin {
                        path,
                        user,
                        password,
                        cookie,
                    } => {
                        path_allowed(path)
                            && !path.contains('{')
                            && name(user)
                            && name(password)
                            && !cookie.is_empty()
                            && cookie.len() <= 64
                            && cookie
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                    }
                }
        }) && self.calls.iter().all(|(module, calls)| {
            name(module)
                && calls.iter().all(|(call, c)| {
                    let Some(marks) = markers(&c.path) else {
                        return false;
                    };
                    let mut sorted = marks.clone();
                    sorted.sort_unstable();
                    sorted.dedup();
                    name(call)
                        && self.services.contains_key(&c.service)
                        && c.service.split_once('.').is_some_and(|(m, _)| m == module)
                        && path_allowed(&c.path)
                        && sorted.len() == marks.len()
                        && sorted.len() == c.inputs.len()
                        && sorted.iter().all(|m| c.inputs.contains_key(*m))
                        && c.inputs.iter().all(|(n, k)| {
                            name(n)
                                && match k {
                                    Kind::Enum { values } => {
                                        !values.is_empty()
                                            && values.iter().all(|v| token(v) && v.len() <= 64)
                                    }
                                    _ => true,
                                }
                        })
                        && match c.text {
                            Some(n) => c.fields.is_empty() && (1..=TEXT).contains(&n),
                            None => {
                                !c.fields.is_empty()
                                    && c.fields.len() <= FIELDS
                                    && c.fields.iter().all(|f| tokens(f).is_some())
                            }
                        }
                })
        })
    }

    /// The service a request goes to and the path it asks, every input put
    /// in after its kind is checked; `None` for anything not declared.
    pub fn resolve(&self, request: &CallRequest) -> Option<(&str, &Service, &Call, String)> {
        let call = self.calls.get(&request.module)?.get(&request.call)?;
        if request.inputs.len() != call.inputs.len() {
            return None;
        }
        let mut path = call.path.clone();
        for (n, kind) in &call.inputs {
            let v = request.inputs.get(n)?;
            if !admits(kind, v) {
                return None;
            }
            path = path.replace(&format!("{{{n}}}"), &encode(v));
        }
        let (id, service) = self.services.get_key_value(&call.service)?;
        Some((id, service, call, path))
    }
}

fn token(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 256
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=._~-".contains(&b))
}

fn admits(kind: &Kind, v: &str) -> bool {
    match kind {
        Kind::Int => !v.is_empty() && v.len() <= 18 && v.bytes().all(|b| b.is_ascii_digit()),
        Kind::Date => chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d").is_ok() && v.len() == 10,
        Kind::Token => token(v),
        Kind::Enum { values } => values.iter().any(|x| x == v),
    }
}

/// Percent-encoding of everything but the unreserved characters.
fn encode(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for b in v.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A trie of the declared pointers.
#[derive(Default)]
struct Trie {
    leaf: bool,
    children: BTreeMap<String, Trie>,
}

fn prune(value: &Value, trie: &Trie) -> Option<Value> {
    if trie.leaf {
        return Some(value.clone());
    }
    let any = trie.children.get("*");
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                let mut kept = trie.children.get(k).and_then(|t| prune(v, t));
                if let Some(t) = any {
                    kept = merge(kept, prune(v, t));
                }
                if let Some(kept) = kept {
                    out.insert(k.clone(), kept);
                }
            }
            Some(Value::Object(out))
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for (i, v) in items.iter().enumerate() {
                let mut kept = trie.children.get(&i.to_string()).and_then(|t| prune(v, t));
                if let Some(t) = any {
                    kept = merge(kept, prune(v, t));
                }
                // Positions are kept: an element nothing reaches is null.
                out.push(kept.unwrap_or(Value::Null));
            }
            Some(Value::Array(out))
        }
        // A null where an object was declared is the answer's own null: kept,
        // so a reader sees it as the service sent it.
        Value::Null => Some(Value::Null),
        _ => None,
    }
}

fn merge(a: Option<Value>, b: Option<Value>) -> Option<Value> {
    match (a, b) {
        (Some(Value::Object(mut x)), Some(Value::Object(y))) => {
            for (k, v) in y {
                let prior = x.remove(&k);
                if let Some(m) = merge(prior, Some(v)) {
                    x.insert(k, m);
                }
            }
            Some(Value::Object(x))
        }
        (Some(Value::Array(x)), Some(Value::Array(y))) if x.len() == y.len() => Some(Value::Array(
            x.into_iter()
                .zip(y)
                .map(|(a, b)| merge(Some(a), Some(b)).unwrap_or(Value::Null))
                .collect(),
        )),
        (Some(Value::Null), b) => b,
        (a, None | Some(Value::Null)) => a,
        (None, b) => b,
        // Two pointers reaching the same leaf: it is the same value.
        (a, Some(_)) => a,
    }
}

/// An answer cut down to the declared fields: what no pointer reaches is
/// dropped, and an element of an array that none reaches is null, so the
/// array keeps its length. `None` when the answer is not JSON.
pub fn cut(body: &[u8], fields: &[String]) -> Option<Value> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let mut trie = Trie::default();
    for f in fields {
        let mut at = &mut trie;
        for t in tokens(f)? {
            at = at.children.entry(t).or_default();
        }
        at.leaf = true;
    }
    prune(&value, &trie)
}

/// A text answer's first `n` bytes, as a string (cut at a character).
pub fn text(body: &[u8], n: usize) -> Value {
    let mut end = body.len().min(n);
    while end > 0 && std::str::from_utf8(&body[..end]).is_err() {
        end -= 1;
    }
    Value::String(String::from_utf8_lossy(&body[..end]).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn table() -> Table {
        Table::parse(
            br#"{"services":{"shelf.api":{"address":"shelf:8080","auth":{"kind":"header","name":"x-api-key"},
                "headers":{"ocs-apirequest":"true"}}},
              "calls":{"shelf":{"title":{"service":"shelf.api","path":"/api/{kind}/{id}?q={q}",
                "inputs":{"kind":{"kind":"enum","values":["movie","tv"]},"id":{"kind":"int"},"q":{"kind":"token"}},
                "fields":["/title","/seasons/*/n"]},
                "version":{"service":"shelf.api","path":"/version","text":32}}}}"#,
        )
        .unwrap()
    }

    #[test]
    fn a_declared_call_resolves_with_its_inputs_checked() {
        let t = table();
        let ask = |inputs: &[(&str, &str)]| CallRequest {
            module: "shelf".into(),
            call: "title".into(),
            inputs: inputs
                .iter()
                .map(|(a, b)| ((*a).into(), (*b).into()))
                .collect(),
        };
        assert!(t
            .resolve(&ask(&[("kind", "tv"), ("id", "42"), ("q", "a/b c")]))
            .is_none());
        let (id, _, _, path) = t
            .resolve(&ask(&[("kind", "tv"), ("id", "42"), ("q", "a/b=")]))
            .unwrap();
        assert_eq!(id, "shelf.api");
        assert_eq!(path, "/api/tv/42?q=a%2Fb%3D");
        for bad in [
            ask(&[("kind", "book"), ("id", "42"), ("q", "x")]),
            ask(&[("kind", "tv"), ("id", "4x"), ("q", "x")]),
            ask(&[("kind", "tv"), ("id", "42")]),
            ask(&[("kind", "tv"), ("id", "42"), ("q", "x"), ("more", "1")]),
            CallRequest {
                module: "other".into(),
                call: "title".into(),
                inputs: BTreeMap::new(),
            },
        ] {
            assert!(t.resolve(&bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn only_the_declared_fields_cross() {
        let body = br#"{"title":"A","secret":"k","seasons":[{"n":1,"x":2},{"x":3},{"n":4}]}"#;
        assert_eq!(
            cut(body, &["/title".into(), "/seasons/*/n".into()]).unwrap(),
            json!({"title":"A","seasons":[{"n":1},{},{"n":4}]})
        );
        let body = br#"{"keys":{"aa":{"m":{"r":1,"s":9}},"bb":{"m":{"r":2}}}}"#;
        assert_eq!(
            cut(body, &["/keys/*/m/r".into()]).unwrap(),
            json!({"keys":{"aa":{"m":{"r":1}},"bb":{"m":{"r":2}}}})
        );
        assert_eq!(
            cut(br#"[1,{"a":1}]"#, &["/*".into()]).unwrap(),
            json!([1, {"a":1}])
        );
        // A null on the way to a declared field is the service's own: kept.
        assert_eq!(
            cut(
                br#"{"s":[{"p":null,"q":1},{"p":{"n":"x","z":2}}]}"#,
                &["/s/*/p/n".into()]
            )
            .unwrap(),
            json!({"s":[{"p":null},{"p":{"n":"x"}}]})
        );
        assert!(cut(b"not json", &["/a".into()]).is_none());
        assert_eq!(text("héllo".as_bytes(), 2), json!("h"));
    }

    #[test]
    fn a_table_that_reaches_too_far_is_refused() {
        let base = |svc: &str, call: &str| {
            format!(r#"{{"services":{{"m.s":{svc}}},"calls":{{"m":{{"c":{call}}}}}}}"#)
        };
        let ok_svc = r#"{"address":"s:80","auth":{"kind":"none"}}"#;
        let ok_call = r#"{"service":"m.s","path":"/a","fields":["/a"]}"#;
        assert!(Table::parse(base(ok_svc, ok_call).as_bytes()).is_some());
        for (svc, call) in [
            (
                r#"{"address":"s:80","auth":{"kind":"header","name":"x-forwarded-user"}}"#,
                ok_call,
            ),
            (
                r#"{"address":"s:80","auth":{"kind":"header","name":"remote-user"}}"#,
                ok_call,
            ),
            (
                r#"{"address":"s:80","auth":{"kind":"none"},"headers":{"cookie":"a"}}"#,
                ok_call,
            ),
            (
                r#"{"address":"s:80","auth":{"kind":"template","name":"authorization","template":"x"}}"#,
                ok_call,
            ),
            (
                ok_svc,
                r#"{"service":"m.s","path":"/a/{x}","fields":["/a"]}"#,
            ),
            (
                ok_svc,
                r#"{"service":"m.s","path":"/a","inputs":{"x":{"kind":"int"}},"fields":["/a"]}"#,
            ),
            (ok_svc, r#"{"service":"m.s","path":"/a","fields":[]}"#),
            (ok_svc, r#"{"service":"m.s","path":"/a","fields":["a"]}"#),
            (ok_svc, r#"{"service":"m.s","path":"a","fields":["/a"]}"#),
            (
                ok_svc,
                r#"{"service":"m.s","path":"/a","fields":["/a"],"text":10}"#,
            ),
            (
                ok_svc,
                r#"{"service":"m.other","path":"/a","fields":["/a"]}"#,
            ),
            (
                ok_svc,
                r#"{"service":"m.s","path":"/a","fields":["/a"],"method":"POST"}"#,
            ),
        ] {
            assert!(
                Table::parse(base(svc, call).as_bytes()).is_none(),
                "{svc} {call}"
            );
        }
        // A call may only name a service of its own module.
        let other = r#"{"services":{"n.s":{"address":"s:80","auth":{"kind":"none"}}},
            "calls":{"m":{"c":{"service":"n.s","path":"/a","fields":["/a"]}}}}"#;
        assert!(Table::parse(other.as_bytes()).is_none());
    }

    #[test]
    fn requests_round_trip_and_stay_small() {
        let r = CallRequest {
            module: "shelf".into(),
            call: "title".into(),
            inputs: [("id".to_owned(), "1".to_owned())].into(),
        };
        assert_eq!(CallRequest::decode(&r.encode()), Some(r));
        assert!(CallRequest::decode(&vec![b' '; CALL_REQUEST + 1]).is_none());
        assert!(CallRequest::decode(br#"{"read":"pantry","now":1,"offset":0}"#).is_none());
    }
}
