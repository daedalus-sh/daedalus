//! The link-facing subset of a machine's stored policy: the set
//! `nodes.set_desired` takes. Since 6.3.6 the controller sends it to itself
//! from the registry (service/machines_owner/tail.rs); the enrollment
//! decision, export policy and display names stay separate.
use super::{slug, Decision, Record};
use crate::{
    api::wire::{DesiredNode, DesiredPolicy, DesiredState, NodeKind, SetDesired},
    controller::{api::desired_entries, link::DesiredEntry},
    integrations::Integration,
    node::providers::LEMONADE_DEFAULT_PORT,
    service::web::integrations::wanted,
};
use daedalus_core::link::wire::{
    Policy, PowerWanted, ProviderPin, ProviderPolicy, ProvidersPolicy, RunnersPolicy,
    MAX_PARALLEL_RUNNERS,
};
use serde::Deserialize;
use serde_json::Value;
use std::net::Ipv4Addr;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Settings {
    pub(super) display_name: Option<String>,
    pub(super) name: Option<String>,
    awake_hold: Option<bool>,
    claude_remote_control: Option<bool>,
    claude_workdir: Option<String>,
    santree: Option<bool>,
    alert_link_down: Option<bool>,
    providers: Option<Providers>,
    runners: Option<bool>,
    runners_parallel: Option<i64>,
    runners_pin: Option<ProviderPin>,
    game_readers: Option<bool>,
    /// Integration id → whether this machine reads it.
    integrations: Option<std::collections::BTreeMap<String, bool>>,
    // The release the box applies (wave 6.3.8), as the agent hears it.
    agent_pin: Option<String>,
    // These stay on the controller.
    #[serde(rename = "hardware")]
    _hardware: Option<std::collections::BTreeMap<String, String>>,
    #[serde(rename = "watchName")]
    _watch_name: Option<String>,
    #[serde(rename = "pinAddress")]
    _pin_address: Option<bool>,
}
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Providers {
    lemonade: Option<Lemonade>,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Lemonade {
    port: Option<u16>,
    offer: Option<bool>,
    always_on: Option<bool>,
    wanted: Option<PowerWanted>,
    pin: Option<ProviderPin>,
    #[serde(rename = "models")]
    _models: Option<std::collections::BTreeMap<String, Model>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Model {
    #[serde(rename = "alias")]
    _alias: Option<String>,
    #[serde(rename = "offer")]
    _offer: Option<bool>,
    #[serde(rename = "mode")]
    _mode: Option<String>,
}
impl Settings {
    pub(super) fn read(policy: serde_json::Map<String, Value>) -> Result<Self, &'static str> {
        serde_json::from_value(Value::Object(policy)).map_err(|_| "invalid stored machine policy")
    }
}

fn label(s: &str) -> bool {
    (1..=63).contains(&s.len())
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}
fn domain(s: &str) -> bool {
    s.len() <= 253 && s.split('.').all(label)
}

fn node(
    n: Record,
    lan: &str,
    base: &str,
    on: &[&'static Integration],
) -> Result<DesiredNode, &'static str> {
    let mut entry = DesiredNode {
        id: n.id,
        public_key: n.public_key,
        state: DesiredState::Revoked,
        policy: None,
        name: None,
        kind: None,
    };
    if n.state == Decision::Revoked {
        return Ok(entry);
    }
    entry.state = DesiredState::Approved;
    let light = matches!(n.os.as_str(), "ios" | "ipados");
    if light {
        entry.kind = Some(NodeKind::Light);
    }
    let settings = Settings::read(n.policy.unwrap_or_default())?;
    entry.name = settings
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let name = settings.name.unwrap_or_else(|| slug(&n.hostname));
    if !label(&name)
        || name.len() > 32
        || !domain(&format!("{name}.{lan}"))
        || !domain(&format!("lemonade-{name}.{base}"))
    {
        return Err("invalid provider hostname");
    }
    let l = if light {
        Lemonade::default()
    } else {
        settings
            .providers
            .unwrap_or_default()
            .lemonade
            .unwrap_or_default()
    };
    let port = l.port.unwrap_or(LEMONADE_DEFAULT_PORT);
    if port == 0 {
        return Err("invalid provider port");
    }
    let mut origins = vec![format!("http://{name}.{lan}:{port}")];
    if let Some(s) = n.lan_ip.filter(|s| !s.is_empty()) {
        let ip = s.parse::<Ipv4Addr>().map_err(|_| "invalid LAN address")?;
        origins.push(format!("http://{ip}:{port}"));
    }
    origins.push(format!("https://lemonade-{name}.{base}"));
    let runners = if !light && settings.runners == Some(true) {
        RunnersPolicy {
            enabled: true,
            parallel: settings
                .runners_parallel
                .unwrap_or(1)
                .clamp(1, MAX_PARALLEL_RUNNERS as i64) as u8,
            pin: settings.runners_pin,
        }
    } else {
        RunnersPolicy::default()
    };
    entry.policy = Some(DesiredPolicy {
        offer_lemonade: l.offer.unwrap_or(false),
        alert_link: !light && settings.alert_link_down.unwrap_or(true),
        policy: Policy {
            awake_hold: !light && settings.awake_hold.unwrap_or(true),
            claude_remote_control: !light && settings.claude_remote_control.unwrap_or(true),
            claude_workdir: settings
                .claude_workdir
                .as_deref()
                .map(str::trim)
                .filter(|s| !light && !s.is_empty())
                .map(str::to_owned),
            santree: !light && settings.santree.unwrap_or(false),
            providers: ProvidersPolicy {
                lemonade: Some(ProviderPolicy {
                    port: Some(port),
                    pin: l.pin,
                    wanted: l.wanted,
                    always_on: l.always_on,
                    allowed_origins: origins,
                }),
            },
            runners,
            game_readers: settings.game_readers.unwrap_or(true),
            integrations: if light {
                vec![]
            } else {
                wanted(on, &n.os, &settings.integrations.unwrap_or_default())
            },
            // The release the box applies: absent, the machine keeps the
            // newest ready and installs nothing (node/update/). A phone
            // updates from its store.
            agent_pin: settings
                .agent_pin
                .as_deref()
                .map(str::trim)
                .filter(|s| !light && !s.is_empty())
                .map(str::to_owned),
            ..Policy::default()
        },
    });
    Ok(entry)
}

/// Validate the *whole* snapshot through the IPC decoder's checks. A
/// partial set can revoke unrelated nodes, so never skip a corrupt row.
pub fn plan(
    records: Vec<Record>,
    lan: &str,
    base: &str,
    on: &[&'static Integration],
) -> Result<Vec<DesiredEntry>, &'static str> {
    desired_entries(set(records, lan, base, on)?).map_err(|_| "invalid desired set")
}

/// The set `nodes.set_desired` takes, as the controller sends it to itself
/// since 6.3.6 (service/machines_owner/tail.rs): every row, sorted by id,
/// and only once the whole set passes the same checks as `plan`. `on`
/// is the integrations whose module runs.
pub fn set(
    records: Vec<Record>,
    lan: &str,
    base: &str,
    on: &[&'static Integration],
) -> Result<SetDesired, &'static str> {
    let mut nodes = records
        .into_iter()
        .map(|r| node(r, lan, base, on))
        .collect::<Result<Vec<_>, _>>()?;
    nodes.sort_by(|a, b| a.id.cmp(&b.id));
    let set = SetDesired { nodes };
    desired_entries(set.clone()).map_err(|_| "invalid desired set")?;
    Ok(set)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Value {
        serde_json::from_str(include_str!("roster.json")).unwrap()
    }
    fn planned(f: &Value) -> Result<Vec<DesiredEntry>, &'static str> {
        plan(
            serde_json::from_value(f["records"].clone()).unwrap(),
            "home.arpa",
            "example.test",
            &[],
        )
    }
    #[test]
    fn accepts_the_same_entries_as_the_live_desired_set_decoder() {
        let f = fixture();
        let entries = planned(&f).unwrap();
        let expected = desired_entries(SetDesired {
            nodes: serde_json::from_value(f["desired"].clone()).unwrap(),
        })
        .unwrap();
        assert_eq!(entries.len(), expected.len());
        for (a, b) in entries.iter().zip(&expected) {
            assert_eq!(a.id, b.id);
            assert_eq!(a.name, b.name);
            assert_eq!(a.state, b.state);
            assert_eq!(a.kind, b.kind);
            assert_eq!(a.policy, b.policy);
            assert_eq!(a.alert_link, b.alert_link);
            assert_eq!(a.offer_lemonade, b.offer_lemonade);
        }
    }
    #[test]
    fn the_game_readers_are_on_unless_the_row_says_off_and_only_off_is_said() {
        let mut f = fixture();
        let on = planned(&f).unwrap();
        assert!(on.iter().all(|e| e.policy.game_readers));
        let wire = serde_json::to_value(&on[0].policy).unwrap();
        assert!(wire.get("game_readers").is_none());
        // An agent reads the absent key as on.
        let kept: Policy = serde_json::from_value(wire).unwrap();
        assert!(kept.game_readers);
        let id = f["records"][0]["id"].as_str().unwrap().to_owned();
        f["records"][0]["policy"]["gameReaders"] = serde_json::json!(false);
        let off = planned(&f).unwrap();
        let policy = &off.iter().find(|e| e.id == id).unwrap().policy;
        assert!(!policy.game_readers);
        assert_eq!(serde_json::to_value(policy).unwrap()["game_readers"], false);
    }
    /// Turned off, no machine is told of it: nothing reads there and the link
    /// takes nothing. On, each machine's row may say no.
    #[test]
    fn an_integration_is_asked_for_while_its_module_is_on_and_the_row_allows() {
        let mut f = fixture();
        let ids = |f: &Value, on: &[&'static Integration]| -> Vec<Vec<String>> {
            let records: Vec<Record> = serde_json::from_value(f["records"].clone()).unwrap();
            plan(records, "home.arpa", "example.test", on)
                .unwrap()
                .into_iter()
                .filter(|e| e.state == DesiredState::Approved)
                .map(|e| e.policy.integrations)
                .collect()
        };
        let sample = [&crate::integrations::sample::INTEGRATION];
        assert!(ids(&f, &[]).iter().all(Vec::is_empty));
        let before = ids(&f, &sample)
            .iter()
            .filter(|p| **p == ["sample"])
            .count();
        assert!(before > 0);
        f["records"][0]["policy"]["integrations"] =
            serde_json::json!({"sample": false, "gone": true});
        let after = ids(&f, &sample)
            .iter()
            .filter(|p| **p == ["sample"])
            .count();
        assert_eq!(after, before - 1);
    }
    #[test]
    fn the_release_the_box_applies_is_said_only_when_set() {
        let mut f = fixture();
        let none = planned(&f).unwrap();
        assert!(none.iter().all(|e| e.policy.agent_pin.is_none()));
        assert!(serde_json::to_value(&none[0].policy)
            .unwrap()
            .get("agent_pin")
            .is_none());
        let id = f["records"][0]["id"].as_str().unwrap().to_owned();
        f["records"][0]["policy"]["agentPin"] = serde_json::json!("0.40.0");
        let set = planned(&f).unwrap();
        let policy = &set.iter().find(|e| e.id == id).unwrap().policy;
        assert_eq!(policy.agent_pin.as_deref(), Some("0.40.0"));
        assert_eq!(serde_json::to_value(policy).unwrap()["agent_pin"], "0.40.0");
    }
    #[test]
    fn invalid_keys_origins_or_runner_pins_do_not_produce_a_partial_set() {
        for (k, v) in [
            ("publicKey", serde_json::json!("zz")),
            ("lanIp", serde_json::json!("192.0.2.1@other")),
            ("policy", serde_json::json!({"name":"test/other"})),
            (
                "policy",
                serde_json::json!({"runners":true,"runnersPin":{"url":"bad"}}),
            ),
            (
                "policy",
                serde_json::json!({"providers":{"lemonade":{"port":0}}}),
            ),
        ] {
            let mut f = fixture();
            f["records"][0][k] = v;
            assert!(planned(&f).is_err());
        }
    }
}
