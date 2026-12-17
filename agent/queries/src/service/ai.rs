//! AI tabs: the Hermes agent's key policy as the gateway holds it, and n8n's
//! executions and workflows. No key token, spend ledger, execution payload,
//! node parameter or credential crosses.
use super::clock::{local_day, parse_ms, since};
use super::projection::{text, Projection};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// The gateway's /key/list filtered to the agent's alias, `size=1`.
pub fn hermes_key(now: i64, offset_seconds: i32, list: Option<&[u8]>) -> Option<Value> {
    let mut p = Projection::default();
    let policy = p
        .read("keys", list, |v| {
            let Some(k) = v["keys"].get(0) else {
                return Some(Value::Null);
            };
            let names = |v: &Value| match v {
                Value::Null => Some(vec![]),
                Value::Array(a) => a.iter().map(text).collect::<Option<Vec<_>>>(),
                _ => None,
            };
            let num = |v: &Value| {
                if v.is_number() {
                    v.clone()
                } else {
                    Value::Null
                }
            };
            let ago = k["last_active"]
                .as_str()
                .and_then(|s| parse_ms(s, offset_seconds))
                .map(|t| (now - t) as f64 / 1000.);
            Some(json!({
                "models": names(&k["models"])?,
                "mcpServers": names(&k["object_permission"]["mcp_servers"])?,
                "rpmLimit": num(&k["rpm_limit"]), "tpmLimit": num(&k["tpm_limit"]),
                "maxBudget": num(&k["max_budget"]), "lastActiveAgo": ago,
            }))
        })
        .unwrap_or(Value::Null);
    p.finish(json!({ "policy": policy }))
}

/// n8n's page cap, and how many pages the loader reads.
pub const N8N_PAGES: usize = 4;
const DAYS: i64 = 14;
const FAILED: [&str; 2] = ["error", "crashed"];
const RUNNING: [&str; 3] = ["running", "new", "waiting"];

/// The cursor for the next executions page: the reader's only typed argument.
pub fn n8n_cursor(page: &[u8]) -> Option<String> {
    serde_json::from_slice::<Value>(page).ok()?["nextCursor"]
        .as_str()
        .map(str::to_owned)
}

fn median(mut xs: Vec<f64>) -> Option<f64> {
    if xs.is_empty() {
        return None;
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    xs.get(xs.len() / 2).copied()
}

/// A collation close to a browser's `localeCompare`: letters before case.
pub(super) fn collate(a: &str, b: &str) -> std::cmp::Ordering {
    let case = |s: &str| s.chars().map(char::is_uppercase).collect::<Vec<_>>();
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| case(a).cmp(&case(b)))
}

struct Run {
    flow: String,
    status: String,
    at: i64,
    stopped: Option<i64>,
}

/// Up to `N8N_PAGES` executions pages in the order fetched (a page is fetched
/// only when the one before gave a cursor), then the workflow list.
pub fn n8n(
    now: i64,
    offset_seconds: i32,
    pages: &[Option<&[u8]>],
    workflows: Option<&[u8]>,
) -> Option<Value> {
    let mut p = Projection::default();
    let (mut rows, mut refused, mut partial) = (vec![], false, true);
    for (i, page) in pages.iter().take(N8N_PAGES).enumerate() {
        let Some(body) = page
            .filter(|b| b.len() <= 1024 * 1024)
            .and_then(|b| serde_json::from_slice::<Value>(b).ok())
        else {
            (refused, partial) = (i == 0, i > 0);
            break;
        };
        rows.extend(body["data"].as_array().cloned().unwrap_or_default());
        if body["nextCursor"].as_str().is_none() {
            partial = false;
            break;
        }
    }
    if pages.is_empty() {
        (refused, partial) = (true, false);
    }
    if rows.len() > N8N_PAGES * 1024 {
        return None;
    }
    let flows = p.read("workflows", workflows, |v| {
        Some(v["data"].as_array().cloned().unwrap_or_default())
    });
    let all = flows.clone().unwrap_or_default();
    let id = |f: &Value| f["id"].as_str().unwrap_or("").to_owned();
    let live: Vec<&Value> = all.iter().filter(|f| f["isArchived"] != true).collect();
    let known: HashMap<String, &Value> = live.iter().map(|f| (id(f), *f)).collect();
    let floor = now - DAYS * 86_400_000;
    let mut runs: Vec<Run> = rows
        .iter()
        .filter_map(|e| {
            let at = parse_ms(e["startedAt"].as_str()?, offset_seconds)?;
            (at >= floor).then(|| Run {
                flow: e["workflowId"].as_str().unwrap_or("").to_owned(),
                status: e["status"].as_str().unwrap_or("").to_owned(),
                at,
                stopped: e["stoppedAt"]
                    .as_str()
                    .and_then(|s| parse_ms(s, offset_seconds)),
            })
        })
        .collect();
    runs.sort_by_key(|r| std::cmp::Reverse(r.at));
    let failed = |r: &Run| FAILED.contains(&r.status.as_str());
    let durations = |rs: &[&Run]| {
        rs.iter()
            .filter_map(|r| r.stopped.map(|s| (s - r.at) as f64))
            .filter(|d| *d >= 0.)
            .collect::<Vec<_>>()
    };
    let dates: Vec<String> = (0..DAYS)
        .map(|i| local_day(now - (DAYS - 1 - i) * 86_400_000, offset_seconds))
        .collect();
    let mut daily: Vec<(u64, u64)> = vec![(0, 0); dates.len()];
    for r in &runs {
        let day = local_day(r.at, offset_seconds);
        if let Some(i) = dates.iter().position(|d| *d == day) {
            daily[i].0 += 1;
            daily[i].1 += u64::from(failed(r));
        }
    }
    let archived: HashSet<String> = all
        .iter()
        .filter(|f| f["isArchived"] == true)
        .map(id)
        .collect();
    let mut order: Vec<String> = vec![];
    let mut per: HashMap<String, Vec<&Run>> = HashMap::new();
    for f in &live {
        if f["active"] == true && !per.contains_key(&id(f)) {
            order.push(id(f));
            per.insert(id(f), vec![]);
        }
    }
    for r in &runs {
        if archived.contains(&r.flow) {
            continue;
        }
        if !per.contains_key(&r.flow) {
            order.push(r.flow.clone());
        }
        per.entry(r.flow.clone()).or_default().push(r);
    }
    let mut flow_rows: Vec<(u64, String, Value)> = order
        .iter()
        .map(|fid| {
            let mine = &per[fid];
            let meta = known.get(fid);
            let last = mine.first().map_or(now, |r| r.at);
            let gaps: Vec<f64> = mine.windows(2).map(|w| (w[0].at - w[1].at) as f64).collect();
            let every = if mine.len() >= 4 { median(gaps) } else { None };
            let name = meta.and_then(|m| text(&m["name"]));
            let unpublished = meta.is_some_and(|m| {
                !m["activeVersionId"].is_null()
                    && !m["versionId"].is_null()
                    && m["versionId"] != m["activeVersionId"]
            });
            let stalled = every.is_some_and(|e| {
                e > 0.
                    && (now - last) as f64 > e * 2.5
                    && meta.is_none_or(|m| m["active"] != false)
            });
            let sort_name = name.clone().unwrap_or_else(|| fid.clone());
            (
                mine.len() as u64,
                sort_name,
                json!({
                    "id": fid, "name": name,
                    "active": meta.map(|m| m["active"] == true),
                    "runs": mine.len(),
                    "failed": mine.iter().filter(|r| failed(r)).count(),
                    "medianMs": median(durations(mine)),
                    "everyMs": every,
                    "ago": if mine.is_empty() { "—".into() } else { since((now - last) as f64 / 1000.) },
                    "unpublished": unpublished, "stalled": stalled,
                }),
            )
        })
        .collect();
    flow_rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| collate(&a.1, &b.1)));
    let all_runs: Vec<&Run> = runs.iter().collect();
    let failures: Vec<_> = runs
        .iter()
        .filter(|r| failed(r))
        .take(6)
        .map(|r| {
            json!({
                "name": known.get(&r.flow).and_then(|m| text(&m["name"]))
                    .unwrap_or_else(|| r.flow.chars().take(8).collect()),
                "ago": since((now - r.at) as f64 / 1000.),
            })
        })
        .collect();
    p.finish(json!({
        "daily": dates.iter().zip(daily).map(|(d,(runs,failed))| json!({"date":d,"runs":runs,"failed":failed})).collect::<Vec<_>>(),
        "window": {
            "days": DAYS, "runs": runs.len(),
            "failed": runs.iter().filter(|r| failed(r)).count(),
            "running": runs.iter().filter(|r| RUNNING.contains(&r.status.as_str())).count(),
            "medianMs": median(durations(&all_runs)),
        },
        "flows": flow_rows.into_iter().map(|r| r.2).collect::<Vec<_>>(),
        "failures": failures,
        "partial": partial,
        "archived": all.len() - live.len(),
        "refused": refused,
        "workflowsRefused": !refused && flows.is_none(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn key_policy_without_token() {
        let v = hermes_key(
            10_000,
            0,
            Some(br#"{"keys":[{"token":"private","models":["chat"],"rpm_limit":5,"last_active":"1970-01-01T00:00:05Z"}]}"#),
        )
        .unwrap();
        assert!(!v.to_string().contains("private"));
        assert_eq!(v["data"]["policy"]["lastActiveAgo"], 5.0);
        assert_eq!(v["data"]["policy"]["mcpServers"], json!([]));
    }
    #[test]
    fn executions_never_leak_payloads() {
        let page = br#"{"data":[{"workflowId":"abcdefghij","status":"error","startedAt":"1970-01-02T00:00:00Z","data":"private"}]}"#;
        let v = n8n(2 * 86_400_000, 0, &[Some(page)], None).unwrap();
        assert!(!v.to_string().contains("private"));
        assert_eq!(v["data"]["failures"][0]["name"], "abcdefgh");
        assert_eq!(v["data"]["workflowsRefused"], true);
        assert_eq!(v["data"]["partial"], false);
    }
}
