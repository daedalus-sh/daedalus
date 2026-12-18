//! AI › Gateway: LiteLLM's daily activity ledger, its live key list and the
//! version in its OpenAPI head. Key tokens and hashes stay at the boundary:
//! only aliases and the loader's own names for unaliased keys cross, and,
//! for the latency join the metrics reader answers, each caller's key hashes
//! hashed again (`callerLinks`), as Node's loader hands them over.
use super::clock::local_day;
use super::projection::Ordered;
use crate::actions::tabs::js;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

const DAYS: i64 = 14;
/// What the reader keeps of /openapi.json: the head, where `info` lives.
pub const OPENAPI_HEAD: usize = 16 * 1024;

#[derive(Deserialize, Default, Clone, Copy)]
struct Metrics {
    api_requests: Option<f64>,
    total_tokens: Option<f64>,
    failed_requests: Option<f64>,
    spend: Option<f64>,
}
#[derive(Deserialize, Default)]
struct Meta {
    key_alias: Option<Value>,
}
#[derive(Deserialize)]
struct Bucket {
    metrics: Option<Metrics>,
    metadata: Option<Meta>,
    api_key_breakdown: Option<Ordered<Bucket>>,
}
#[derive(Deserialize, Default)]
struct Breakdown {
    model_groups: Option<Ordered<Bucket>>,
    api_keys: Option<Ordered<Bucket>>,
    endpoints: Option<Ordered<Bucket>>,
    mcp_servers: Option<Ordered<Bucket>>,
}
#[derive(Deserialize)]
struct Day {
    date: Option<String>,
    metrics: Option<Metrics>,
    breakdown: Option<Breakdown>,
}
#[derive(Deserialize)]
struct Activity {
    results: Option<Vec<Day>>,
    metadata: Option<Value>,
}

#[derive(Clone, Copy, Default)]
struct Volume {
    requests: f64,
    failed: f64,
    tokens: f64,
}
fn volume(m: Option<Metrics>) -> Volume {
    let m = m.unwrap_or_default();
    Volume {
        requests: m.api_requests.unwrap_or(0.),
        failed: m.failed_requests.unwrap_or(0.),
        tokens: m.total_tokens.unwrap_or(0.),
    }
}

fn caller_name(hash: &str, b: &Bucket) -> String {
    let alias = b.metadata.as_ref().and_then(|m| m.key_alias.as_ref());
    if let Some(a) = alias.and_then(Value::as_str) {
        if !a.is_empty() && a != "None" {
            return daedalus_redact::redact(a);
        }
    }
    match hash {
        "litellm_proxy_master_key" => "master key".into(),
        "litellm-internal-health-check" => "health check".into(),
        "" | "None" => "unattributed".into(),
        h => format!("key {}", h.chars().take(8).collect::<String>()),
    }
}

const GONE: &str = "No key with this hash exists on the gateway any more. It was deleted or rotated, which is usually the whole explanation for a caller that succeeded and then failed forever.";
fn note(name: &str) -> Option<&'static str> {
    match name {
        "master key" => Some("The admin credential, so this row is every consumer configured with it at once: Open WebUI (chat, RAG embeddings, transcription, speech, images), the pgvector connector, and this dashboard. Giving each its own aliased key is what would split them apart."),
        "health check" => Some("LiteLLM testing its own deployments. Not a status ping: it sends a real minimal request to each one, which is why it has tokens against it. Triggered on demand, from the admin UI or /health, rather than on a schedule."),
        _ => None,
    }
}

fn rank<'a>(
    days: &'a [Day],
    pick: impl Fn(&'a Breakdown) -> Option<&'a Ordered<Bucket>>,
    label: impl Fn(&str) -> String,
    limit: usize,
) -> Vec<(String, f64)> {
    let mut totals: Vec<(String, f64)> = vec![];
    for d in days {
        let Some(map) = d.breakdown.as_ref().and_then(&pick) else {
            continue;
        };
        for (k, b) in &map.0 {
            let name = label(k);
            let add = b.metrics.and_then(|m| m.api_requests).unwrap_or(0.);
            match totals.iter_mut().find(|(n, _)| *n == name) {
                Some(t) => t.1 += add,
                None => totals.push((name, add)),
            }
        }
    }
    totals.retain(|(_, v)| *v > 0.);
    totals.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    totals.truncate(limit);
    totals
}

/// `"info": { … "version": "<v>"` in the first bytes of /openapi.json.
pub fn openapi_version(head: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(&head[..head.len().min(OPENAPI_HEAD)]);
    let ws = |t: &str| t.trim_start_matches(|c: char| c.is_whitespace()).to_owned();
    let mut from = 0;
    while let Some(i) = s[from..].find("\"info\"") {
        let at = from + i + 6;
        from = at;
        let rest = ws(&s[at..]);
        let Some(rest) = rest.strip_prefix(':') else {
            continue;
        };
        let Some(body) = ws(rest).strip_prefix('{').map(str::to_owned) else {
            continue;
        };
        let mut search = 0;
        while let Some(j) = body[search..].find("\"version\"") {
            let after = search + j + 9;
            search = after;
            let Some(v) = ws(&body[after..]).strip_prefix(':').map(ws) else {
                continue;
            };
            let Some(v) = v.strip_prefix('"') else {
                continue;
            };
            if let Some(end) = v.find('"').filter(|e| *e > 0) {
                return Some(daedalus_redact::redact(&v[..end]));
            }
        }
    }
    None
}

/// The activity ledger, the live key list (`size=100`) and the OpenAPI head.
pub fn litellm(
    now: i64,
    offset_seconds: i32,
    activity: Option<&[u8]>,
    keys: Option<&[u8]>,
    openapi: Option<&[u8]>,
) -> Option<Value> {
    let mut unavailable = vec![];
    let activity: Option<Activity> = activity
        .filter(|b| b.len() <= 4 * 1024 * 1024)
        .and_then(|b| serde_json::from_slice(b).ok());
    if activity.is_none() {
        unavailable.push("activity");
    }
    let keys: Option<Value> = keys
        .filter(|b| b.len() <= 1024 * 1024)
        .and_then(|b| serde_json::from_slice(b).ok());
    if keys.is_none() {
        unavailable.push("keys");
    }
    let version = openapi.and_then(openapi_version);
    let partial = activity
        .as_ref()
        .and_then(|a| a.metadata.as_ref())
        .is_some_and(|m| m["has_more"] == true);
    let days: Vec<Day> = activity.and_then(|a| a.results).unwrap_or_default();

    let dates: Vec<String> = (0..DAYS)
        .map(|i| local_day(now - (DAYS - 1 - i) * 86_400_000, offset_seconds))
        .collect();
    let mut by_date: HashMap<String, Volume> = HashMap::new();
    for d in &days {
        by_date.insert(d.date.clone().unwrap_or_default(), volume(d.metrics));
    }
    let daily: Vec<(String, Volume)> = dates
        .iter()
        .map(|d| (d.clone(), by_date.get(d).copied().unwrap_or_default()))
        .collect();
    let day_json = |(d, v): &(String, Volume)| json!({"date":d,"requests":js(v.requests),"failed":js(v.failed),"tokens":js(v.tokens)});
    let window = daily.iter().fold(Volume::default(), |a, (_, v)| Volume {
        requests: a.requests + v.requests,
        failed: a.failed + v.failed,
        tokens: a.tokens + v.tokens,
    });

    let live_keys: Option<HashSet<String>> = keys.as_ref().and_then(|k| {
        if k["total_pages"].as_f64().unwrap_or(1.) > 1. {
            return None;
        }
        Some(
            k["keys"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| r["token"].as_str().unwrap_or("").to_owned())
                .collect(),
        )
    });

    struct Acc {
        v: Volume,
        models: Vec<String>,
        last: String,
        spend: f64,
        live: bool,
        links: Vec<String>,
    }
    let mut by_name: Vec<(String, Acc)> = vec![];
    // A hash joins the first name it is seen under, once (Node's `seen`).
    let mut seen: HashSet<String> = HashSet::new();
    for d in &days {
        let date = d.date.clone().unwrap_or_default();
        let empty = Breakdown::default();
        let b = d.breakdown.as_ref().unwrap_or(&empty);
        for (hash, bucket) in b.api_keys.iter().flat_map(|o| o.0.iter()) {
            let v = volume(bucket.metrics);
            if v.requests == 0. {
                continue;
            }
            let name = caller_name(hash, bucket);
            let i = match by_name.iter().position(|(n, _)| *n == name) {
                Some(i) => i,
                None => {
                    by_name.push((
                        name,
                        Acc {
                            v: Volume::default(),
                            models: vec![],
                            last: date.clone(),
                            spend: 0.,
                            live: live_keys.is_none()
                                || hash == "litellm_proxy_master_key"
                                || hash == "litellm-internal-health-check",
                            links: vec![],
                        },
                    ));
                    by_name.len() - 1
                }
            };
            let at = &mut by_name[i].1;
            if live_keys.as_ref().is_some_and(|k| k.contains(hash)) {
                at.live = true;
            }
            if seen.insert(hash.to_owned()) {
                at.links
                    .push(format!("{:x}", Sha256::digest(hash.as_bytes())));
            }
            at.v.requests += v.requests;
            at.v.failed += v.failed;
            at.v.tokens += v.tokens;
            at.spend += bucket.metrics.and_then(|m| m.spend).unwrap_or(0.);
            if date > at.last {
                at.last = date.clone();
            }
        }
        for (group, gb) in b.model_groups.iter().flat_map(|o| o.0.iter()) {
            for (hash, kb) in gb.api_key_breakdown.iter().flat_map(|o| o.0.iter()) {
                let name = caller_name(hash, kb);
                if let Some((_, at)) = by_name.iter_mut().find(|(n, _)| *n == name) {
                    if !at.models.contains(group) {
                        at.models.push(group.clone());
                    }
                }
            }
        }
    }
    let links: HashMap<String, Vec<String>> = by_name
        .iter_mut()
        .map(|(name, a)| (name.clone(), std::mem::take(&mut a.links)))
        .collect();
    let all: Vec<Value> = by_name
        .into_iter()
        .map(|(name, mut a)| {
            a.models.sort();
            json!({
                "note": note(&name).or((!a.live).then_some(GONE)),
                "name": name, "requests": js(a.v.requests), "failed": js(a.v.failed), "tokens": js(a.v.tokens),
                "latencyMs": null, "models": a.models.iter().map(|m| daedalus_redact::redact(m)).collect::<Vec<_>>(),
                "last": a.last, "spend": js(a.spend), "live": a.live,
            })
        })
        .collect();
    let num = |v: &Value, k: &str| v[k].as_f64().unwrap_or(0.);
    let dead: Vec<&Value> = all
        .iter()
        .filter(|c| num(c, "requests") == num(c, "failed"))
        .collect();
    let mut callers: Vec<&Value> = all
        .iter()
        .filter(|c| num(c, "requests") > num(c, "failed"))
        .collect();
    callers.sort_by(|a, b| {
        num(b, "requests")
            .partial_cmp(&num(a, "requests"))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                super::ai::collate(
                    a["name"].as_str().unwrap_or(""),
                    b["name"].as_str().unwrap_or(""),
                )
            })
    });
    let rejected = json!({
        "keys": dead.len(),
        "requests": js(dead.iter().map(|c| num(c, "requests")).sum()),
        "last": dead.iter().filter_map(|c| c["last"].as_str()).max(),
        "live": dead.iter().filter(|c| c["live"] == true).count(),
    });

    let mcp: Vec<(String, String, f64)> =
        rank(&days, |b| b.mcp_servers.as_ref(), str::to_owned, 10)
            .into_iter()
            .map(|(label, calls)| {
                let (server, tool) = label.split_once('/').unwrap_or((&label, ""));
                (
                    daedalus_redact::redact(server),
                    daedalus_redact::redact(tool),
                    calls,
                )
            })
            .collect();
    let mut servers: Vec<(String, f64)> = vec![];
    for (s, _, c) in &mcp {
        match servers.iter_mut().find(|(n, _)| n == s) {
            Some(t) => t.1 += c,
            None => servers.push((s.clone(), *c)),
        }
    }
    servers.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let endpoints = rank(
        &days,
        |b| b.endpoints.as_ref(),
        |k| k.strip_prefix('/').unwrap_or(k).to_owned(),
        6,
    );
    let today = daily
        .iter()
        .find(|(d, _)| *d == dates[dates.len() - 1])
        .map(day_json);
    let result = json!({"data":{
        "version": version,
        "daily": daily.iter().map(day_json).collect::<Vec<_>>(),
        "today": today,
        "window": {"requests":js(window.requests),"failed":js(window.failed),"tokens":js(window.tokens),"days":daily.len()},
        "partial": partial,
        "endpoints": endpoints.into_iter().map(|(l,v)| json!({"label":daedalus_redact::redact(&l),"value":js(v)})).collect::<Vec<_>>(),
        "callers": callers,
        "rejected": rejected,
        "mcp": mcp.iter().map(|(s,t,c)| json!({"server":s,"tool":t,"calls":js(*c),"latencyMs":null})).collect::<Vec<_>>(),
        "mcpServers": servers.into_iter().map(|(name,calls)| json!({"name":name,"calls":js(calls)})).collect::<Vec<_>>(),
        // One list per shown caller, in its order: private, consumed by the
        // latency join before the tab is answered.
        "callerLinks": callers.iter().map(|c| links.get(c["name"].as_str().unwrap_or("")).cloned().unwrap_or_default()).collect::<Vec<_>>(),
    }, "unavailable": unavailable});
    (serde_json::to_vec(&result).ok()?.len() <= 256 * 1024).then_some(result)
}

/// The agent whose gateway key is the Hermes Agent tab's: its row of the
/// ledger (`callers`, by the alias `hermes-agent`), the window's days, that
/// row's latency join (`callerKeys`) and the key's policy
/// (`ai::hermes_key`). As `loadHermesAgent` reads them.
pub fn hermes(
    now: i64,
    offset_seconds: i32,
    activity: Option<&[u8]>,
    keys: Option<&[u8]>,
    key: Option<&[u8]>,
) -> Option<Value> {
    let ledger = litellm(now, offset_seconds, activity, keys, None)?;
    let policy = super::ai::hermes_key(now, offset_seconds, key)?;
    let d = &ledger["data"];
    let at = d["callers"]
        .as_array()?
        .iter()
        .position(|c| c["name"] == "hermes-agent");
    let mut unavailable: Vec<Value> = ledger["unavailable"].as_array()?.clone();
    if policy["unavailable"]
        .as_array()
        .is_some_and(|u| !u.is_empty())
    {
        unavailable.push(json!("key"));
    }
    Some(json!({"data": {
        "days": d["window"]["days"],
        "caller": at.map_or(Value::Null, |i| d["callers"][i].clone()),
        "callerKeys": at.map_or(json!([]), |i| d["callerLinks"][i].clone()),
        "policy": policy["data"]["policy"],
    }, "unavailable": unavailable}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hashes_and_tokens_stay_home() {
        assert_eq!(
            openapi_version(
                br#"{"openapi":"3.1.0","info":{"title":"LiteLLM","version":"1.80.0"},"paths":{"#
            )
            .as_deref(),
            Some("1.80.0")
        );
        assert_eq!(openapi_version(br#"{"version":"x","info":1}"#), None);
        let activity = br#"{"results":[{"date":"1970-01-01","metrics":{"api_requests":3},"breakdown":{"api_keys":{"0123456789abcdef":{"metrics":{"api_requests":3,"failed_requests":1}}}}}]}"#;
        let v = litellm(
            0,
            0,
            Some(activity),
            Some(br#"{"keys":[{"token":"0123456789abcdef"}]}"#),
            None,
        )
        .unwrap();
        assert!(!v.to_string().contains("0123456789abcdef"));
        assert_eq!(v["data"]["callers"][0]["name"], "key 01234567");
        assert_eq!(v["data"]["callers"][0]["live"], true);
        // The comparison distinguishes integer from floating JSON numbers.
        assert_eq!(v["data"]["daily"][13]["requests"].as_u64(), Some(3));
        assert_eq!(v["data"]["window"]["tokens"].as_u64(), Some(0));
        assert_eq!(v["data"]["callers"][0]["failed"].as_u64(), Some(1));
        // The join is the hash hashed, never the hash.
        assert_eq!(
            v["data"]["callerLinks"],
            json!([[format!("{:x}", Sha256::digest(b"0123456789abcdef"))]])
        );
    }

    /// A hash seen under two names joins the first; the agent's row and its
    /// keys are picked by alias, and a missing row has none.
    #[test]
    fn the_agent_is_its_alias_row() {
        let activity = br#"{"results":[
            {"date":"1970-01-01","breakdown":{"api_keys":{
                "aa":{"metrics":{"api_requests":2},"metadata":{"key_alias":"hermes-agent"}},
                "bb":{"metrics":{"api_requests":5},"metadata":{"key_alias":"other"}}}}},
            {"date":"1970-01-01","breakdown":{"api_keys":{
                "aa":{"metrics":{"api_requests":1},"metadata":{"key_alias":"None"}}}}}]}"#;
        let v = hermes(
            0,
            0,
            Some(activity),
            Some(br#"{"keys":[{"token":"aa"}]}"#),
            Some(br#"{"keys":[{"models":["smart"],"object_permission":{"mcp_servers":[]}}]}"#),
        )
        .unwrap();
        let d = &v["data"];
        assert_eq!(d["caller"]["name"], "hermes-agent");
        assert_eq!(d["caller"]["requests"], 2.0);
        assert_eq!(
            d["callerKeys"],
            json!([format!("{:x}", Sha256::digest(b"aa"))])
        );
        assert_eq!(d["days"], 14);
        assert_eq!(d["policy"]["models"], json!(["smart"]));
        assert_eq!(v["unavailable"], json!([]));
        let none = hermes(0, 0, None, None, None).unwrap();
        assert_eq!(none["data"]["caller"], Value::Null);
        assert_eq!(none["data"]["callerKeys"], json!([]));
        assert_eq!(none["unavailable"], json!(["activity", "keys", "key"]));
    }
}
