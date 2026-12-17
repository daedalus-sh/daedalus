//! Network › Intercept's addon state (`network/data/intercept.ts`:
//! `loadIntercept`), read by the services reader from the proxy's API on
//! their pair bridge. The tenants are the app's declared rows (from nix)
//! merged with the ones the addon has seen, as the app merges them; it fills
//! before the route kinds, so the tenants' liveness joins on every row.
use super::{services::read, Path, Result, Value};
use daedalus_queries::services::Read;
use serde_json::{json, Map};
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) async fn intercept(data: &mut Value, socket: &Path) -> Result<()> {
    let state = read(socket, Read::InterceptState).await?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0);
    fill(data, &state, now);
    Ok(())
}

/// `x ?? fallback` on the state's field.
fn or(state: &Value, key: &str, fallback: Value) -> Value {
    match state.get(key) {
        None | Some(Value::Null) => fallback,
        Some(v) => v.clone(),
    }
}

/// JavaScript's `Math.round`.
fn js_round(x: f64) -> i64 {
    (x + 0.5).floor() as i64
}

/// `localDay(ms)`: the day in the controller's own zone, `YYYY-MM-DD`.
fn local_day(ms: f64) -> Option<String> {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms.floor() as i64)
        .single()
        .map(|t| t.format("%Y-%m-%d").to_string())
}

fn fill(data: &mut Value, state: &Value, now: f64) {
    let reachable = state.is_object();
    data["reachable"] = json!(reachable);
    data["startedAt"] = or(state, "startedAt", Value::Null);
    data["rules"] = or(state, "rules", json!([]));
    data["hosts"] = or(state, "hosts", json!([]));
    data["recent"] = or(state, "recent", json!([]));
    let ca = or(state, "ca", Value::Null);
    data["caExpires"] = match ca.get("notAfter").and_then(Value::as_f64) {
        Some(after) if !ca.is_null() => {
            let ms = after * 1000.0;
            local_day(ms)
                .map(|day| {
                    json!(format!(
                        "{day} ({} days)",
                        js_round((ms - now) / 86_400_000.0)
                    ))
                })
                .unwrap_or(Value::Null)
        }
        _ => Value::Null,
    };
    data["ca"] = ca;

    // The app's rows: the declared ones carry nix's note; `up` is kept for
    // the liveness join.
    let rows: Vec<Value> = data["tenants"].as_array().cloned().unwrap_or_default();
    let declared: Map<String, Value> = rows
        .iter()
        .filter(|r| r["declared"] == true)
        .filter_map(|r| Some((r["name"].as_str()?.to_owned(), r["note"].clone())))
        .collect();
    let seen = state
        .get("tenants")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut names: Vec<&String> = declared.keys().chain(seen.keys()).collect();
    names.sort();
    names.dedup();
    let tenants: Vec<Value> = names
        .into_iter()
        .map(|name| {
            let s = seen.get(name).cloned().unwrap_or(Value::Null);
            let up = rows
                .iter()
                .find(|r| r["name"].as_str() == Some(name))
                .map_or(Value::Null, |r| r["up"].clone());
            json!({
                "name": name,
                "note": declared.get(name).cloned().unwrap_or_else(|| or(&s, "note", json!(""))),
                "declared": declared.contains_key(name),
                "up": up,
                "flows": or(&s, "flows", json!(0)),
                "errors": or(&s, "errors", json!(0)),
                "lastSeen": or(&s, "lastSeen", Value::Null),
                "avgMs": or(&s, "avgMs", Value::Null),
                "sent": or(&s, "sent", json!(0)),
                "received": or(&s, "received", json!(0)),
            })
        })
        .collect();
    data["tenants"] = Value::Array(tenants);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tenants_merge_as_the_app_merges_them() {
        let mut data = json!({"tenants": [
            {"name": "ryot", "note": "from nix", "declared": true, "up": true, "flows": 0, "errors": 0,
             "lastSeen": null, "avgMs": null, "sent": 0, "received": 0}
        ]});
        let state = json!({"startedAt": 5, "rules": [], "hosts": [{"host": "a.example", "flows": 2}],
            "ca": {"subject": "CN=x", "fingerprint": "AA", "notBefore": 0, "notAfter": 864_000},
            "recent": [],
            "tenants": {"stray": {"note": "seen", "flows": 2, "errors": 0, "lastSeen": 9.5, "avgMs": null,
                                  "sent": 1, "received": 2},
                        "ryot": {"note": "addon", "flows": 4, "errors": 1, "lastSeen": 8, "avgMs": 3.5,
                                 "sent": 5, "received": 6}}});
        fill(&mut data, &state, 0.0);
        assert_eq!(data["reachable"], true);
        assert_eq!(
            data["tenants"],
            json!([
                {"name": "ryot", "note": "from nix", "declared": true, "up": true, "flows": 4, "errors": 1,
                 "lastSeen": 8, "avgMs": 3.5, "sent": 5, "received": 6},
                {"name": "stray", "note": "seen", "declared": false, "up": null, "flows": 2, "errors": 0,
                 "lastSeen": 9.5, "avgMs": null, "sent": 1, "received": 2}
            ])
        );
        assert!(data["caExpires"].as_str().unwrap().ends_with(" (10 days)"));
        // The proxy down: the declared rows alone, nothing reachable.
        fill(&mut data, &Value::Null, 0.0);
        assert_eq!(data["reachable"], false);
        assert_eq!(data["tenants"].as_array().unwrap().len(), 1);
        assert_eq!(data["tenants"][0]["flows"], 0);
        assert_eq!(data["ca"], Value::Null);
        assert_eq!(data["caExpires"], Value::Null);
        assert_eq!(data["rules"], json!([]));
    }
}
