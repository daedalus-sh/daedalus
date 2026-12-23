//! Server › Network › Addresses, Inbound and Outbound (wave 6.6.5): the effective
//! record of each web app's reach and sign-in, each VPN exit and its
//! tenants, and each direct client's approved forward proxies, read from the
//! host's `connectivity` export (nix/stacks/daedalus/network-view.nix), with
//! the source that won each choice. A read: a change goes to the draft.
//!
//! Anything that is not the table this version knows (another domain or
//! version, an unknown field) is a failure, never a partial screen.

use super::operations::{ignored, output, read_bounded, Context, OpError, Reply};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::{future::Future, pin::Pin};

const LIMIT: u64 = 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Export {
    domain: String,
    schema_version: u32,
    data: Data,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Data {
    inbound: BTreeMap<String, Inbound>,
    exits: BTreeMap<String, Exit>,
    runs: BTreeMap<String, Run>,
    proxies: BTreeMap<String, Proxy>,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Allows {
    own_login: bool,
    box_login: bool,
    allow_public: bool,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Inbound {
    hostname: String,
    reach: Reach,
    sign_in: SignIn,
    reach_source: String,
    sign_in_source: String,
    allows: Allows,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Reach {
    Home,
    Public,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum SignIn {
    Box,
    Own,
    None,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Exit {
    vault: Option<String>,
    key_expiry: Option<String>,
    tenants: Vec<String>,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Run {
    app: Option<String>,
    exit: String,
    eligible: Vec<String>,
    source: String,
    restart_by_exit: BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Proxy {
    allowed: Vec<String>,
    selected: Option<String>,
}

fn parse(bytes: &[u8]) -> Result<Data, OpError> {
    let export: Export = serde_json::from_slice(bytes).map_err(|_| OpError::Failed)?;
    if export.domain != "connectivity" || export.schema_version != 1 {
        return Err(OpError::Failed);
    }
    Ok(export.data)
}

pub(super) fn effective_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        ignored(input);
        let path = ctx
            .export
            .as_ref()
            .ok_or(OpError::Failed)?
            .join("connectivity.json");
        let bytes = read_bounded(&path, LIMIT).await.ok_or(OpError::Failed)?;
        output(&parse(&bytes)?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn export(data: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({"domain": "connectivity", "schemaVersion": 1, "data": data}))
            .unwrap()
    }

    fn sample() -> Value {
        json!({
            "inbound": {"t3code": {
                "hostname": "t3.example.org", "reach": "public", "signIn": "box",
                "reachSource": "module", "signInSource": "module",
                "allows": {"ownLogin": false, "boxLogin": true, "allowPublic": true}
            }},
            "exits": {"gluetun": {"vault": "downloads", "keyExpiry": "2027-04-03",
                "tenants": ["sonarr"]}},
            "runs": {"sonarr": {"app": null, "exit": "gluetun", "eligible": ["gluetun"],
                "source": "module", "restartByExit": {"gluetun": []}}},
            "proxies": {"fetcher": {"allowed": ["egress"], "selected": null}}
        })
    }

    #[test]
    fn reads_the_effective_record_and_echoes_it() {
        let data = parse(&export(sample())).unwrap();
        assert_eq!(data.inbound["t3code"].reach, Reach::Public);
        assert_eq!(data.exits["gluetun"].tenants, ["sonarr"]);
        assert_eq!(data.runs["sonarr"].eligible, ["gluetun"]);
        assert_eq!(data.proxies["fetcher"].selected, None);
        assert_eq!(serde_json::to_value(&data).unwrap(), sample());
    }

    #[test]
    fn refuses_another_table() {
        let mut bad = sample();
        bad["inbound"]["t3code"]["reach"] = json!("everyone");
        assert!(parse(&export(bad)).is_err());
        let mut extra = sample();
        extra["exits"]["gluetun"]["key"] = json!("x");
        assert!(parse(&export(extra)).is_err());
        let mut other: Value = serde_json::from_slice(&export(sample())).unwrap();
        other["domain"] = json!("network");
        assert!(parse(&serde_json::to_vec(&other).unwrap()).is_err());
    }
}
