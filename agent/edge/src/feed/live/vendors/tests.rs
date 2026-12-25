//! The vendor feeds against Node, on the same recorded upstream replies.
//!
//! `fixtures/vendors.json` was recorded from Node: for each
//! case, the replies every upstream gave (recorded from the real hosts on
//! 2026-12-17, some trimmed), the facts the tab reads locally, the URLs
//! Node asked and Node's value. The reader must answer the same value, but
//! for its own `partial` key and the differences each divergent case names.
use super::super::{Failure, Fetched, Live, Method, Net, Raw};
use crate::feed::classify;
use daedalus_queries::release::wire::{Request, VendorQuery};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
    time::Duration,
};

const FIXTURE: &str = include_str!("../../fixtures/vendors.json");
const FILES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/feed/fixtures/vendors/");
/// The fixture's fixed clock, `2026-12-17T15:00:00.000Z`.
const NOW: u64 = 1_797_519_600;

#[derive(Deserialize)]
struct Recording {
    status: u16,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    feed: String,
    args: Value,
    upstream: BTreeMap<String, Recording>,
    divergence: Option<String>,
    asked: Vec<String>,
    value: Value,
}

/// A recorded reply: status, body, headers.
type Reply = (u16, Vec<u8>, BTreeMap<String, String>);
struct Recorded {
    replies: BTreeMap<String, Reply>,
    asked: Mutex<Vec<String>>,
}
impl Net for Recorded {
    fn raw(&self, method: Method, url: &str, _timeout: Duration) -> Result<Raw, Failure> {
        let (verb, limit) = match method {
            Method::Head => ("HEAD", 0),
            Method::Prefix(n) | Method::Get(n) => ("GET", n),
        };
        self.asked.lock().unwrap().push(if verb == "HEAD" {
            format!("HEAD {url}")
        } else {
            url.to_owned()
        });
        let (status, body, headers) = self
            .replies
            .get(&format!("{verb} {url}"))
            .or_else(|| self.replies.get(url))
            .ok_or(Failure::Unavailable)?;
        Ok(Raw {
            status: *status,
            headers: headers.clone(),
            body: body.iter().copied().take(limit).collect(),
        })
    }
    fn pinned(&self, url: &str, timeout: Duration) -> Result<Vec<u8>, Failure> {
        self.fetch(url, timeout).map(|f| f.body)
    }
    fn fetch(&self, url: &str, _timeout: Duration) -> Result<Fetched, Failure> {
        // Node asks GitHub for one page of sixty, the installer reader for
        // pages of thirty: the same rows, cut where the reader cuts them.
        // The notes reader asks Node's page of sixty as page 1.
        let url = url
            .strip_suffix("/releases?per_page=60&page=1")
            .map_or_else(
                || url.to_owned(),
                |base| format!("{base}/releases?per_page=60"),
            );
        let (key, window) = match url.split_once("/releases?per_page=30&page=") {
            Some((base, page)) => {
                let page: usize = page.parse().unwrap();
                (
                    format!("{base}/releases?per_page=60"),
                    Some(30 * (page - 1)),
                )
            }
            None => (url, None),
        };
        self.asked.lock().unwrap().push(key.clone());
        let (status, body, _) = self.replies.get(&key).ok_or(Failure::Unavailable)?;
        // The real client follows no redirect: a 302 is a failure.
        classify(*status, None, None, None, NOW)?;
        let mut body = body.clone();
        if let (Some(from), Ok(Value::Array(rows))) = (window, serde_json::from_slice(&body)) {
            let rows: Vec<Value> = rows.into_iter().skip(from).take(30).collect();
            body = serde_json::to_vec(&rows).unwrap();
        }
        Ok(Fetched {
            body,
            more: false,
            backoff: None,
            moved: false,
        })
    }
}
struct Shared(Arc<Recorded>);
impl Net for Shared {
    fn fetch(&self, url: &str, timeout: Duration) -> Result<Fetched, Failure> {
        self.0.fetch(url, timeout)
    }
    fn raw(&self, method: Method, url: &str, timeout: Duration) -> Result<Raw, Failure> {
        self.0.raw(method, url, timeout)
    }
    fn pinned(&self, url: &str, timeout: Duration) -> Result<Vec<u8>, Failure> {
        self.0.pinned(url, timeout)
    }
}

fn reader(upstream: BTreeMap<String, Recording>) -> (Live, Arc<Recorded>) {
    let replies = upstream
        .into_iter()
        .map(|(url, r)| {
            let body = match (r.file, r.body) {
                (Some(file), _) => std::fs::read(format!("{FILES}{file}")).unwrap(),
                (None, body) => body.unwrap_or_default().into_bytes(),
            };
            (url, (r.status, body, r.headers))
        })
        .collect();
    let net = Arc::new(Recorded {
        replies,
        asked: Mutex::new(vec![]),
    });
    let live = Live::new(
        Box::new(Shared(net.clone())),
        Box::new(|| NOW),
        Box::new(|| chrono::DateTime::from_timestamp(NOW as i64, 0).unwrap()),
    )
    .unwrap();
    (live, net)
}

fn request(case: &Case) -> Request {
    if case.feed == "installer" {
        return Request::Installer(serde_json::from_value(case.args.clone()).unwrap());
    }
    let mut q = case.args.clone();
    q["feed"] = json!(case.feed);
    if case.feed == "registration" {
        // Node was recorded with TZ=UTC.
        q["offset_minutes"] = json!(0);
    }
    Request::Vendor(serde_json::from_value::<VendorQuery>(q).unwrap())
}

/// The JSON pointers where two values differ.
fn diff(a: &Value, b: &Value, at: String, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: BTreeSet<_> = x.keys().chain(y.keys()).collect();
            for k in keys {
                diff(
                    x.get(k).unwrap_or(&Value::Null),
                    y.get(k).unwrap_or(&Value::Null),
                    format!("{at}/{k}"),
                    out,
                );
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                diff(p, q, format!("{at}/{i}"), out);
            }
        }
        // Node's ages are float seconds; JSON keeps them to the millisecond.
        (Value::Number(x), Value::Number(y))
            if (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 1e-6 => {}
        _ if a == b => {}
        _ => out.push(at),
    }
}

/// What each divergent case may differ in, by JSON pointer.
fn allowed(name: &str) -> &'static [&'static str] {
    match name {
        // 18.6's notes say 18.5 was never released; Node lists it as pending.
        "postgres, three minors behind, one never released" => &["/behind"],
        // Node falls through to the Windows feeds for a Linux node.
        "browsers, linux" => &["/0/latest", "/0/source", "/1/latest", "/1/publishedAt"],
        // Node drops a release whose title is a paragraph beside a note.
        "apple, a Mac on the newest major" => &["/line"],
        // Node throws on a JSON null profile (the tab fails); the reader gives
        // the row with what crafthead gave.
        "profiles, the session server answers null" => &[""],
        // fetch follows crafthead's redirect; the reader follows none.
        "profiles, crafthead redirects" => &["/profiles/0/head"],
        _ => &[],
    }
}

#[test]
fn answers_what_node_answers() {
    let cases: Vec<Case> = serde_json::from_str(FIXTURE).unwrap();
    let mut tally: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    let mut failures = vec![];
    for mut case in cases {
        let request = request(&case);
        let (live, net) = reader(std::mem::take(&mut case.upstream));
        let mut reply = live
            .answer(&serde_json::to_vec(&request).unwrap())
            .map(|b| serde_json::from_slice::<Value>(&b).unwrap());
        if case.feed == "installer" {
            // Node's `{ok, value}` or `{ok: false, reason}`: the reader answers
            // the pin, or nothing where Node gives a reason.
            case.value = case.value["value"].clone();
            reply = Some(reply.unwrap_or(Value::Null));
        }
        let entry = tally.entry(case.feed.clone()).or_default();
        entry.0 += 1;
        // Node's collector threw: the reader answers nothing.
        if case.value.is_null() && reply.is_none() {
            entry.1 += 1;
            continue;
        }
        let Some(mut value) = reply else {
            failures.push(format!("{}: the reader answered nothing", case.name));
            continue;
        };
        if let Some(o) = value.as_object_mut() {
            o.remove("partial");
        }
        let mut differs = vec![];
        diff(&value, &case.value, String::new(), &mut differs);
        let allow = allowed(&case.name);
        differs.retain(|p| {
            !allow
                .iter()
                .any(|a| p == a || p.starts_with(&format!("{a}/")))
        });
        // The reader asks no URL Node did not; Node retries a failure up to
        // four times, the reader once per cache retry window.
        let node: BTreeSet<_> = case
            .asked
            .iter()
            .map(|a| a.strip_prefix("GET ").unwrap_or(a).to_owned())
            .collect();
        let extra: Vec<_> = net
            .asked
            .lock()
            .unwrap()
            .iter()
            .filter(|u| !node.contains(*u))
            .cloned()
            .collect();
        if case.divergence.is_some() == allow.is_empty() {
            failures.push(format!("{}: divergence not listed in allowed()", case.name));
        }
        if differs.is_empty() && (extra.is_empty() || case.divergence.is_some()) {
            entry.1 += 1;
        } else {
            failures.push(format!(
                "{}: differs at {differs:?}; asked beyond Node {extra:?}\nreader {value}\nnode   {}",
                case.name, case.value
            ));
        }
    }
    for (feed, (cases, passed)) in &tally {
        eprintln!("{feed}: {passed}/{cases}");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
