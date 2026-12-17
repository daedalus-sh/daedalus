//! Only the migration bridge may translate a selected legacy adapter into
//! an invocation. Routing metadata is never proof of caller identity.
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Mode {
    #[serde(rename = "R")]
    Read,
    #[serde(rename = "W")]
    Write,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    SignIn,
    Session,
    Admin,
    DeviceRead,
    DeviceWrite,
    TokenRead,
    TokenWrite,
}
/// Who serves an operation's browser channels. Authorization stays with the
/// legacy authority either way during the transition: a `Rust` operation is
/// first granted by Node (authorize-only), then run by the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Legacy,
    Rust,
}
/// The operation ids that have a Rust handler. The host list
/// (`fleet.daedalus.rustOperations`) is checked against this file at
/// evaluation time, and the controller checks its registry matches it.
pub const RUST_HANDLERS: &str = include_str!("../catalog/rust-handlers.json");
/// Parses `DAEDALUS_RUST_OPERATIONS`: comma-separated ids, empty for none.
/// Empty items and duplicates are refused rather than ignored.
pub fn parse_owners(raw: &str) -> Result<Vec<String>, String> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let mut seen = BTreeSet::new();
    raw.split(',')
        .map(|id| {
            if id.is_empty() {
                return Err("empty Rust operation id".into());
            }
            if !seen.insert(id) {
                return Err(format!("duplicate Rust operation {id}"));
            }
            Ok(id.to_owned())
        })
        .collect()
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Endpoint {
    Browser,
    Phone { method: String, route: String },
    Mcp { path: String, tool: String },
}
#[derive(Debug)]
pub struct Adapter {
    pub policy: Policy,
    pub mode: Mode,
    pub owner: Owner,
}
/// Minimum human access. Device, automation and MCP adapters remain
/// separately scoped. Neither a transport nor a role proves identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Access {
    #[serde(rename = "signin")]
    SignIn,
    #[serde(rename = "self")]
    OwnProfile,
    #[serde(rename = "owner")]
    Owner,
}
impl Access {
    pub fn label(self) -> &'static str {
        match self {
            Self::SignIn => "signin",
            Self::OwnProfile => "self",
            Self::Owner => "owner",
        }
    }
}
pub struct Catalog {
    access: BTreeMap<String, Access>,
    rows: BTreeMap<Endpoint, BTreeMap<String, Adapter>>,
    modes: BTreeMap<String, Mode>,
}
impl Catalog {
    pub fn load() -> Result<Self, String> {
        Self::with_roles(include_str!("../catalog/roles.json"))
    }
    fn with_roles(roles: &str) -> Result<Self, String> {
        let rows: Vec<(String, Access)> = serde_json::from_str(roles).map_err(|e| e.to_string())?;
        let mut access = BTreeMap::new();
        for (id, role) in rows {
            if access.insert(id.clone(), role).is_some() {
                return Err(format!("duplicate permission {id}"));
            }
        }
        let mut catalog = Self {
            access,
            rows: BTreeMap::new(),
            modes: BTreeMap::new(),
        };
        let browser: Vec<(String, String, String, String, Mode)> =
            serde_json::from_str(include_str!("../catalog/browser.json"))
                .map_err(|e| e.to_string())?;
        let mut handlers = BTreeSet::new();
        for (id, module, function, builder, mode) in browser {
            if !handlers.insert((module, function)) {
                return Err(format!("duplicate browser function {id}"));
            }
            let policy = match (builder.as_str(), id.as_str(), mode) {
                ("readFn", "shell.login_shell" | "identity.session", Mode::Read)
                | (
                    "publicFn",
                    "identity.login" | "identity.logout" | "identity.setup",
                    Mode::Write,
                ) => Policy::SignIn,
                ("readFn", _, Mode::Read) => Policy::Session,
                ("adminFn", _, _) => Policy::Admin,
                _ => return Err(format!("invalid browser policy {id}")),
            };
            catalog.add(Endpoint::Browser, &id, mode, policy)?;
        }
        let phone: Vec<(String, String, String, Mode)> =
            serde_json::from_str(include_str!("../catalog/phone.json"))
                .map_err(|e| e.to_string())?;
        for (method, route, targets, mode) in phone {
            let policy = match (method.as_str(), mode) {
                ("GET", Mode::Read) => Policy::DeviceRead,
                ("POST", Mode::Write) => Policy::DeviceWrite,
                _ => return Err(format!("invalid phone policy {route}")),
            };
            let endpoint = Endpoint::Phone { method, route };
            if catalog.rows.contains_key(&endpoint) {
                return Err("duplicate phone route".into());
            }
            for id in targets.split(" / ") {
                catalog.add(endpoint.clone(), id, mode, policy)?;
            }
        }
        let tools: Vec<(String, String, String, Mode)> =
            serde_json::from_str(include_str!("../catalog/mcp.json")).map_err(|e| e.to_string())?;
        for (path, tool, id, mode) in tools {
            if !matches!(path.as_str(), "/mcp" | "/mcp/league" | "/mcp/aoe") {
                return Err("unknown MCP endpoint".into());
            }
            let policy = match mode {
                Mode::Read => Policy::TokenRead,
                Mode::Write => Policy::TokenWrite,
            };
            let endpoint = Endpoint::Mcp { path, tool };
            if catalog.rows.contains_key(&endpoint) {
                return Err("duplicate MCP tool".into());
            }
            catalog.add(endpoint, &id, mode, policy)?;
        }
        if catalog.access.keys().ne(catalog.modes.keys()) {
            return Err("operation permissions incomplete".into());
        }
        Ok(catalog)
    }
    fn add(
        &mut self,
        endpoint: Endpoint,
        id: &str,
        mode: Mode,
        policy: Policy,
    ) -> Result<(), String> {
        if !id.starts_with(|c: char| c.is_ascii_lowercase())
            || !id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.".contains(&c))
        {
            return Err(format!("invalid operation {id}"));
        }
        if *self.modes.entry(id.into()).or_insert(mode) != mode {
            return Err(format!("conflicting modes {id}"));
        }
        let access = self
            .access
            .get(id)
            .ok_or_else(|| format!("missing role {id}"))?;
        if !matches!(
            (access, policy, id),
            (Access::SignIn, Policy::SignIn, _)
                | (
                    Access::OwnProfile,
                    Policy::Session,
                    "profile.account" | "profile.profile"
                )
                | (
                    Access::Owner,
                    Policy::Session
                        | Policy::Admin
                        | Policy::DeviceRead
                        | Policy::DeviceWrite
                        | Policy::TokenRead
                        | Policy::TokenWrite,
                    _
                )
        ) {
            return Err(format!("incompatible role {id}"));
        }
        let row = Adapter {
            policy,
            mode,
            owner: Owner::Legacy,
        };
        if self
            .rows
            .entry(endpoint)
            .or_default()
            .insert(id.into(), row)
            .is_some()
        {
            return Err(format!("duplicate operation {id}"));
        }
        Ok(())
    }
    /// Moves the browser channels of `ids` to Rust. Fails closed: an id the
    /// catalog does not route to the browser, a sign-in door, or one with no
    /// handler refuses the whole list, and nothing is reassigned.
    pub fn assign_rust(
        &mut self,
        ids: &[String],
        has_handler: impl Fn(&str) -> bool,
    ) -> Result<(), String> {
        let browser = self
            .rows
            .get(&Endpoint::Browser)
            .ok_or("no browser operations")?;
        for id in ids {
            let adapter = browser
                .get(id)
                .ok_or_else(|| format!("unknown browser operation {id}"))?;
            if adapter.policy == Policy::SignIn {
                return Err(format!("sign-in operation {id} stays legacy"));
            }
            if !has_handler(id) {
                return Err(format!("no Rust handler for {id}"));
            }
        }
        let browser = self.rows.get_mut(&Endpoint::Browser).unwrap();
        for id in ids {
            browser.get_mut(id).unwrap().owner = Owner::Rust;
        }
        Ok(())
    }
    pub fn lookup(&self, endpoint: &Endpoint, id: &str) -> Option<&Adapter> {
        self.rows.get(endpoint)?.get(id)
    }
    pub fn access(&self, id: &str) -> Option<Access> {
        self.access.get(id).copied()
    }
    pub fn operation_count(&self) -> usize {
        self.modes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn permissions_are_complete_and_closed() {
        let raw = include_str!("../catalog/roles.json");
        assert!(Catalog::with_roles("[]").is_err());
        for invalid in [
            raw.replace("apps.list", "other"),
            raw.replace("apps.list", "apps.get"),
            raw.replace("owner", "self"),
            raw.replace("owner", "guest"),
        ] {
            assert!(Catalog::with_roles(&invalid).is_err());
        }
    }
    #[test]
    fn adapters_are_scoped_to_their_entry_point() {
        let catalog = Catalog::load().unwrap();
        assert_eq!(catalog.operation_count(), 170);
        assert_eq!(catalog.rows.len(), 1 + 23 + 49);
        assert_eq!(catalog.rows[&Endpoint::Browser].len(), 148);
        let reveal = catalog
            .lookup(&Endpoint::Browser, "apps.variable_reveal")
            .unwrap();
        assert_eq!((reveal.mode, reveal.policy), (Mode::Read, Policy::Admin));
        assert!(catalog.lookup(&Endpoint::Browser, "aoe.screen").is_none());
        let phone = Endpoint::Phone {
            method: "POST".into(),
            route: "/api/v1/updates/run".into(),
        };
        assert_eq!(
            catalog.lookup(&phone, "image.update").unwrap().policy,
            Policy::DeviceWrite
        );
        assert!(catalog.lookup(&phone, "apply").is_none());
        let mcp = Endpoint::Mcp {
            path: "/mcp/league".into(),
            tool: "aoe.name".into(),
        };
        assert!(catalog.lookup(&mcp, "aoe.name").is_none());
        for table in catalog.rows.values() {
            for adapter in table.values() {
                assert_eq!(adapter.owner, Owner::Legacy);
            }
        }
    }
    #[test]
    fn owner_list_parses_strictly() {
        assert_eq!(parse_owners("").unwrap(), Vec::<String>::new());
        assert_eq!(
            parse_owners("settings.timezones,apps.list").unwrap(),
            ["settings.timezones", "apps.list"]
        );
        for bad in [",", "a,", ",a", "a,,b", "a,a"] {
            assert!(parse_owners(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn rust_ownership_fails_closed() {
        let handled = |id: &str| id == "settings.timezones" || id == "identity.login";
        let ids = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for (list, error) in [
            (&["absent"][..], "unknown browser operation absent"),
            (&["aoe.screen"], "unknown browser operation aoe.screen"),
            (&["apps.list"], "no Rust handler for apps.list"),
            (
                &["identity.login"],
                "sign-in operation identity.login stays legacy",
            ),
            (
                &["settings.timezones", "apps.list"],
                "no Rust handler for apps.list",
            ),
        ] {
            let mut catalog = Catalog::load().unwrap();
            assert_eq!(catalog.assign_rust(&ids(list), handled).unwrap_err(), error);
            let timezones = catalog
                .lookup(&Endpoint::Browser, "settings.timezones")
                .unwrap();
            assert_eq!(timezones.owner, Owner::Legacy, "partial assignment");
        }
        let mut catalog = Catalog::load().unwrap();
        catalog
            .assign_rust(&ids(&["settings.timezones"]), handled)
            .unwrap();
        for (endpoint, table) in &catalog.rows {
            for (id, adapter) in table {
                let rust = *endpoint == Endpoint::Browser && id == "settings.timezones";
                assert_eq!(adapter.owner == Owner::Rust, rust, "{id}");
            }
        }
        let exported: Vec<String> = serde_json::from_str(RUST_HANDLERS).unwrap();
        let mut catalog = Catalog::load().unwrap();
        catalog.assign_rust(&exported, |_| true).unwrap();
    }
}
