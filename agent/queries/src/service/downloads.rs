//! Media › Downloads: NZBGet, MeTube, the tunnel's control port, Shelfmark's
//! queue and qBittorrent. Server names, file paths, peers, categories, trackers
//! and every credential stay at the service boundary.
use super::projection::{rows, text, Ordered, Projection};
use crate::actions::tabs::js;
use serde_json::{json, Value};

const MB: f64 = 1024. * 1024.;

/// NZBGet states sizes in whole megabytes. A field that is absent is
/// unknown; one that is present but null counts as zero, as in the loader.
fn mb(v: &Value, key: &str) -> Value {
    match v.get(key) {
        None => Value::Null,
        Some(n) => js(n.as_f64().unwrap_or(0.) * MB),
    }
}

fn or_null(v: &Value) -> Value {
    if v.is_number() || v.is_boolean() {
        v.clone()
    } else if let Some(s) = v.as_str() {
        json!(daedalus_redact::redact(s))
    } else {
        Value::Null
    }
}

/// The three fixed JSON-RPC GETs in version, status, listgroups order.
pub fn nzbget(replies: [Option<&[u8]>; 3]) -> Option<Value> {
    let [version, status, groups] = replies;
    let mut p = Projection::default();
    let version = p.read("version", version, |v| Some(text(&v["result"])));
    let status = p.read("status", status, |v| Some(v["result"].clone()));
    let groups = p.read("groups", groups, |v| {
        let list = &v["result"];
        if list.is_null() {
            return Some(vec![]);
        }
        rows(list)?
            .iter()
            .map(|g| {
                let total = g["FileSizeMB"].as_f64().unwrap_or(0.);
                let left = g["RemainingSizeMB"].as_f64().unwrap_or(0.);
                Some(json!({
                    "name": text(&g["NZBName"]).as_deref().unwrap_or("?"),
                    "pct": js(if total > 0. { (total - left) / total * 100. } else { 0. }),
                    "remainingBytes": js(left * MB),
                }))
            })
            .collect::<Option<Vec<_>>>()
    });
    let r = status.flatten_result();
    let servers = match r.get("NewsServers") {
        Some(Value::Array(list)) => list
            .iter()
            .map(|s| json!({"id":s["ID"].as_u64().unwrap_or(0),"active":s["Active"]==true}))
            .collect(),
        _ => vec![],
    };
    p.finish(json!({
        "version": version.flatten(),
        "rate": or_null(&r["DownloadRate"]),
        "remainingBytes": mb(&r, "RemainingSizeMB"),
        "downloadedBytes": mb(&r, "DownloadedSizeMB"),
        "monthBytes": mb(&r, "MonthSizeMB"),
        "dayBytes": mb(&r, "DaySizeMB"),
        "paused": r["DownloadPaused"] == true,
        "standby": r["ServerStandBy"] == true,
        "uptimeSeconds": or_null(&r["UpTimeSec"]),
        "downloadSeconds": or_null(&r["DownloadTimeSec"]),
        "freeBytes": mb(&r, "FreeDiskSpaceMB"),
        "servers": servers,
        "groups": groups.unwrap_or_default(),
    }))
}

trait Flatten {
    fn flatten_result(self) -> Value;
}
impl Flatten for Option<Value> {
    fn flatten_result(self) -> Value {
        self.filter(Value::is_object).unwrap_or(json!({}))
    }
}

/// MeTube's GET /history: counts and the six newest finished titles.
pub fn metube(history: Option<&[u8]>) -> Option<Value> {
    let mut p = Projection::default();
    let h = p.read("history", history, |v| Some(v.clone()));
    let h = h.as_ref().unwrap_or(&Value::Null);
    let count = |k: &str| h[k].as_array().map(Vec::len);
    let done = h["done"].as_array().map(Vec::as_slice).unwrap_or_default();
    let recent: Vec<_> = done
        .iter()
        .rev()
        .take(6)
        .map(|d| {
            json!({
                "title": text(&d["title"]).as_deref().unwrap_or("?"),
                "status": text(&d["status"]).as_deref().unwrap_or("finished"),
            })
        })
        .collect();
    p.finish(json!({
        "queued": count("queue"), "pending": count("pending"),
        "done": done.len(), "recent": recent,
    }))
}

/// The tunnel's control server: exit country and forwarded port only, never
/// the public address.
pub fn tunnel(ip: Option<&[u8]>, port: Option<&[u8]>) -> Option<Value> {
    let mut p = Projection::default();
    let country = p.read("ip", ip, |v| Some(text(&v["country"]))).flatten();
    let port = p.read("port", port, |v| Some(v["port"].as_u64())).flatten();
    p.finish(json!({"country":country,"port":port}))
}

/// Shelfmark's GET /api/status: jobs keyed by state, then by job id.
pub fn shelfmark(status: Option<&[u8]>) -> Option<Value> {
    let mut p = Projection::default();
    // Read the bytes a second time in order; the shared reader keeps size and syntax.
    let parsed = p.read("status", status, |_| {
        serde_json::from_slice::<Ordered<Ordered<Value>>>(status?).ok()
    });
    let bucket = |state: &str| -> Vec<&Value> {
        parsed
            .iter()
            .flat_map(|o| o.0.iter())
            .filter(|(k, _)| k == state)
            .flat_map(|(_, jobs)| jobs.0.iter().map(|(_, j)| j))
            .collect()
    };
    let jobs: Vec<_> = ["downloading", "resolving", "locating", "queued", "error"]
        .into_iter()
        .flat_map(|state| {
            bucket(state).into_iter().map(move |j| {
                json!({
                    "title": text(&j["title"]).as_deref().unwrap_or("untitled"),
                    "state": state,
                    "pct": if j["progress"].is_number() { j["progress"].clone() } else { Value::Null },
                })
            })
        })
        .take(12)
        .collect();
    let counts = parsed.as_ref().map(|_| {
        json!({
            "downloading": bucket("downloading").len(),
            "queued": bucket("queued").len() + bucket("resolving").len() + bucket("locating").len(),
            "done": bucket("complete").len(),
            "errors": bucket("error").len(),
        })
    });
    p.finish(json!({"jobs":jobs,"counts":counts}))
}

/// qBittorrent after its login handshake. `None` is a refused or failed login;
/// the four reads are then never made. Version is plain text.
pub fn qbittorrent(session: Option<[Option<&[u8]>; 4]>) -> Option<Value> {
    let mut p = Projection::default();
    let Some([version, list, transfer, sync]) = session else {
        return p.finish(json!({
            "version":null,"reachable":false,"down":null,"up":null,"sessionDown":null,
            "sessionUp":null,"connection":null,"freeBytes":null,"transfers":[],
            "counts":{"leeching":0,"seeding":0,"stalled":0,"errored":0}
        }));
    };
    let version = version.and_then(|b| std::str::from_utf8(b).ok()).map(|s| {
        let s = s.trim();
        daedalus_redact::redact(s.strip_prefix('v').unwrap_or(s))
    });
    let torrents = p
        .read("torrents", list, |v| rows(v).map(<[Value]>::to_vec))
        .unwrap_or_default();
    let transfer = p.read("transfer", transfer, |v| Some(v.clone()));
    let t = transfer.as_ref().unwrap_or(&Value::Null);
    let free = p
        .read("sync", sync, |v| {
            Some(or_null(&v["server_state"]["free_space_on_disk"]))
        })
        .unwrap_or(Value::Null);
    let mut moving: Vec<(bool, f64, Value)> = torrents
        .iter()
        .map(|r| {
            let num = |k: &str| r[k].as_f64().unwrap_or(0.);
            let pct = num("progress") * 100.;
            let active = num("dlspeed") > 0. || num("upspeed") > 0.;
            let eta = &r["eta"];
            let row = json!({
                "name": text(&r["name"]), "pct": js(pct), "state": text(&r["state"]),
                "down": or_null(&r["dlspeed"]), "up": or_null(&r["upspeed"]),
                "etaSeconds": if eta.as_f64().is_some_and(|e| e >= 8_640_000.) { Value::Null } else { or_null(eta) },
                "size": or_null(&r["size"]), "active": active, "ratio": or_null(&r["ratio"]),
            });
            (active, pct, row)
        })
        .collect();
    moving.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
    });
    let state = |r: &Value| r["state"].as_str().unwrap_or("").to_ascii_lowercase();
    let count = |f: &dyn Fn(&str) -> bool| torrents.iter().filter(|r| f(&state(r))).count();
    p.finish(json!({
        "version": version, "reachable": true,
        "down": or_null(&t["dl_info_speed"]), "up": or_null(&t["up_info_speed"]),
        "sessionDown": or_null(&t["dl_info_data"]), "sessionUp": or_null(&t["up_info_data"]),
        "connection": or_null(&t["connection_status"]), "freeBytes": free,
        "transfers": moving.into_iter().take(12).map(|m| m.2).collect::<Vec<_>>(),
        "counts": {
            "leeching": count(&|s| matches!(s, "downloading" | "metadl" | "forceddl")),
            "seeding": count(&|s| matches!(s, "uploading" | "forcedup")),
            "stalled": count(&|s| s.starts_with("stalled")),
            "errored": count(&|s| matches!(s, "error" | "missingfiles")),
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browser_key_order_and_no_raw_rows() {
        let v = shelfmark(Some(
            br#"{"queued":{"b":{"title":"two"},"10":{"title":"ten"},"2":{"title":"one","path":"private"}}}"#,
        ))
        .unwrap();
        let titles: Vec<_> = v["data"]["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|j| j["title"].as_str().unwrap())
            .collect();
        assert_eq!(titles, ["one", "ten", "two"]);
        assert!(!v.to_string().contains("private"));
        let t = tunnel(Some(br#"{"public_ip":"192.0.2.1","country":"X"}"#), None).unwrap();
        assert!(!t.to_string().contains("192.0.2.1"));
        assert_eq!(t["unavailable"], json!(["port"]));
        let q = qbittorrent(None).unwrap();
        assert_eq!(q["data"]["reachable"], false);
    }
    #[test]
    fn percentages_are_written_as_the_app_writes_them() {
        let q = qbittorrent(Some([
            Some(b"v5.3.1"),
            Some(br#"[{"name":"a","progress":0,"state":"stalledDL"},{"name":"b","progress":1,"state":"uploading"},{"name":"c","progress":0.5,"state":"pausedDL"}]"#),
            Some(b"{}"),
            Some(b"{}"),
        ]))
        .unwrap();
        let pct: Vec<_> = q["data"]["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["pct"].to_string())
            .collect();
        assert_eq!(pct, ["100", "50", "0"]);
        let s = shelfmark(Some(
            br#"{"downloading":{"1":{"title":"x","progress":40}},"queued":{"2":{"title":"y"}}}"#,
        ))
        .unwrap();
        assert_eq!(s["data"]["jobs"][0]["pct"].to_string(), "40");
        assert_eq!(s["data"]["jobs"][1]["pct"], Value::Null);
        let n = nzbget([
            None,
            Some(br#"{"result":[{"NZBName":"a","FileSizeMB":10,"RemainingSizeMB":0}]}"#),
            None,
        ])
        .unwrap();
        assert_eq!(n["data"]["groups"][0]["pct"].to_string(), "100");
        assert_eq!(n["data"]["groups"][0]["remainingBytes"].to_string(), "0");
        let n = nzbget([None, Some(br#"{"result":{"RemainingSizeMB":2}}"#), None]).unwrap();
        assert_eq!(n["data"]["remainingBytes"].to_string(), "2097152");
    }
}
