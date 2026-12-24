//! What a device last said of itself, as the pages read it (`DeviceFacts`,
//! ui/src/lib/agent/light.ts): its telemetry and status over what was kept
//! before. Kept for a phone paired with a code beside its grant (grants.rs
//! `keep_phone`), and for one from before codes in its machine's row
//! (service/machines_owner/tail.rs), where a computer's model is kept too.
use serde_json::{json, Value};

/// A watch's "watchOS 26.1" → "26.1".
fn bare_version(v: &Value) -> Value {
    let s = v.as_str().unwrap_or("");
    let s = s
        .strip_prefix("watchOS ")
        .or_else(|| s.strip_prefix("watchos "))
        .unwrap_or(s)
        .trim();
    if s.is_empty() {
        Value::Null
    } else {
        json!(s)
    }
}

fn or_prior(now: &Value, prior: Option<&Value>) -> Value {
    if now.is_null() {
        prior.cloned().unwrap_or(Value::Null)
    } else {
        now.clone()
    }
}

/// The watches of one telemetry sample (`accessoriesOf`).
fn accessories_of(t: &Value, at: &str) -> Value {
    let list = t["accessories"].as_array().cloned().unwrap_or_default();
    Value::Array(
        list.iter()
            .filter(|a| a["kind"] == "watch")
            .map(|a| {
                let storage = if a["storage_total_bytes"].is_null() && a["storage_free_bytes"].is_null() {
                    Value::Null
                } else {
                    json!({"totalBytes": a["storage_total_bytes"], "freeBytes": a["storage_free_bytes"]})
                };
                let battery = if a["battery"].is_null() {
                    Value::Null
                } else {
                    json!({"percent": a["battery"]["percent"], "charging": a["battery"]["charging"]})
                };
                let sampled = a["sampled_at"]
                    .as_str()
                    .filter(|s| chrono::DateTime::parse_from_rfc3339(s).is_ok());
                json!({
                    "kind": "watch",
                    "name": a["name"],
                    "model": a["model"],
                    "osVersion": bare_version(&a["os_version"]),
                    "osBuild": a["os_build"],
                    "battery": battery,
                    "storage": storage,
                    "at": sampled.unwrap_or(at),
                })
            })
            .collect(),
    )
}

/// `deviceFactsFrom`: what a phone's detail says, over what its row kept; a
/// field it did not report this time keeps its last value, but for the
/// accessories, which a sample lists whole. None when there is nothing new.
pub(crate) fn device_facts(d: &Value, prior: Option<&Value>, at: &str) -> Option<Value> {
    let s = &d["status"];
    let t = &d["telemetry"];
    if s.is_null() && t.is_null() {
        return None;
    }
    let p = |k: &str| prior.and_then(|p| p.get(k)).filter(|v| !v.is_null());
    // The volume the storage figure is about: its largest, the first of equals.
    let disk = t["disks"].as_array().and_then(|disks| {
        let size = |d: &Value| d["total_bytes"].as_u64().unwrap_or(0);
        disks
            .iter()
            .fold(None, |best: Option<&Value>, d| match best {
                Some(b) if size(b) >= size(d) => Some(b),
                _ => Some(d),
            })
            .cloned()
    });
    let model = if t.is_null() || t["machine"]["model"].is_null() {
        d["model"].clone()
    } else {
        t["machine"]["model"].clone()
    };
    let os_version = match s["os_version"].as_str() {
        Some("") | None => Value::Null,
        Some(v) => json!(v),
    };
    let app = if d["agent_version"].is_null() {
        s["version"].clone()
    } else {
        d["agent_version"].clone()
    };
    let memory = if t["memory"]["total_bytes"].is_null() {
        s["memory_bytes"].clone()
    } else {
        t["memory"]["total_bytes"].clone()
    };
    Some(json!({
        "model": or_prior(&model, p("model")),
        "osVersion": or_prior(&os_version, p("osVersion")),
        "appVersion": or_prior(&app, p("appVersion")),
        "battery": if t["battery"].is_null() {
            p("battery").cloned().unwrap_or(Value::Null)
        } else {
            json!({"percent": t["battery"]["percent"], "charging": t["battery"]["charging"]})
        },
        "storage": match &disk {
            None => p("storage").cloned().unwrap_or(Value::Null),
            Some(d) => json!({"totalBytes": d["total_bytes"], "freeBytes": d["free_bytes"]}),
        },
        "memoryBytes": or_prior(&memory, p("memoryBytes")),
        "accessories": if t.is_null() {
            p("accessories").cloned().unwrap_or(json!([]))
        } else {
            accessories_of(t, at)
        },
        "at": at,
    }))
}

/// Whether two readings say the same thing, their times aside; a row kept
/// before accessories existed reads as having none.
pub(crate) fn same_device(a: &Value, b: Option<&Value>) -> bool {
    let norm = |v: &Value| {
        let mut v = v.clone();
        if let Some(o) = v.as_object_mut() {
            o.remove("at");
            o.entry("accessories").or_insert(json!([]));
        }
        v
    };
    b.is_some_and(|b| norm(a) == norm(b))
}

/// What a computer is, once it said it and what is kept says otherwise: its
/// pages show it while it sleeps. It has no other fact here, only the model.
pub(crate) fn computer_facts(d: &Value, kept: Option<&Value>, at: &str) -> Option<Value> {
    let m = &d["telemetry"]["machine"];
    let model = ["board_product", "model"]
        .iter()
        .find_map(|k| m[*k].as_str().filter(|s| !s.is_empty()))?;
    if kept.is_some_and(|k| k["model"] == model) {
        return None;
    }
    Some(json!({
        "model": model, "osVersion": null, "appVersion": null, "battery": null,
        "storage": null, "memoryBytes": null, "accessories": [], "at": at,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_is_kept_by_its_model_and_written_once() {
        let of = |machine: Value| json!({"telemetry": {"machine": machine}});
        let at = "2026-12-24T00:00:00.000Z";
        let mac = of(json!({"board_product": null, "model": "Mac14,2"}));
        let first = computer_facts(&mac, None, at).unwrap();
        assert_eq!(first["model"], "Mac14,2");
        assert_eq!(computer_facts(&mac, Some(&first), "later"), None);
        // Asleep, or without a word on what it is: what is kept stays.
        for silent in [json!({"telemetry": null}), of(json!({"model": ""}))] {
            assert_eq!(computer_facts(&silent, Some(&first), at), None);
        }
        let desktop = of(json!({"board_product": "A BOARD", "model": "To be filled"}));
        assert_eq!(
            computer_facts(&desktop, Some(&first), at).unwrap()["model"],
            "A BOARD"
        );
    }
}
