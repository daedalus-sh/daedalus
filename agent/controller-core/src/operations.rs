//! Only the migration bridge may translate a selected legacy adapter into
//! an invocation. Routing metadata is never proof of caller identity.
use serde::{Deserialize, Serialize};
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
/// first granted by Node (authorize-only), then run by the controller; a
/// `Compare` one is served by Node as before, and the controller runs its
/// handler on the same input afterwards and logs whether the replies match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Legacy,
    Rust,
    Compare,
}
/// The operation ids that have a Rust handler. The host's
/// `site/dispatch.json` is checked against this file at evaluation time,
/// and the controller checks its registry matches it.
pub const RUST_HANDLERS: &str = include_str!("../catalog/rust-handlers.json");
/// The tab inputs that may run at `both`: each has a comparison in the
/// controller (`src/service/web/daily/compare.rs`, which a test holds equal
/// to this file), and the evaluation checks `site/dispatch.json` against it.
pub const COMPARED_INPUTS: &str = include_str!("../catalog/compared-inputs.json");
/// The writes that may run at `both`: each only plans beside the app's write
/// and performs nothing (`src/service/web/deploy/writes.rs` `WRITES`, which a
/// test holds equal to this file). Every other write is refused at `both`.
pub const PLANNED_WRITES: &str = include_str!("../catalog/planned-writes.json");
/// The phone routes' operations the controller can serve, as their dispatch
/// rows `phone.<operation>` (`src/service/web/phone.rs` `HANDLED`, which a
/// test holds equal to this file); the evaluation checks the table against it.
pub const RUST_PHONE: &str = include_str!("../catalog/rust-phone.json");
/// The browser operations whose app handler is gone (the removal waves
/// 6.1.6, 6.5.6 and 6.8.6): only the controller serves them. An id here that
/// a host's `site/dispatch.json` leaves out is `rust`, not `node`, and
/// `node` or `both` is refused (`nix/stacks/daedalus/dispatch.nix` refuses
/// them at evaluation too). Each has a Rust handler (a test holds this file
/// inside `rust-handlers.json`).
pub const RUST_BROWSER: &str = include_str!("../catalog/rust-browser.json");
/// The module tabs the controller answers (`tab.read`). The app serves none
/// (6.10.1), so a row `tab.read.<module>.<tab>` a host's file still names
/// may only be `rust`, and must be one of these or a tab the host declares.
pub const RUST_TABS: &str = include_str!("../catalog/rust-tabs.json");
/// Whether the controller answers the board of `module.tab`.
pub fn rust_tab(key: &str) -> bool {
    serde_json::from_str::<Vec<String>>(RUST_TABS).is_ok_and(|ids| ids.iter().any(|i| i == key))
        || host_tab(key)
}
/// Whether this host's own modules declare the board of `module.tab` as
/// data (`fleet.daedalus.calls.<module>.tabs`, rendered into the file
/// `DAEDALUS_CONTROLLER_PAGE_DATA` names: `{ "<host module>": { "<module>.<tab>":
/// … } }`), which the controller evaluates in place of a `.data.ts` (the
/// agent's `boards/declared.rs`). A tab only a host draws answers so.
pub fn host_tab(key: &str) -> bool {
    use std::sync::OnceLock;
    static DECLARED: OnceLock<Vec<String>> = OnceLock::new();
    DECLARED
        .get_or_init(|| {
            std::env::var_os("DAEDALUS_CONTROLLER_PAGE_DATA")
                .and_then(|path| std::fs::read(path).ok())
                .and_then(|bytes| declared_tabs(&bytes))
                .unwrap_or_default()
        })
        .iter()
        .any(|k| k == key)
}
/// The tab keys a page-data file declares.
pub fn declared_tabs(bytes: &[u8]) -> Option<Vec<String>> {
    let by_module: BTreeMap<String, BTreeMap<String, serde_json::Value>> =
        serde_json::from_slice(bytes).ok()?;
    Some(
        by_module
            .into_values()
            .flat_map(|tabs| tabs.into_keys())
            .collect(),
    )
}
/// The one sign-in operation the controller may serve (wave 6.4.5): the
/// login page's palette and the site's identity, which hold nothing a
/// visitor may not see. Every other sign-in door stays the app's until it is
/// removed. Whether a host may move it is the host's to say: the controller
/// has a handler for it only with the legacy panel sign-in off
/// (`DAEDALUS_WEB_SIGNIN=only`), and `nix/stacks/daedalus/dispatch.nix`
/// refuses it otherwise.
pub fn rust_sign_in(id: &str) -> bool {
    id == "shell.login_shell"
}
/// Whether `id` is a browser operation only the controller serves.
pub fn rust_only(id: &str) -> bool {
    serde_json::from_str::<Vec<String>>(RUST_BROWSER).is_ok_and(|ids| ids.iter().any(|i| i == id))
}
/// Who serves `id` when the host's table leaves it out: the app, except an
/// operation whose app handler is gone.
pub fn default_dispatch(id: &str) -> Dispatch {
    if rust_only(id) {
        Dispatch::Rust
    } else {
        Dispatch::Node
    }
}
/// Whether `id` is a write that only plans beside the app's, so may run at
/// `both`.
pub fn planned_write(id: &str) -> bool {
    serde_json::from_str::<Vec<String>>(PLANNED_WRITES).is_ok_and(|ids| ids.iter().any(|i| i == id))
}
/// Whether `id` is a tab input with a comparison path.
pub fn compared_input(id: &str) -> bool {
    serde_json::from_str::<Vec<String>>(COMPARED_INPUTS)
        .is_ok_and(|ids| ids.iter().any(|i| i == id))
}
/// One entry of the host's `site/dispatch.json`: who serves the operation
/// while it moves to Rust (Phase 6, until 6.10.1).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Dispatch {
    /// The app serves it.
    Node,
    /// The app serves it; Rust runs beside it and the two are compared.
    Both,
    /// Rust serves it, the app still authorizing each request.
    Rust,
}
/// The applied table, operation id → owner.
pub type DispatchTable = BTreeMap<String, Dispatch>;
/// Parses `DAEDALUS_DISPATCH`: the applied `site/dispatch.json` operations
/// as one JSON object. Unset (empty) is the empty table. A duplicate id, an
/// unknown value or a malformed id is refused rather than ignored.
pub fn parse_dispatch(raw: &str) -> Result<DispatchTable, String> {
    if raw.is_empty() {
        return Ok(DispatchTable::new());
    }
    let Table(table) = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    for id in table.keys() {
        if !valid_dispatch_id(id) {
            return Err(format!("invalid operation id {id}"));
        }
    }
    Ok(table)
}
/// An operation id (`apply`, `area.function`) or a tab input
/// (`area.name.source`): dot-separated lowercase segments.
fn valid_dispatch_id(id: &str) -> bool {
    id.split('.').all(|part| {
        part.starts_with(|c: char| c.is_ascii_lowercase())
            && part
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_-".contains(&c))
    })
}
/// A JSON object whose keys must be unique (serde keeps the last).
struct Table(DispatchTable);
impl<'de> Deserialize<'de> for Table {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visit;
        impl<'de> serde::de::Visitor<'de> for Visit {
            type Value = Table;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object of operation id to node, both or rust")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Table, A::Error> {
                let mut table = DispatchTable::new();
                while let Some((id, owner)) = map.next_entry::<String, Dispatch>()? {
                    if table.contains_key(&id) {
                        return Err(serde::de::Error::custom(format!(
                            "duplicate operation {id}"
                        )));
                    }
                    table.insert(id, owner);
                }
                Ok(Table(table))
            }
        }
        d.deserialize_map(Visit)
    }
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
        // An operation whose app handler is gone is the controller's from
        // the start: a table that leaves it out does not hand it back.
        let only: Vec<String> = serde_json::from_str(RUST_BROWSER).map_err(|e| e.to_string())?;
        let browser = catalog
            .rows
            .get_mut(&Endpoint::Browser)
            .ok_or("no browser operations")?;
        for id in only {
            let row = browser
                .get_mut(&id)
                .ok_or_else(|| format!("rust-only {id} is not a browser operation"))?;
            if row.policy == Policy::SignIn {
                return Err(format!("sign-in operation {id} cannot be rust-only"));
            }
            row.owner = Owner::Rust;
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
    /// Applies the dispatch table to the browser channels, and each
    /// `mcp.<tool>` row to that MCP tool. Fails closed: a
    /// sign-in door, an operation or tool with no handler, an MCP tool or an
    /// operation whose app handler is gone (catalog/rust-browser.json) at
    /// anything but `rust`, a write at `both` or a
    /// tab input at `both` with no comparison path refuses the whole
    /// table, and nothing is reassigned. An id that is not a browser
    /// operation is a tab input: the controller fills it through its query
    /// socket, which the host wires from the same table, so it is not routed
    /// here.
    pub fn assign(
        &mut self,
        table: &DispatchTable,
        has_handler: impl Fn(&str) -> bool,
    ) -> Result<(), String> {
        let browser = self
            .rows
            .get(&Endpoint::Browser)
            .ok_or("no browser operations")?;
        let mut owners = Vec::new();
        let mut tools = Vec::new();
        let mut phones = Vec::new();
        for (id, dispatch) in table {
            // One module tab's row, from when each moved on its own.
            if let Some(key) = id.strip_prefix("tab.read.") {
                if *dispatch != Dispatch::Rust {
                    return Err(format!("{id}: the app no longer serves this operation"));
                }
                if !rust_tab(key) {
                    return Err(format!("no Rust handler for {id}"));
                }
                continue;
            }
            if let Some(operation) = id.strip_prefix("phone.") {
                let endpoints = self.phone_routes(operation);
                if endpoints.is_empty() {
                    return Err(format!("unknown phone operation {operation}"));
                }
                let owner = match dispatch {
                    Dispatch::Node => continue,
                    Dispatch::Rust => Owner::Rust,
                    Dispatch::Both => Owner::Compare,
                };
                if !has_handler(id) {
                    return Err(format!("no Rust handler for {id}"));
                }
                if owner == Owner::Compare
                    && endpoints
                        .iter()
                        .any(|e| self.rows[e][operation].mode != Mode::Read)
                {
                    return Err(format!("write {id} cannot run beside the app"));
                }
                phones.extend(endpoints.into_iter().map(|e| (e, operation, owner)));
                continue;
            }
            if let Some(tool) = id.strip_prefix("mcp.") {
                let (endpoint, _) = self
                    .mcp_tool(tool)
                    .ok_or_else(|| format!("unknown MCP tool {tool}"))?;
                // The app serves no MCP (6.9.5): `rust` is the only owner.
                if *dispatch != Dispatch::Rust {
                    return Err(format!("{id}: the app no longer serves MCP"));
                }
                if !has_handler(id) {
                    return Err(format!("no Rust handler for {id}"));
                }
                tools.push((endpoint, Owner::Rust));
                continue;
            }
            let Some(adapter) = browser.get(id) else {
                if *dispatch == Dispatch::Both && !compared_input(id) {
                    return Err(format!("no comparison path for input {id}"));
                }
                continue;
            };
            if rust_only(id) && *dispatch != Dispatch::Rust {
                return Err(format!("{id}: the app no longer serves this operation"));
            }
            let owner = match dispatch {
                Dispatch::Node => continue,
                Dispatch::Rust => Owner::Rust,
                Dispatch::Both => Owner::Compare,
            };
            if adapter.policy == Policy::SignIn && !rust_sign_in(id) {
                return Err(format!("sign-in operation {id} stays legacy"));
            }
            // Never beside the app: under `only` the app is not asked.
            if adapter.policy == Policy::SignIn && owner != Owner::Rust {
                return Err(format!("sign-in operation {id} moves only to rust"));
            }
            if !has_handler(id) {
                return Err(format!("no Rust handler for {id}"));
            }
            if owner == Owner::Compare && adapter.mode != Mode::Read && !planned_write(id) {
                return Err(format!("write {id} cannot run beside the app"));
            }
            owners.push((id, owner));
        }
        let browser = self.rows.get_mut(&Endpoint::Browser).unwrap();
        for (id, owner) in owners {
            browser.get_mut(id).unwrap().owner = owner;
        }
        for (endpoint, owner) in tools {
            for adapter in self.rows.get_mut(&endpoint).unwrap().values_mut() {
                adapter.owner = owner;
            }
        }
        for (endpoint, operation, owner) in phones {
            self.rows
                .get_mut(&endpoint)
                .unwrap()
                .get_mut(operation)
                .unwrap()
                .owner = owner;
        }
        Ok(())
    }
    /// The phone routes that run `operation` (one per operation today; its
    /// dispatch row is `phone.<operation>`, apart from the browser operation
    /// and the MCP tool of the same name, because each door answers in its
    /// own shape and moves on its own).
    pub fn phone_routes(&self, operation: &str) -> Vec<Endpoint> {
        self.rows
            .iter()
            .filter(|(e, rows)| matches!(e, Endpoint::Phone { .. }) && rows.contains_key(operation))
            .map(|(e, _)| e.clone())
            .collect()
    }
    /// Who serves `operation` on the phone route `method route`; None when
    /// the route does not run it.
    pub fn phone_owner(&self, method: &str, route: &str, operation: &str) -> Option<Owner> {
        let endpoint = Endpoint::Phone {
            method: method.into(),
            route: route.into(),
        };
        self.lookup(&endpoint, operation).map(|a| a.owner)
    }
    /// The endpoint and adapter of the MCP tool `tool` (tool names are unique
    /// across the three endpoints). Its dispatch row is `mcp.<tool>`, apart
    /// from the browser operation of the same name, because a tool answers
    /// in its own shape.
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
    fn a_module_tabs_row_is_only_ever_rust() {
        let tab = |raw: &str| {
            let mut catalog = Catalog::load().unwrap();
            catalog
                .assign(&parse_dispatch(raw).unwrap(), |_| true)
                .map(|()| catalog)
        };
        for raw in ["{}", r#"{"tab.read.system.updates":"rust"}"#] {
            let catalog = tab(raw).unwrap();
            let row = catalog.lookup(&Endpoint::Browser, "tab.read").unwrap();
            assert_eq!(row.owner, Owner::Rust);
        }
        for (raw, error) in [
            (r#"{"tab.read.system.nothing":"rust"}"#, "no Rust handler"),
            (r#"{"tab.read.system.updates":"node"}"#, "no longer serves"),
            (r#"{"tab.read.system.updates":"both"}"#, "no longer serves"),
            (r#"{"tab.read":"node"}"#, "no longer serves"),
        ] {
            let e = tab(raw).err().unwrap_or_default();
            assert!(e.contains(error), "{raw}: {e}");
        }
    }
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
        assert_eq!(catalog.operation_count(), 185);
        assert_eq!(catalog.rows.len(), 1 + 23 + 49);
        assert_eq!(catalog.rows[&Endpoint::Browser].len(), 163);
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
        // Before any table: the app's, but an operation whose app handler
        // is gone, which is the controller's.
        for (endpoint, table) in &catalog.rows {
            for (id, adapter) in table {
                let expected = if *endpoint == Endpoint::Browser && rust_only(id) {
                    Owner::Rust
                } else {
                    Owner::Legacy
                };
                assert_eq!(adapter.owner, expected, "{id}");
            }
        }
    }
    /// An operation whose app handler is gone (catalog/rust-browser.json) is
    /// `rust` when the table leaves it out, and refused at `node` or `both`;
    /// each has a Rust handler and none is a sign-in door.
    #[test]
    fn a_rust_only_operation_defaults_to_rust() {
        let only: Vec<String> = serde_json::from_str(RUST_BROWSER).unwrap();
        let handled: Vec<String> = serde_json::from_str(RUST_HANDLERS).unwrap();
        assert!(only.len() >= 88);
        let mut sorted = only.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted, only, "rust-browser.json is sorted and unique");
        let catalog = Catalog::load().unwrap();
        for id in &only {
            assert!(handled.contains(id), "{id} has no Rust handler");
            let row = catalog.lookup(&Endpoint::Browser, id).unwrap();
            assert_ne!(row.policy, Policy::SignIn, "{id}");
            assert_eq!(row.owner, Owner::Rust, "{id}");
            assert_eq!(default_dispatch(id), Dispatch::Rust);
        }
        assert!(!rust_only("shell.login_shell") && !rust_only("roles.list"));
        assert_eq!(default_dispatch("roles.list"), Dispatch::Node);
        // The example host's table: one row, and the rest by default.
        let mut catalog = Catalog::load().unwrap();
        catalog
            .assign(
                &parse_dispatch(r#"{"settings.timezones":"rust"}"#).unwrap(),
                |id| handled.iter().any(|h| h == id),
            )
            .unwrap();
        for id in ["settings.timezones", "apply", "site.get", "apps.list"] {
            let row = catalog.lookup(&Endpoint::Browser, id).unwrap();
            assert_eq!(row.owner, Owner::Rust, "{id}");
        }
        let roles = catalog.lookup(&Endpoint::Browser, "roles.list").unwrap();
        assert_eq!(roles.owner, Owner::Legacy);
        // The empty table hands none of them back.
        let mut catalog = Catalog::load().unwrap();
        catalog
            .assign(&parse_dispatch("").unwrap(), |_| false)
            .unwrap();
        assert_eq!(
            catalog.lookup(&Endpoint::Browser, "apply").unwrap().owner,
            Owner::Rust
        );
        for raw in [
            r#"{"apply":"node"}"#,
            r#"{"site.get":"both"}"#,
            r#"{"settings.timezones":"node"}"#,
        ] {
            let mut catalog = Catalog::load().unwrap();
            let error = catalog
                .assign(&parse_dispatch(raw).unwrap(), |_| true)
                .unwrap_err();
            assert!(
                error.ends_with(": the app no longer serves this operation"),
                "{raw}: {error}"
            );
        }
    }
    #[test]
    fn dispatch_parses_strictly() {
        assert!(parse_dispatch("").unwrap().is_empty());
        let table =
            parse_dispatch(r#"{"settings.timezones":"both","ai.hermes-agent.metrics":"rust"}"#)
                .unwrap();
        assert_eq!(table["settings.timezones"], Dispatch::Both);
        assert_eq!(table["ai.hermes-agent.metrics"], Dispatch::Rust);
        for bad in [
            "settings.timezones",
            "[]",
            r#"{"a.b":"later"}"#,
            r#"{"a.b":"rust","a.b":"node"}"#,
            r#"{"":"rust"}"#,
            r#"{"A.b":"rust"}"#,
            r#"{"a..b":"rust"}"#,
            r#"{"a.b":"rust"} x"#,
        ] {
            assert!(parse_dispatch(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn a_compared_input_may_run_beside_the_app() {
        let ids: Vec<String> = serde_json::from_str(COMPARED_INPUTS).unwrap();
        assert!(!ids.is_empty());
        for id in &ids {
            let table = parse_dispatch(&format!(r#"{{"{id}":"both"}}"#)).unwrap();
            let mut catalog = Catalog::load().unwrap();
            assert!(catalog.lookup(&Endpoint::Browser, id).is_none(), "{id}");
            catalog.assign(&table, |_| false).unwrap();
        }
        assert!(!compared_input("system.memory.metrics"));
    }
    #[test]
    fn an_mcp_tool_moves_by_its_own_row() {
        let handled = |id: &str| matches!(id, "mcp.aoe.history" | "mcp.aoe.name");
        let table = |raw: &str| parse_dispatch(raw).unwrap();
        for (raw, error) in [
            (
                r#"{"mcp.aoe.now":"rust"}"#,
                "no Rust handler for mcp.aoe.now",
            ),
            (
                r#"{"mcp.aoe.name":"both"}"#,
                "mcp.aoe.name: the app no longer serves MCP",
            ),
            (
                r#"{"mcp.aoe.history":"node"}"#,
                "mcp.aoe.history: the app no longer serves MCP",
            ),
            (r#"{"mcp.no.such":"rust"}"#, "unknown MCP tool no.such"),
        ] {
            let mut catalog = Catalog::load().unwrap();
            assert_eq!(catalog.assign(&table(raw), handled).unwrap_err(), error);
        }
        let mut catalog = Catalog::load().unwrap();
        catalog
            .assign(
                &table(r#"{"mcp.aoe.history":"rust","mcp.aoe.name":"rust"}"#),
                handled,
            )
            .unwrap();
        let (endpoint, history) = catalog.mcp_tool("aoe.history").unwrap();
        assert_eq!(
            endpoint,
            Endpoint::Mcp {
                path: "/mcp/aoe".into(),
                tool: "aoe.history".into()
            }
        );
        assert_eq!(history.owner, Owner::Rust);
        assert_eq!(catalog.mcp_tool("aoe.name").unwrap().1.owner, Owner::Rust);
        // The browser operation of the same name keeps its own owner.
        assert_eq!(
            catalog
                .lookup(&Endpoint::Browser, "aoe.history")
                .unwrap()
                .owner,
            Owner::Legacy
        );
    }
    #[test]
    fn a_phone_route_moves_by_its_operation_s_row() {
        let handled = |id: &str| matches!(id, "phone.alerts.recent" | "phone.machine.command");
        let table = |raw: &str| parse_dispatch(raw).unwrap();
        for (raw, error) in [
            (
                r#"{"phone.overview":"rust"}"#,
                "no Rust handler for phone.overview",
            ),
            (
                r#"{"phone.machine.command":"both"}"#,
                "write phone.machine.command cannot run beside the app",
            ),
            (
                r#"{"phone.no.such":"rust"}"#,
                "unknown phone operation no.such",
            ),
        ] {
            let mut catalog = Catalog::load().unwrap();
            assert_eq!(catalog.assign(&table(raw), handled).unwrap_err(), error);
        }
        let mut catalog = Catalog::load().unwrap();
        catalog
            .assign(
                &table(r#"{"phone.alerts.recent":"both","phone.machine.command":"rust"}"#),
                handled,
            )
            .unwrap();
        assert_eq!(
            catalog.phone_owner("GET", "/api/v1/alerts", "alerts.recent"),
            Some(Owner::Compare)
        );
        assert_eq!(
            catalog.phone_owner("POST", "/api/v1/machines/:id/command", "machine.command"),
            Some(Owner::Rust)
        );
        assert_eq!(
            catalog.phone_owner("GET", "/api/v1/alerts", "apps.list"),
            None
        );
        // The browser operation and the MCP tool of the same name keep theirs:
        // a phone row grants nothing on another door.
        assert_eq!(
            catalog
                .lookup(&Endpoint::Browser, "machine.command")
                .unwrap()
                .owner,
            Owner::Legacy
        );
        assert_eq!(
            catalog.mcp_tool("alerts.recent").unwrap().1.owner,
            Owner::Legacy
        );
        // A multiplexed route moves one body variant at a time.
        let mut catalog = Catalog::load().unwrap();
        catalog
            .assign(&table(r#"{"phone.updates.queue_clear":"rust"}"#), |_| true)
            .unwrap();
        let queue = |op| catalog.phone_owner("POST", "/api/v1/updates/queue", op);
        assert_eq!(queue("updates.queue_clear"), Some(Owner::Rust));
        assert_eq!(queue("updates.queue_add"), Some(Owner::Legacy));
        // Every phone row the engine can serve names a phone operation.
        let rows: Vec<String> = serde_json::from_str(RUST_PHONE).unwrap();
        let loaded = Catalog::load().unwrap();
        for id in &rows {
            let op = id.strip_prefix("phone.").unwrap();
            assert_eq!(loaded.phone_routes(op).len(), 1, "{id}");
        }
    }
    /// A write that only plans (catalog/planned-writes.json) runs beside the
    /// app; the evaluation and this parse agree.
    #[test]
    fn a_planned_write_runs_beside_the_app() {
        let mut catalog = Catalog::load().unwrap();
        catalog
            .assign(
                &parse_dispatch(r#"{"modules.action_run":"both"}"#).unwrap(),
                |_| true,
            )
            .unwrap();
        let row = catalog
            .lookup(&Endpoint::Browser, "modules.action_run")
            .unwrap();
        assert_eq!(row.owner, Owner::Compare);
        assert!(planned_write("modules.action_run") && !planned_write("apply"));
    }
    #[test]
    fn dispatch_fails_closed() {
        let handled = |id: &str| {
            matches!(
                id,
                "roles.list"
                    | "identity.login"
                    | "identity.session"
                    | "machine.policy"
                    | "accounts.list"
            )
        };
        let table = |raw: &str| parse_dispatch(raw).unwrap();
        for (raw, error) in [
            (
                r#"{"catalog.list":"rust"}"#,
                "no Rust handler for catalog.list",
            ),
            (
                r#"{"identity.login":"both"}"#,
                "sign-in operation identity.login stays legacy",
            ),
            (
                r#"{"identity.session":"rust"}"#,
                "sign-in operation identity.session stays legacy",
            ),
            (
                r#"{"shell.login_shell":"rust"}"#,
                "no Rust handler for shell.login_shell",
            ),
            (
                r#"{"shell.login_shell":"both"}"#,
                "sign-in operation shell.login_shell moves only to rust",
            ),
            (
                r#"{"machine.policy":"both"}"#,
                "write machine.policy cannot run beside the app",
            ),
            (
                r#"{"system.memory.metrics":"both"}"#,
                "no comparison path for input system.memory.metrics",
            ),
            (
                r#"{"roles.list":"rust","catalog.list":"both"}"#,
                "no Rust handler for catalog.list",
            ),
        ] {
            let mut catalog = Catalog::load().unwrap();
            assert_eq!(catalog.assign(&table(raw), handled).unwrap_err(), error);
            let roles = catalog.lookup(&Endpoint::Browser, "roles.list").unwrap();
            assert_eq!(roles.owner, Owner::Legacy, "partial assignment");
        }
        // The login page's read is the one sign-in operation Rust may serve
        // (6.4.5), with a handler (the controller has one only under `only`).
        assert!(rust_sign_in("shell.login_shell") && !rust_sign_in("identity.session"));
        let mut catalog = Catalog::load().unwrap();
        catalog
            .assign(&table(r#"{"shell.login_shell":"rust"}"#), |id| {
                id == "shell.login_shell"
            })
            .unwrap();
        let row = catalog
            .lookup(&Endpoint::Browser, "shell.login_shell")
            .unwrap();
        assert_eq!((row.policy, row.owner), (Policy::SignIn, Owner::Rust));
        let mut catalog = Catalog::load().unwrap();
        catalog
            .assign(
                &table(
                    r#"{"roles.list":"rust","accounts.list":"both","machine.policy":"node","system.memory.metrics":"rust","system.disks.metrics":"node"}"#,
                ),
                handled,
            )
            .unwrap();
        for (endpoint, rows) in &catalog.rows {
            for (id, adapter) in rows {
                let expected = match (endpoint, id.as_str()) {
                    (Endpoint::Browser, "roles.list") => Owner::Rust,
                    (Endpoint::Browser, "accounts.list") => Owner::Compare,
                    (Endpoint::Browser, id) if rust_only(id) => Owner::Rust,
                    _ => Owner::Legacy,
                };
                assert_eq!(adapter.owner, expected, "{id}");
            }
        }
        let exported: Vec<String> = serde_json::from_str(RUST_HANDLERS).unwrap();
        // A write runs on one side only, never beside the app: it is
        // assignable to Rust, and refused at `both` unless it only plans.
        let loaded = Catalog::load().unwrap();
        let write = |id: &str| {
            loaded
                .lookup(&Endpoint::Browser, id)
                .is_some_and(|a| a.mode != Mode::Read && !planned_write(id))
        };
        assert!(exported.iter().any(|id| write(id)));
        for id in exported.iter().filter(|id| write(id)) {
            let raw = format!(r#"{{"{id}":"both"}}"#);
            let mut catalog = Catalog::load().unwrap();
            assert!(catalog.assign(&table(&raw), |_| true).is_err(), "{id}");
        }
        for owner in ["rust", "both"] {
            let raw = serde_json::to_string(
                &exported
                    .iter()
                    .filter(|id| {
                        owner == "rust" || !(write(id) || rust_only(id) || rust_sign_in(id))
                    })
                    .map(|id| (id.clone(), owner))
                    .collect::<BTreeMap<_, _>>(),
            )
            .unwrap();
            let mut catalog = Catalog::load().unwrap();
            catalog.assign(&table(&raw), |_| true).unwrap();
        }
    }
}
