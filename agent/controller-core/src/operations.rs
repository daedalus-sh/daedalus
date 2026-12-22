//! The operation catalog: every operation, the doors it is reached by, its
//! mode and who may call it. It proves nothing about a caller's identity.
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
    /// The browser's operations, by id.
    pub fn browser(&self) -> impl Iterator<Item = (&str, &Adapter)> {
        self.rows
            .get(&Endpoint::Browser)
            .into_iter()
            .flatten()
            .map(|(id, a)| (id.as_str(), a))
    }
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
                // The sign-in page's shell. The legacy sign-in's four
                // (identity.*) went in 6.4.5, with every publicFn.
                ("readFn", "shell.login_shell", Mode::Read) => Policy::SignIn,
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
        let row = Adapter { policy, mode };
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
    /// The endpoint and adapter of the MCP tool `tool` (tool names are unique
    /// across the three endpoints).
    pub fn mcp_tool(&self, tool: &str) -> Option<(Endpoint, &Adapter)> {
        self.rows.iter().find_map(|(endpoint, row)| match endpoint {
            Endpoint::Mcp { tool: t, .. } if t == tool => {
                row.values().next().map(|a| (endpoint.clone(), a))
            }
            _ => None,
        })
    }
    /// Only phone routes have device scopes. Keep the operation id with its
    /// method and route when the owner reviews the assignment.
    pub fn phone_operations(&self) -> impl Iterator<Item = (&Endpoint, &str)> {
        self.rows
            .iter()
            .filter(|(endpoint, _)| matches!(endpoint, Endpoint::Phone { .. }))
            .flat_map(|(endpoint, rows)| rows.keys().map(move |id| (endpoint, id.as_str())))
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
        assert_eq!(catalog.operation_count(), 178);
        assert_eq!(catalog.rows.len(), 1 + 23 + 49);
        assert_eq!(catalog.rows[&Endpoint::Browser].len(), 156);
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
    }
}
