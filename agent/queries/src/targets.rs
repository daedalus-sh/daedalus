//! Monitoring › Metrics: Prometheus's scrape targets, from its HTTP API
//! (`/api/v1/targets`), the one place a dead target's `lastError` is kept.
//! A fixed frame, a fixed path and a closed projection: three numbers'
//! worth of counts and, per target that is not up, its job, instance and
//! error. Labels, URLs and discovered metadata stay in the reader.
//!
//! The projection is `loadTargets` (`app/src/modules/monitoring/data/
//! metrics.ts`) value for value, so the controller can drop it into the
//! tab where Node's own read would have gone.
use serde_json::{json, Value};

/// The whole request: nothing in it is chosen by a caller.
pub const FRAME: [u8; 16] = *b"PROMTARGETS\n\0\0\0\0";
/// The active targets of a box with a few hundred of them, with room.
pub const BODY: usize = 4 * 1024 * 1024;
/// What crosses the reader's socket.
pub const REPLY: usize = 256 * 1024;
/// Down targets listed, at most. The tab lists every one; a box with more
/// than this many dead targets is shown as unavailable, never cut short.
const LIST: usize = 1024;
/// A `lastError` longer than this is cut, after redaction.
const ERROR: usize = 2048;

pub const PATH: &str = "/api/v1/targets?state=active";

/// Prometheus's answer, projected. `None`: not a targets document, or more
/// than the projection holds. Prometheus's own `state=active` leaves the
/// dropped targets out; Node asks `state=any` and reads only the active
/// ones, so the two agree on everything shown.
pub fn project(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() > BODY {
        return None;
    }
    let body: Value = serde_json::from_slice(bytes).ok()?;
    let reply = projection(&body)?;
    serde_json::to_vec(&reply).ok().filter(|v| v.len() <= REPLY)
}

/// `{ up, down, list }`, or `null` where Node finds no `activeTargets`.
fn projection(body: &Value) -> Option<Value> {
    // `body?.data?.activeTargets`, and its `=== undefined`: only a missing
    // key (or a missing parent) is "no targets"; JSON has no undefined.
    let Some(targets) = body.get("data").and_then(|d| d.get("activeTargets")) else {
        return Some(Value::Null);
    };
    // Node would throw on anything but an array here (and fail the tab).
    let targets = targets.as_array()?;
    let present = |v: Option<&Value>| v.filter(|v| !v.is_null()).cloned();
    let mut list = vec![];
    let mut down = 0usize;
    for t in targets {
        // `t.health !== 'up'`.
        if t.get("health").and_then(Value::as_str) == Some("up") {
            continue;
        }
        down += 1;
        if list.len() == LIST {
            return None;
        }
        let labels = t.get("labels");
        let job = present(labels.and_then(|l| l.get("job")))
            .or_else(|| present(t.get("scrapePool")))
            .unwrap_or_else(|| json!("?"));
        let instance =
            present(labels.and_then(|l| l.get("instance"))).unwrap_or_else(|| json!("?"));
        // `lastError !== undefined && lastError !== '' ? lastError : '…'`.
        let error = match t.get("lastError") {
            None => json!("no error reported"),
            Some(Value::String(s)) if s.is_empty() => json!("no error reported"),
            Some(Value::String(s)) => json!(cut(&daedalus_redact::redact(s))),
            Some(other) => other.clone(),
        };
        list.push(json!({ "job": job, "instance": instance, "error": error }));
    }
    Some(json!({ "up": targets.len() - down, "down": down, "list": list }))
}
fn cut(s: &str) -> String {
    match s.char_indices().nth(ERROR) {
        Some((at, _)) => s[..at].to_owned(),
        None => s.to_owned(),
    }
}

/// The controller's side: the reply as the reader wrote it.
pub fn decode(bytes: &[u8]) -> Option<Value> {
    if bytes.len() > REPLY {
        return None;
    }
    let v: Value = serde_json::from_slice(bytes).ok()?;
    match &v {
        Value::Null => Some(v),
        Value::Object(o)
            if o.len() == 3
                && o.get("up").is_some_and(Value::is_u64)
                && o.get("down").is_some_and(Value::is_u64)
                && o.get("list").is_some_and(|l| {
                    l.as_array().is_some_and(|rows| {
                        rows.len() <= LIST
                            && rows.iter().all(|r| {
                                r.as_object().is_some_and(|r| {
                                    r.len() == 3
                                        && ["job", "instance", "error"]
                                            .iter()
                                            .all(|k| r.contains_key(*k))
                                })
                            })
                    })
                }) =>
        {
            Some(v)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_projection() {
        let body = br#"{"status":"success","data":{"activeTargets":[
          {"health":"up","labels":{"job":"a","instance":"x"},"scrapeUrl":"http://private"},
          {"health":"down","labels":{"job":"b","instance":"y"},"lastError":"Get \"http://scraper:abcdefghijklmnopqrstuvwxyz0123456789@host/metrics\": 401","discoveredLabels":{"__address__":"secret"}},
          {"health":"unknown","scrapePool":"pool","labels":{"job":null},"lastError":""}
        ],"droppedTargets":[{"discoveredLabels":{}}]}}"#;
        let reply: Value = serde_json::from_slice(&project(body).unwrap()).unwrap();
        assert_eq!(reply["up"], 1);
        assert_eq!(reply["down"], 2);
        assert_eq!(
            reply["list"][1],
            json!({"job":"pool","instance":"?","error":"no error reported"})
        );
        let text = reply.to_string();
        assert!(!text.contains("private") && !text.contains("secret"));
        assert!(
            !text.contains("abcdefghijklmnopqrstuvwxyz0123456789"),
            "{text}"
        );
        assert_eq!(decode(&project(body).unwrap()), Some(reply));
        assert_eq!(project(br#"{"data":{}}"#).unwrap(), b"null");
        assert_eq!(project(br#"{"status":"error"}"#).unwrap(), b"null");
        assert!(project(br#"{"data":{"activeTargets":null}}"#).is_none());
        assert!(project(b"<html>").is_none());
        assert!(project(&vec![b' '; BODY + 1]).is_none());
        assert!(decode(br#"{"up":1,"down":0,"list":[],"extra":1}"#).is_none());
        assert!(decode(br#"{"up":-1,"down":0,"list":[]}"#).is_none());
    }
}
