//! Prowlarr comparison. Four independently nullable inputs. Never forward
//! indexer settings, connection details, fields, or arbitrary links.
use super::arr::{common, object, parse, safe};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
#[derive(Deserialize)]
struct Stats {
    indexers: Option<Vec<Stat>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stat {
    indexer_name: Option<String>,
    number_of_queries: Option<u64>,
    number_of_grabs: Option<u64>,
    number_of_failed_queries: Option<u64>,
    number_of_failed_grabs: Option<u64>,
    average_response_time: Option<f64>,
}
#[derive(Deserialize)]
struct Indexer {
    name: Option<String>,
    enable: Option<bool>,
    protocol: Option<String>,
}

pub fn project(
    status: Option<&[u8]>,
    health: Option<&[u8]>,
    stats: Option<&[u8]>,
    indexers: Option<&[u8]>,
) -> Option<Value> {
    let mut unavailable = Vec::new();
    let (version, health) = common("prowlarr", status, health, &mut unavailable)?;
    let mut stats = parse::<Stats>(object(stats))
        .and_then(|s| s.indexers)
        .unwrap_or_else(|| {
            unavailable.push("stats");
            vec![]
        });
    let configured = parse::<Vec<Indexer>>(indexers);
    if configured.is_none() {
        unavailable.push("indexers");
    }
    let enabled = configured
        .as_ref()
        .map(|v| v.iter().filter(|i| i.enable == Some(true)).count());
    let disabled = configured.as_ref().zip(enabled).map(|(v, n)| v.len() - n);
    let mut by_name = BTreeMap::new();
    for row in configured.unwrap_or_default() {
        let name = row.name.unwrap_or_default();
        let protocol = row.protocol.unwrap_or_else(|| "unknown".into());
        if !safe(&name) || !safe(&protocol) {
            return None;
        }
        by_name.insert(name, (row.enable == Some(true), protocol));
    }
    stats.sort_by_key(|s| std::cmp::Reverse(s.number_of_queries.unwrap_or_default()));
    let mut rows = vec![];
    for row in stats {
        let name = row.indexer_name.as_deref().unwrap_or("?");
        if !safe(name) || row.average_response_time.is_some_and(|n| n < 0.) {
            return None;
        }
        let meta = by_name.get(name);
        rows.push(json!({"name":name,"enabled":meta.is_some_and(|m|m.0),
        "protocol":meta.map_or("unknown",|m|m.1.as_str()),
        "queries":row.number_of_queries.unwrap_or_default(),"grabs":row.number_of_grabs.unwrap_or_default(),
        "failedQueries":row.number_of_failed_queries.unwrap_or_default(),
        "failedGrabs":row.number_of_failed_grabs.unwrap_or_default(),"responseMs":row.average_response_time}));
    }
    let out = json!({"data":{"version":version,"health":health,"counts":{"enabled":enabled,"disabled":disabled},"indexers":rows},"unavailable":unavailable});
    (serde_json::to_vec(&out).ok()?.len() <= 256 * 1024).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_arbitrary_config_or_links() {
        let out=project(Some(br#"{"version":"1.2.3.4","apiKey":"private"}"#),
          Some(br#"[{"type":"warning","source":"ConnectionCheck","wikiUrl":"https://example.invalid/private"}]"#),
          Some(br#"{"indexers":[{"indexerName":"demo","numberOfQueries":7}]}"#),
          Some(br#"[{"name":"demo","enable":true,"fields":[{"value":"private"}]}]"#)).unwrap();
        assert_eq!(out["unavailable"], json!([]));
        assert_eq!(out["data"]["health"][0]["source"], "Connection");
        assert_eq!(out["data"]["indexers"][0]["enabled"], true);
        assert!(!out.to_string().contains("private"));
    }
    #[test]
    fn missing_type_does_not_hide_siblings() {
        let out = project(
            None,
            Some(br#"[{"type":"warning"},{},{"type":null},{"type":"error"}]"#),
            None,
            None,
        )
        .unwrap();
        assert_eq!(out["data"]["health"][0]["level"], "warn");
        assert_eq!(out["data"]["health"][1]["level"], "bad");
    }
    #[test]
    fn positional_arrays_are_not_objects() {
        let out = project(
            Some(br#"["version"]"#),
            Some(br#"[["warning"]]"#),
            Some(br#"{"indexers":[[]]}"#),
            Some(b"[[]]"),
        )
        .unwrap();
        assert_eq!(
            out["unavailable"],
            json!(["status", "health", "stats", "indexers"])
        );
    }
    #[test]
    fn preserve_unavailable_inputs() {
        let out = project(None, Some(b"[]"), Some(b"{}"), Some(b"bad")).unwrap();
        assert_eq!(out["data"]["counts"]["enabled"], Value::Null);
        assert_eq!(out["unavailable"], json!(["status", "stats", "indexers"]));
        assert!(project(
            None,
            Some(br#"[{"type":"warning","wikiUrl":"https://wiki.servarr.com/prowlarr/../admin"}]"#),
            None,
            None
        )
        .unwrap()["data"]["health"][0]["url"]
            .is_null());
    }
}
