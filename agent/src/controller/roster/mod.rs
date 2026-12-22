//! Owner-only compatibility read of enrolled machines. Durable decisions
//! define membership. The ephemeral registry can enrich a matching row,
//! never enroll, approve, or restore one. No cleanup or credential fields.
pub mod desired;
use crate::{
    api::wire::{NodeKind, NodeSummary},
    identity::{fingerprint, node_id_of},
};
use chrono::{DateTime, SecondsFormat, Utc};
use daedalus_core::link::wire::NodeState;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Approved,
    Revoked,
}

/// Read model only. The policy is the stored display document, never
/// deserialized as link policy or used to authorize an operation.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Record {
    id: String,
    public_key: String,
    state: Decision,
    hostname: String,
    os: String,
    arch: String,
    agent_version: String,
    mac: Option<String>,
    lan_ip: Option<String>,
    first_seen_at: String,
    last_seen_at: String,
    approved_at: Option<String>,
    approved_by: Option<String>,
    revoked_at: Option<String>,
    policy: Option<serde_json::Map<String, Value>>,
    policy_changed_by: Option<String>,
    policy_changed_at: Option<String>,
    device: Option<Device>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Device {
    model: Option<String>,
    os_version: Option<String>,
    app_version: Option<String>,
    battery: Option<Battery>,
    storage: Option<Storage>,
    memory_bytes: Option<u64>,
    #[serde(default)]
    accessories: Vec<Watch>,
    at: String,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Watch {
    kind: WatchKind,
    name: Option<String>,
    model: Option<String>,
    os_version: Option<String>,
    os_build: Option<String>,
    battery: Option<Battery>,
    storage: Option<Storage>,
    at: String,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum WatchKind {
    Watch,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Battery {
    percent: Option<serde_json::Number>,
    charging: Option<bool>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Storage {
    total_bytes: Option<u64>,
    free_bytes: Option<u64>,
}

pub(crate) fn slug(host: &str) -> String {
    let mut name = String::new();
    for c in host.to_lowercase().chars() {
        if matches!(c, '\'' | '’') {
            continue;
        }
        if c.is_ascii_alphanumeric() {
            name.push(c);
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
        if name.len() == 32 {
            break;
        }
    }
    name.trim_end_matches('-').to_string()
}
fn millis(s: &str) -> Result<i64, &'static str> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.timestamp_millis())
        .map_err(|_| "invalid machine timestamp")
}
fn iso(t: i64) -> Result<String, &'static str> {
    Ok(DateTime::<Utc>::from_timestamp_millis(t)
        .ok_or("invalid machine timestamp")?
        .to_rfc3339_opts(SecondsFormat::Millis, true))
}
fn optional(s: Option<&str>) -> Result<Option<String>, &'static str> {
    s.map(|s| iso(millis(s)?)).transpose()
}

/// None means the controller could not be reached. An empty successful
/// snapshot means every stored machine is disconnected.
pub fn project(
    records: Vec<Record>,
    snapshot: Option<&[NodeSummary]>,
    household: &BTreeSet<String>,
    now: i64,
) -> Result<Vec<Value>, &'static str> {
    let mut seen = BTreeMap::new();
    for live in snapshot.unwrap_or_default() {
        if seen.insert(&live.id, live).is_some() {
            return Err("duplicate live identity");
        }
    }
    let mut ids = BTreeSet::new();
    let mut result = BTreeMap::new();
    for n in records {
        let mut key = [0u8; 32];
        hex::decode_to_slice(&n.public_key, &mut key).map_err(|_| "invalid public key")?;
        if node_id_of(&key) != n.id || !ids.insert(n.id.clone()) {
            return Err("ambiguous stored identity");
        }
        let fp = fingerprint(&key);
        let summary = seen.get(&n.id).copied();
        if summary.is_some_and(|s| s.fingerprint != fp) {
            return Err("crossed machine identity");
        }
        let approved = n.state == Decision::Approved;
        let s = summary.filter(|s| approved && s.state == NodeState::Approved);
        let light = matches!(n.os.as_str(), "ios" | "ipados")
            || s.is_some_and(|s| s.kind == NodeKind::Light);
        let connected = snapshot.map(|_| s.is_some_and(|s| s.connected));
        let policy = n.policy.unwrap_or_default();
        let settings = desired::Settings::read(policy.clone())?;
        let name = settings
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&n.hostname);
        let net_name = settings.name.unwrap_or_else(|| slug(&n.hostname));
        let reserved = n
            .mac
            .as_ref()
            .is_some_and(|mac| household.contains(&mac.to_ascii_lowercase()));
        let first = millis(&n.first_seen_at)?;
        let stored = millis(&n.last_seen_at)?;
        let heard = s
            .and_then(|s| s.last_seen.as_deref())
            .and_then(|t| millis(t).ok())
            .unwrap_or(stored)
            .max(stored);
        let elapsed = now.saturating_sub(heard).max(0);
        let age = if elapsed % 1000 == 0 {
            json!(elapsed / 1000)
        } else {
            json!(elapsed as f64 / 1000.0)
        };
        let claude = s
            .filter(|s| !light && s.kind == NodeKind::Agent)
            .and_then(|s| s.claude.as_ref());
        let device = n.device.filter(|_| light);
        let row = json!({
        "id":n.id,"publicKey":n.public_key,"fingerprint":fp,"state":n.state,
        "hostname":n.hostname,"name":name,"netName":net_name,"namedByHousehold":reserved,
        "os":n.os,"arch":n.arch,"agentVersion":s.and_then(|s|s.agent_version.as_deref()).unwrap_or(&n.agent_version),
        "mac":n.mac,"lanIp":s.and_then(|s|s.lan_ip.as_ref()).or(n.lan_ip.as_ref()),
        "firstSeenAt":iso(first)?,"lastSeenAt":iso(heard)?,"approvedAt":optional(n.approved_at.as_deref())?,
        "approvedBy":n.approved_by,"revokedAt":optional(n.revoked_at.as_deref())?,
        "policy":policy,"policyChangedBy":n.policy_changed_by,"policyChangedAt":optional(n.policy_changed_at.as_deref())?,
        "connected":connected,"claude":claude,"lastSeenAgo":age,"light":light,"device":device
        });
        result.insert((first, n.id), row);
    }
    Ok(result.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Value {
        serde_json::from_str(include_str!("roster.json")).unwrap()
    }
    fn records(f: &Value) -> Vec<Record> {
        serde_json::from_value(f["records"].clone()).unwrap()
    }
    fn summary(f: &Value) -> NodeSummary {
        let v = &f["live"];
        NodeSummary {
            id: v["id"].as_str().unwrap().into(),
            public_key: hex::encode([1; 32]),
            fingerprint: fingerprint(&[1; 32]),
            state: NodeState::Approved,
            kind: NodeKind::Agent,
            connected: true,
            since: None,
            pairing_code: None,
            last_seen: Some(v["last_seen"].as_str().unwrap().into()),
            hostname: None,
            os: None,
            arch: None,
            agent_version: Some(v["agent_version"].as_str().unwrap().into()),
            lan_ip: Some(v["lan_ip"].as_str().unwrap().into()),
            mac: None,
            claude: None,
            form: None,
            model: None,
            status: None,
            status_at: None,
        }
    }
    fn rows(f: &Value, live: Option<&[NodeSummary]>) -> Result<Vec<Value>, &'static str> {
        let mut records = records(f);
        records.reverse();
        project(
            records,
            live,
            &BTreeSet::from(["aa:bb:cc:dd:ee:ff".to_owned()]),
            f["now"].as_i64().unwrap(),
        )
    }
    #[test]
    fn legacy_rows_match_with_missing_registry_sleeping_node_and_watch() {
        let f = fixture();
        for (field, live) in [
            ("offline", None),
            ("empty", Some(vec![])),
            ("online", Some(vec![summary(&f)])),
        ] {
            let values = rows(&f, live.as_deref()).unwrap();
            assert_eq!(json!(values), f[field]);
        }
    }
    #[test]
    fn reject_crossed_or_ambiguous_identity_and_never_refresh_revoked_facts() {
        let mut f = fixture();
        let mut s = summary(&f);
        assert!(rows(&f, Some(&[s.clone(), s.clone()])).is_err());
        s.fingerprint = fingerprint(&[2; 32]);
        assert!(rows(&f, Some(&[s])).is_err());
        let mut s = summary(&f);
        s.state = NodeState::Pending;
        assert_eq!(json!(rows(&f, Some(&[s])).unwrap()), f["empty"]);
        f["records"][0]["state"] = json!("revoked");
        let listed = rows(&f, Some(&[summary(&f)])).unwrap();
        assert_eq!(listed[0]["connected"], false);
        assert_eq!(listed[0]["lanIp"], "192.0.2.5");
        assert_eq!(listed[0]["agentVersion"], "1.0");
        let dup = f["records"][0].clone();
        f["records"][1] = dup;
        assert!(rows(&f, None).is_err());
        f["records"][1]["publicKey"] = json!(hex::encode([3; 32]));
        assert!(rows(&f, None).is_err());
    }
    #[test]
    fn refuses_unknown_policy_and_unrelated_secrets() {
        let mut f = fixture();
        f["records"][0]["policy"]["token"] = json!("unexpected");
        assert!(rows(&f, None).is_err());
        f["records"][0]["credential"] = json!("unexpected");
        assert!(serde_json::from_value::<Vec<Record>>(f["records"].clone()).is_err());
    }
    #[test]
    fn time_regression_and_future_clocks() {
        let f = fixture();
        let mut s = summary(&f);
        s.last_seen = Some("2000-01-01T00:00:00Z".into());
        assert_eq!(
            rows(&f, Some(&[s.clone()])).unwrap()[0]["lastSeenAt"],
            f["offline"][0]["lastSeenAt"]
        );
        s.last_seen = Some("2099-01-01T00:00:00Z".into());
        assert_eq!(rows(&f, Some(&[s])).unwrap()[0]["lastSeenAgo"], 0);
    }
}
