//! `site/nodes.json` with core as its writer (wave 6.3.3).
//!
//! Node still decides: the `nodes` table in Postgres is the source of every
//! machine's policy until 6.3.4. On each policy change Node hands the
//! controller the table's rows as stored (`TableRow`, below), and this module
//! turns them into the file: it resolves each row the way Node's
//! `nodesForFile` does (approved, not a phone or tablet, the network label or
//! the hostname's slug, every node provider kind with its port and offer),
//! renders the bytes with `render::nodes`, and plans the commit against the
//! committed file's digest. The git half runs under the shared rebuild lock
//! in the root helper's `nodes-file` verb, which checks the base again.
//!
//! A committed file is never authority for enrollment or providers: it is
//! read for its digest (the base) and for the words of a change, and a file
//! that cannot be read is never replaced.
//!
//! Model assignments are each node's policy (the offer that serves an
//! alias). Since schema 2 (wave 6.6.6) the file also holds the bindings:
//! the record of which machine the operator assigned each alias to, with
//! its stored revision (`render::nodes::Binding`). Every write carries the
//! committed bindings; only `placement.assign` and `placement.withdraw`
//! change one (`Bind`), naming the revision they read. A schema 1 file is
//! migrated by the next write. An explicit alias that two offered
//! models claim is reported as a conflict and the file is still written:
//! the gateway sync decides routes, and the conflict is for the operator.
use crate::render::nodes::{self, preview, render, render_with, Binding, Bindings, Computer};
use serde::Serialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// The agent's own Lemonade port (agent `node::providers::LEMONADE_DEFAULT_PORT`,
/// held equal by a test there).
pub const LEMONADE_DEFAULT_PORT: u16 = 13305;

/// The provider kinds a node offers in the file, with the port each answers
/// on unless its policy names another (app `lib/providers/kinds.ts`
/// `NODE_PROVIDER_KINDS`, `DEFAULT_PORT`).
pub const NODE_PROVIDER_KINDS: &[(&str, u16)] = &[("lemonade", LEMONADE_DEFAULT_PORT)];

/// What a row stores, as Node or `psql` hands it over: `{id, state, os,
/// hostname, policy}`, where `policy` holds at least `name` and `providers`.
/// Other policy keys are ignored. Nothing else of the row (key, MAC, address)
/// is wanted or read.
pub type TableRow = Value;

/// A DNS label from a hostname, as app `lib/nodes-file.ts` `slugOf`:
/// lowercase, apostrophes dropped, every other run of characters outside
/// `[a-z0-9]` one hyphen, ends trimmed, at most 32 characters.
pub fn slug(hostname: &str) -> String {
    let lower = hostname.to_lowercase();
    let mut out = String::new();
    let mut gap = false;
    for c in lower.chars() {
        if c == '\'' || c == '\u{2019}' {
            continue;
        }
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if gap && !out.is_empty() {
                out.push('-');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    // A trailing run was never written: the ends are already trimmed.
    out.truncate(32);
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn light(os: &str) -> bool {
    matches!(os, "ios" | "ipados")
}

/// The table's rows as `nodesForFile` resolves them: the input of
/// `render::nodes::render`. None when a row is not the stored shape.
pub fn resolve(table: &Value) -> Option<Value> {
    let mut out = Vec::new();
    for row in table.as_array()? {
        let row = row.as_object()?;
        let state = row.get("state")?.as_str()?;
        let os = row.get("os")?.as_str()?;
        if state != "approved" || light(os) {
            continue;
        }
        let empty = Map::new();
        let policy = match row.get("policy") {
            None | Some(Value::Null) => &empty,
            Some(p) => p.as_object()?,
        };
        let name = match policy.get("name") {
            None | Some(Value::Null) => slug(row.get("hostname")?.as_str()?),
            Some(n) => n.as_str()?.to_string(),
        };
        let stored = match policy.get("providers") {
            None | Some(Value::Null) => &empty,
            Some(p) => p.as_object()?,
        };
        let mut providers = Map::new();
        for (kind, default) in NODE_PROVIDER_KINDS {
            let p = stored.get(*kind).filter(|v| !v.is_null());
            let field = |k: &str| p.and_then(|p| p.get(k)).filter(|v| !v.is_null());
            let port = field("port").cloned().unwrap_or(json!(default));
            let offer = field("offer").cloned().unwrap_or(json!(false));
            providers.insert((*kind).into(), json!({"port": port, "offer": offer}));
        }
        out.push(json!({
            "id": row.get("id")?.as_str()?,
            "name": name,
            "os": os,
            "providers": providers,
        }));
    }
    Some(Value::Array(out))
}

/// One model claimed under an alias.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, PartialOrd, Ord)]
pub struct Claim {
    pub node: String,
    pub kind: String,
    pub model: String,
}

/// An alias two or more offered models name explicitly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AliasConflict {
    pub alias: String,
    pub claims: Vec<Claim>,
}

/// Explicit aliases that do not name one model: only offered providers of
/// approved machines, only models whose policy does not withhold them.
/// Aliases the gateway derives from a model id are not known here.
pub fn alias_conflicts(table: &Value) -> Vec<AliasConflict> {
    let mut by_alias: BTreeMap<String, Vec<Claim>> = BTreeMap::new();
    for row in table.as_array().into_iter().flatten() {
        let (Some(id), Some("approved"), Some(os)) = (
            row["id"].as_str(),
            row["state"].as_str(),
            row["os"].as_str(),
        ) else {
            continue;
        };
        if light(os) {
            continue;
        }
        let Some(providers) = row["policy"]["providers"].as_object() else {
            continue;
        };
        for (kind, p) in providers {
            if p["offer"].as_bool() != Some(true) {
                continue;
            }
            for (model, m) in p["models"].as_object().into_iter().flatten() {
                let Some(alias) = m["alias"].as_str() else {
                    continue;
                };
                if m["offer"].as_bool() == Some(false) {
                    continue;
                }
                by_alias.entry(alias.into()).or_default().push(Claim {
                    node: id.into(),
                    kind: kind.clone(),
                    model: model.clone(),
                });
            }
        }
    }
    by_alias
        .into_iter()
        .filter_map(|(alias, mut claims)| {
            claims.sort();
            claims.dedup();
            (claims.len() > 1).then_some(AliasConflict { alias, claims })
        })
        .collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A base: the committed file's digest, or `absent`.
pub fn base_of(committed: Option<&[u8]>) -> String {
    committed.map_or_else(|| "absent".into(), sha256_hex)
}

/// Whether `s` is a base `base_of` could have made.
pub fn valid_base(s: &str) -> bool {
    s == "absent" || (s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// What to commit, before the lock: the bytes, their digest, the base they
/// replace and the words for the commit.
#[derive(Debug, Serialize)]
pub struct Plan {
    pub bytes: String,
    pub sha256: String,
    pub base: String,
    pub changed: bool,
    pub fields: Vec<String>,
    pub conflicts: Vec<AliasConflict>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The rows do not resolve or render (a name twice, a bad label).
    Invalid,
    /// The committed file cannot be understood: never replaced.
    Committed,
    /// The caller's base is not the committed file: read again.
    Stale,
    /// The binding is not at the revision the change was chosen from.
    BindingStale,
}

/// One binding to change in the same write: `alias` to `machine`'s `kind`
/// provider and `model` (machine None: a withdrawal), chosen from the
/// binding at `expected` (0: the alias had none). `floor` is the revision
/// the gateway's writer already follows, above `expected` only when an older
/// file was restored: the change is newer than both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bind {
    pub alias: String,
    pub expected: u64,
    pub floor: u64,
    pub machine: Option<String>,
    pub kind: String,
    pub model: String,
    pub also: Vec<Computer>,
    pub wake: bool,
    pub outside: Option<String>,
}

/// The bindings with `bind` applied: the alias's revision moves on
/// from the one it names. Err when that is not the alias's revision now.
pub fn bound(held: &Bindings, bind: &Bind) -> Result<Bindings, Refusal> {
    let now = held.get(&bind.alias).map_or(0, |b| b.revision);
    if now != bind.expected {
        return Err(Refusal::BindingStale);
    }
    let mut out = held.clone();
    if bind.machine.is_none() && now == 0 && bind.model.is_empty() {
        // Nothing to withdraw: the alias was never bound nor served.
        return Ok(out);
    }
    let revision = now.max(bind.floor).checked_add(1).ok_or(Refusal::Invalid)?;
    out.insert(
        bind.alias.clone(),
        Binding {
            machine: bind.machine.clone(),
            kind: bind.kind.clone(),
            model: bind.model.clone(),
            revision,
            also: bind.also.clone(),
            wake: bind.wake,
            outside: bind.outside.clone(),
        },
    );
    Ok(out)
}

/// Plan a write of the table's file over `committed` (None: confirmed
/// absent). `base` is what the caller read; the root verb checks it again
/// under the lock, so this is only the early answer. The committed file's
/// bindings are carried.
pub fn plan(table: &Value, committed: Option<&[u8]>, base: &str) -> Result<Plan, Refusal> {
    plan_bind(table, None, committed, base)
}

/// The same, changing one binding in the same commit (`placement.assign`,
/// `placement.withdraw`). The revision is checked against the committed
/// file read here; the base the root verb checks again under the lock
/// covers a write that lands in between.
pub fn plan_bind(
    table: &Value,
    bind: Option<&Bind>,
    committed: Option<&[u8]>,
    base: &str,
) -> Result<Plan, Refusal> {
    if !valid_base(base) {
        return Err(Refusal::Invalid);
    }
    let rows = resolve(table).ok_or(Refusal::Invalid)?;
    // The rows must render on their own: bad rows are the caller's error,
    // whatever the file holds.
    render(&rows).ok_or(Refusal::Invalid)?;
    let now = base_of(committed);
    if base != now {
        return Err(Refusal::Stale);
    }
    let held = match committed {
        None => Bindings::new(),
        Some(bytes) => nodes::bindings_of(bytes).ok_or(Refusal::Committed)?,
    };
    let held = match bind {
        None => held,
        Some(b) => {
            // Bound to a machine the rows do not hold: refused, never
            // carried into an unassigned binding.
            let known = |m: &str| {
                m == nodes::BOX
                    || rows
                        .as_array()
                        .is_some_and(|r| r.iter().any(|n| n["id"] == m))
            };
            let mut asked = b.machine.iter().chain(b.also.iter().map(|c| &c.machine));
            if asked.any(|m| !known(m)) {
                return Err(Refusal::Invalid);
            }
            bound(&held, b)?
        }
    };
    let bindings = nodes::carry(&held, &rows);
    let bytes = render_with(&rows, &bindings).ok_or(Refusal::Invalid)?;
    let p = nodes::preview_with(&rows, &bindings, committed).ok_or(Refusal::Committed)?;
    let bytes = String::from_utf8(bytes).map_err(|_| Refusal::Invalid)?;
    // `preview` calls an absent file and no machines unchanged (nix reads
    // no file as no nodes); there is then nothing to write either.
    let changed = committed != Some(bytes.as_bytes()) && p.changed;
    Ok(Plan {
        sha256: sha256_hex(bytes.as_bytes()),
        bytes,
        base: now,
        changed,
        fields: if changed { p.fields } else { vec![] },
        conflicts: alias_conflicts(table),
    })
}

/// How one machine compares, table against file.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum Machine {
    Same {
        id: String,
        name: String,
    },
    /// In the table, not in the file.
    Missing {
        id: String,
        name: String,
    },
    /// In the file, not approved in the table (or a phone or tablet).
    Extra {
        id: String,
        name: String,
    },
    Differs {
        id: String,
        name: String,
        fields: Vec<String>,
    },
}

impl Machine {
    pub fn same(&self) -> bool {
        matches!(self, Self::Same { .. })
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    /// The file's bytes are exactly what the table renders.
    pub bytes_equal: bool,
    pub machines: Vec<Machine>,
    pub conflicts: Vec<AliasConflict>,
}

impl Report {
    pub fn equal(&self) -> bool {
        self.bytes_equal && self.machines.iter().all(Machine::same)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum CompareError {
    /// The table's rows do not resolve or render.
    Table,
    /// The file cannot be read as a schema 1 or 2 nodes document.
    File,
}

type Entry = (String, String, BTreeMap<String, u64>);

fn entries(doc: &Value) -> Option<BTreeMap<String, Entry>> {
    let mut out = BTreeMap::new();
    for n in doc.get("nodes")?.as_array()? {
        let mut providers = BTreeMap::new();
        if let Some(p) = n.get("providers") {
            for (kind, v) in p.as_object()? {
                providers.insert(kind.clone(), v.get("port")?.as_u64()?);
            }
        }
        let id = n.get("id")?.as_str()?.to_string();
        let e = (
            n.get("name")?.as_str()?.to_string(),
            n.get("os")?.as_str()?.to_string(),
            providers,
        );
        if out.insert(id, e).is_some() {
            return None;
        }
    }
    Some(out)
}

/// The committed file against the table, machine by machine. Read-only:
/// the proof before 6.3.3 and the check after every policy write.
pub fn compare_table(table: &Value, file: Option<&[u8]>) -> Result<Report, CompareError> {
    let rows = resolve(table).ok_or(CompareError::Table)?;
    let held = file.and_then(nodes::bindings_of).unwrap_or_default();
    let bytes = render_with(&rows, &nodes::carry(&held, &rows)).ok_or(CompareError::Table)?;
    let want = entries(&serde_json::from_slice(&bytes).map_err(|_| CompareError::Table)?)
        .ok_or(CompareError::Table)?;
    let have = match file {
        None => BTreeMap::new(),
        Some(f) => {
            // The same gate as a write: a file render's preview refuses is
            // one nothing compares against.
            preview(&rows, Some(f)).ok_or(CompareError::File)?;
            entries(&serde_json::from_slice(f).map_err(|_| CompareError::File)?)
                .ok_or(CompareError::File)?
        }
    };
    let mut machines = Vec::new();
    for (id, (name, os, providers)) in &want {
        let (id, name) = (id.clone(), name.clone());
        let Some((was_name, was_os, was_providers)) = have.get(&id) else {
            machines.push(Machine::Missing { id, name });
            continue;
        };
        let mut fields = Vec::new();
        if was_name != &name {
            fields.push(format!("name {was_name} → {name}"));
        }
        if was_os != os {
            fields.push(format!("os {was_os} → {os}"));
        }
        for (kind, port) in providers {
            match was_providers.get(kind) {
                None => fields.push(format!("offers {kind} (file does not)")),
                Some(p) if p != port => fields.push(format!("{kind} port {p} → {port}")),
                Some(_) => {}
            }
        }
        for kind in was_providers.keys() {
            if !providers.contains_key(kind) {
                fields.push(format!("file offers {kind}, table does not"));
            }
        }
        machines.push(if fields.is_empty() {
            Machine::Same { id, name }
        } else {
            Machine::Differs { id, name, fields }
        });
    }
    for (id, (name, _, _)) in &have {
        if !want.contains_key(id) {
            machines.push(Machine::Extra {
                id: id.clone(),
                name: name.clone(),
            });
        }
    }
    let bytes_equal = match file {
        Some(f) => f == bytes.as_slice() || nodes::same_as_table(&rows, f),
        // No file and no machines: what nix reads either way.
        None => want.is_empty(),
    };
    Ok(Report {
        bytes_equal,
        machines,
        conflicts: alias_conflicts(table),
    })
}

#[cfg(test)]
mod tests;
