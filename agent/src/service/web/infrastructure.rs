//! Server › System › Who does what and Settings › Accounts (wave 6.6.4): roles,
//! their providers and dependents, and the accounts the box holds
//! credentials for, read from the host's `infrastructure` export
//! (nix/lib/manifest/infrastructure.nix). Reads only: a switch goes to the
//! draft through the existing module switch, and lands with Apply.
//!
//! Anything that is not the table this version knows (another domain or
//! version, an unknown field) is a failure, never a partial screen.

use super::operations::{ignored, output, read_bounded, Context, OpError, Reply};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::{future::Future, pin::Pin};

/// The catalog, from its own export (wave 6.6.6).
pub(super) mod catalog;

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
pub(super) struct Data {
    pub(super) roles: BTreeMap<String, Role>,
    modules: BTreeMap<String, Provider>,
    pub(super) accounts: BTreeMap<String, Account>,
}

/// One need on a role or a module: who has it, and what it does without it.
#[derive(Deserialize, Serialize, Debug, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
struct Need {
    module: String,
    need: String,
    enabled: bool,
    missing: String,
    reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    via: Option<String>,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Role {
    candidates: Vec<String>,
    pub(super) provider: Option<String>,
    required: bool,
    consumers: Vec<Need>,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Impact {
    runs: Vec<String>,
    units: Vec<String>,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Provider {
    name: String,
    enabled: bool,
    provides: Vec<String>,
    required: bool,
    dependents: Vec<Need>,
    impact: Impact,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Account {
    pub(super) label: String,
    settings: Option<String>,
    pub(super) users: Vec<String>,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
struct RolesOut<'a> {
    roles: &'a BTreeMap<String, Role>,
    modules: &'a BTreeMap<String, Provider>,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
struct AccountsOut<'a> {
    accounts: &'a BTreeMap<String, Account>,
}

pub(super) async fn read(ctx: &Context) -> Result<Data, OpError> {
    let path = ctx
        .export
        .as_ref()
        .ok_or(OpError::Failed)?
        .join("infrastructure.json");
    parse(&read_bounded(&path, LIMIT).await.ok_or(OpError::Failed)?)
}

fn parse(bytes: &[u8]) -> Result<Data, OpError> {
    let export: Export = serde_json::from_slice(bytes).map_err(|_| OpError::Failed)?;
    if export.domain != "infrastructure" || export.schema_version != 1 {
        return Err(OpError::Failed);
    }
    Ok(export.data)
}

pub(super) fn roles_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        ignored(input);
        let data = read(ctx).await?;
        output(&RolesOut {
            roles: &data.roles,
            modules: &data.modules,
        })
    })
}

pub(super) fn accounts_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        ignored(input);
        let data = read(ctx).await?;
        output(&AccountsOut {
            accounts: &data.accounts,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn export(data: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "domain": "infrastructure",
            "schemaVersion": 1,
            "data": data,
        }))
        .unwrap()
    }

    fn sample() -> Value {
        json!({
            "roles": {"sign-in": {
                "candidates": ["pocket-id"],
                "provider": "pocket-id",
                "required": true,
                "consumers": [{"module": "grocy", "need": "login", "enabled": true,
                    "missing": "block", "reason": "No local login.", "via": "sign-in"}]
            }},
            "modules": {"pocket-id": {
                "name": "Pocket ID", "enabled": true, "provides": ["sign-in"], "required": true,
                "dependents": [{"module": "grocy", "need": "login", "enabled": true,
                    "missing": "block", "reason": "No local login.", "via": "sign-in"}],
                "impact": {"runs": ["pocket-id"], "units": ["pocket-id-clients"]}
            }},
            "accounts": {"cloudflare": {"label": "Cloudflare", "settings": "accounts",
                "users": ["traefik"]}}
        })
    }

    #[test]
    fn reads_roles_dependents_and_accounts() {
        let data = parse(&export(sample())).unwrap();
        let role = &data.roles["sign-in"];
        assert_eq!(role.provider.as_deref(), Some("pocket-id"));
        assert!(role.required);
        assert_eq!(data.modules["pocket-id"].dependents[0].module, "grocy");
        assert_eq!(
            data.modules["pocket-id"].impact.units,
            ["pocket-id-clients"]
        );
        assert_eq!(data.accounts["cloudflare"].users, ["traefik"]);
        let roles = serde_json::to_value(RolesOut {
            roles: &data.roles,
            modules: &data.modules,
        })
        .unwrap();
        assert_eq!(roles["roles"]["sign-in"]["consumers"][0]["via"], "sign-in");
        assert!(roles.get("accounts").is_none());
    }

    #[test]
    fn refuses_another_table() {
        let mut other = sample();
        other["roles"]["sign-in"]["secret"] = json!("x");
        assert!(parse(&export(other)).is_err());
        let mut bytes: Value = serde_json::from_slice(&export(sample())).unwrap();
        bytes["schemaVersion"] = json!(2);
        assert!(parse(&serde_json::to_vec(&bytes).unwrap()).is_err());
        bytes["schemaVersion"] = json!(1);
        bytes["domain"] = json!("faces");
        assert!(parse(&serde_json::to_vec(&bytes).unwrap()).is_err());
    }
}
