//! Area 6.3's reads over the `nodes` table, answered beside Node (wave
//! 6.3.2) from the passive copy the history mirror keeps of that table
//! (`service/history.rs`, captured like the game tables) and the
//! controller's own word, asked in-process through the verbs Node asks over
//! the socket.
//!
//! | operation                 | Node                               | here                                                  |
//! |---------------------------|------------------------------------|-------------------------------------------------------|
//! | `machines.machine_nodes`  | `listNodes`, approved only         | the copy, `nodes.list`                                |
//! | `machine.list`            | `loadMachines`                     | the copy, `nodes.list`, `system.info`, `santree.status`, `machines.unknown`, the export |
//! | `claude.node_claude`      | `loadNodeClaude`                   | the copy, `nodes.get`, `nodes.claude`, `nodes.claude_roster` |
//! | `nodes.nodes_change`      | `nodesChange` (host/apply-flow.ts) | the copy, site/nodes.json, the export                 |
//!
//! A row is rebuilt as `lib/repo/nodes.ts` `row()` builds it, from the
//! image `to_jsonb` wrote: timestamps as postgres-js hands them over (a
//! `Date`, to the millisecond), `policy` and `device` as `JSON.parse` reads
//! jsonb's text. Rows are listed in Node's order, `first_seen_at` then `id`.
//!
//! Known differences, kept: `localeCompare` is ICU's; the label order here
//! is its root collation for ASCII (spaces and punctuation, then digits,
//! then letters without case, lower case first on a tie), code points
//! beyond. `nodesChange` walks the approved rows in the heap's order, which
//! no read can know; here it is `first_seen_at` then `id`, so the words of a
//! change that names several machines can come in another order. Node keeps
//! the last good copy of an export it later cannot decode; here such a file
//! is read as Node reads it the first time (as `feeds.rs`).
mod box_providers;
pub(in crate::service) mod gateway;
pub(super) mod head;
mod models;
/// Settings › Features: per-machine features and model aliases (wave 6.6.6).
pub(super) mod placement;
/// The machine report, and the box's own Motherboard fill (daily/inputs/releases.rs).
pub(super) mod system;

use super::feeds::snapshot;
use super::machines::{
    assign, call, iso, js_space, member, micros, node_id, s16, session_host_line, with_reader,
};
use super::operations::{ignored, input, OpError, Reply};
use super::reports::{date_parse, number, parse, stringify, J};
use crate::api::wire::{ApiRequest, NodeGet, NodeId};
use crate::ipc::rpc::{ApiError, ErrorCode};
use daedalus_controller_core::nodes_file::slug;
use daedalus_controller_core::render::nodes::{self as render_nodes, Bindings};
use daedalus_store::history::read::Reader;
use serde::Deserialize;
use serde_json::{value::RawValue, Value};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// Where these reads find what is not the copy nor the API: the
/// configuration checkout's `site/`, the host's export, the household's
/// reservations, and whether the app can pair a phone.
pub(super) struct Env {
    pub(super) site: Option<PathBuf>,
    pub(super) export: Option<PathBuf>,
    /// The render the app mounts as `DHCP_HOSTS_PATH`.
    pub(super) dhcp: Option<PathBuf>,
    /// The app binds a wg-easy and knows where its ports land.
    pub(super) can_pair: bool,
    /// The feed reader's socket, for the vendors' lists.
    pub(super) feeds: Option<PathBuf>,
    /// The pages the box's browser reads for the app (`fleet.daedalus.boardsDir`).
    pub(super) boards: Option<PathBuf>,
}
impl Env {
    fn of(ctx: &super::operations::Context) -> Self {
        Self {
            site: std::env::var_os("DAEDALUS_CONTROLLER_SITE").map(PathBuf::from),
            export: ctx.export.clone(),
            dhcp: std::env::var_os("DAEDALUS_CONTROLLER_DHCP_HOSTS").map(PathBuf::from),
            can_pair: std::env::var("DAEDALUS_CONTROLLER_CAN_PAIR").as_deref() == Ok("1"),
            feeds: ctx.feeds.clone(),
            boards: std::env::var_os("DAEDALUS_CONTROLLER_BOARDS").map(PathBuf::from),
        }
    }
}

// ── the rows ────────────────────────────────────────────────────────────────

/// One `nodes` row as postgres-js hands it to Node.
#[derive(Clone, Debug)]
pub(super) struct NodeRec {
    pub(super) id: String,
    public_key: String,
    pub(super) state: String,
    pub(super) hostname: String,
    pub(super) os: String,
    arch: J,
    agent_version: J,
    mac: Option<String>,
    lan_ip: J,
    first_seen: (i64, String),
    last_seen_ms: f64,
    approved_at: J,
    approved_by: J,
    revoked_at: J,
    /// The jsonb column as `JSON.parse` reads its text.
    pub(super) policy: J,
    policy_changed_by: J,
    policy_changed_at: J,
    device: J,
}

fn text(v: Option<&J>) -> Option<String> {
    match v? {
        J::Str(s) => String::from_utf16(s).ok(),
        _ => None,
    }
}
fn nullable_text(v: Option<&J>) -> Option<J> {
    match v? {
        J::Null => Some(J::Null),
        J::Str(s) => Some(J::Str(s.clone())),
        _ => None,
    }
}
/// A `timestamptz` column: `toISOString()` of the `Date`, or null.
fn date(v: Option<&J>) -> Option<J> {
    match v? {
        J::Null => Some(J::Null),
        J::Str(s) => Some(J::Str(s16(&iso(&String::from_utf16(s).ok()?)?))),
        _ => None,
    }
}
fn jstr(s: &str) -> J {
    J::Str(s16(s))
}
fn obj(fields: Vec<(&str, J)>) -> J {
    J::Obj(fields.into_iter().map(|(k, v)| (s16(k), v)).collect())
}
/// `Date.prototype.toISOString` of a time value in milliseconds.
fn iso_ms(ms: f64) -> Option<String> {
    let t = chrono::DateTime::from_timestamp_millis(ms as i64)?;
    Some(t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
}

impl NodeRec {
    fn of_image(image: &str) -> Option<Self> {
        let J::Obj(f) = parse(image)? else {
            return None;
        };
        let at = |k: &str| member(&f, k);
        let first = text(at("first_seen_at"))?;
        let last = text(at("last_seen_at"))?;
        Some(Self {
            id: text(at("id"))?,
            public_key: text(at("public_key"))?,
            state: text(at("state"))?,
            hostname: text(at("hostname"))?,
            os: text(at("os"))?,
            arch: nullable_text(at("arch"))?,
            agent_version: nullable_text(at("agent_version"))?,
            mac: match at("mac")? {
                J::Null => None,
                v => Some(text(Some(v))?),
            },
            lan_ip: nullable_text(at("lan_ip"))?,
            first_seen: (micros(&first)?, iso(&first)?),
            // `getTime()`: whole milliseconds, as the `Date` holds them.
            last_seen_ms: micros(&last)?.div_euclid(1000) as f64,
            approved_at: date(at("approved_at"))?,
            approved_by: nullable_text(at("approved_by"))?,
            revoked_at: date(at("revoked_at"))?,
            policy: at("policy")?.clone(),
            policy_changed_by: nullable_text(at("policy_changed_by"))?,
            policy_changed_at: date(at("policy_changed_at"))?,
            device: at("device")?.clone(),
        })
    }
}

/// Every machine of the registry, in `listNodes`' order. A registry never
/// handed over is a failure, never an empty table. (Until 6.3.6 this read
/// the history copy of Postgres's `nodes`, which stood still once 6.3.5
/// stopped replication.)
pub(super) fn all_rows(reader: &mut Reader) -> Result<Vec<NodeRec>, OpError> {
    let mut rows = vec![];
    reader
        .machines(|image| {
            rows.push(NodeRec::of_image(image).ok_or_else(|| anyhow::anyhow!("nodes"))?);
            Ok(())
        })
        .map_err(|_| OpError::Failed)?;
    rows.sort_by(|a, b| {
        a.first_seen
            .0
            .cmp(&b.first_seen.0)
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(rows)
}

/// The rows, read on the store's thread.
pub(super) async fn rows() -> Result<Vec<NodeRec>, OpError> {
    with_reader(all_rows).await
}

// ── the household's reservations (host/dhcp-hosts.ts) ───────────────────────

/// `householdMacs`: the MACs the household's DHCP reservations name,
/// lowercased, from the render the app mounts as `DHCP_HOSTS_PATH`; empty
/// when there is no file to read.
async fn household(env: &Env) -> HashSet<String> {
    let Some(path) = &env.dhcp else {
        return HashSet::new();
    };
    match tokio::fs::read(path).await {
        Ok(bytes) => macs_of(&String::from_utf8_lossy(&bytes)),
        Err(_) => HashSet::new(),
    }
}
/// `macsOf`: every comma-separated field of every line that is a MAC.
pub(super) fn macs_of(text: &str) -> HashSet<String> {
    let mac = |f: &str| {
        let b = f.as_bytes();
        b.len() == 17
            && b.iter().enumerate().all(|(i, c)| {
                if i % 3 == 2 {
                    *c == b':'
                } else {
                    c.is_ascii_digit() || (b'a'..=b'f').contains(c)
                }
            })
    };
    let mut out = HashSet::new();
    for raw in text.split('\n') {
        let line = raw.trim_matches(js_space);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        for field in line.split(',') {
            let f = field.trim_matches(js_space).to_lowercase();
            if mac(&f) {
                out.insert(f);
            }
        }
    }
    out
}

/// `fingerprintOf` (host/enroll.ts): the SHA-256 of the key's bytes, in
/// colon-separated groups of four hex digits. `Buffer.from(hex, 'hex')`
/// stops at the first pair that is not hex.
pub(super) fn fingerprint(public_key: &str) -> String {
    let bytes: Vec<u8> = public_key
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map_while(|p| {
            let pair = std::str::from_utf8(p).ok()?;
            pair.bytes()
                .all(|c| c.is_ascii_hexdigit())
                .then(|| u8::from_str_radix(pair, 16).ok())?
        })
        .collect();
    let hex = hex::encode(Sha256::digest(&bytes));
    hex.as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect::<Vec<_>>()
        .join(":")
}

// ── JavaScript's view of a value ────────────────────────────────────────────

pub(super) fn truthy(v: Option<&J>) -> bool {
    match v {
        None | Some(J::Null) => false,
        Some(J::Bool(b)) => *b,
        Some(J::Num(n)) => *n != 0.0 && !n.is_nan(),
        Some(J::Str(s)) => !s.is_empty(),
        Some(J::Arr(_) | J::Obj(_)) => true,
    }
}
/// `String(v)` for what a template literal holds; None for what this read
/// does not render (an array or an object).
pub(super) fn js_string(v: &J) -> Option<String> {
    match v {
        J::Null => Some("null".into()),
        J::Bool(b) => Some(b.to_string()),
        J::Num(n) => Some(number(*n)),
        J::Str(s) => String::from_utf16(s).ok(),
        J::Arr(_) | J::Obj(_) => None,
    }
}
/// `v?.[key]`: a member of an object; nothing for anything else.
pub(super) fn prop<'a>(v: Option<&'a J>, key: &str) -> Option<&'a J> {
    match v? {
        J::Obj(f) => member(f, key),
        _ => None,
    }
}
/// `a ?? b`.
fn or<'a>(a: Option<&'a J>, b: &'a J) -> &'a J {
    match a {
        None | Some(J::Null) => b,
        Some(v) => v,
    }
}

/// `netNameOf`: the policy's label, else the hostname's slug.
pub(super) fn net_name(n: &NodeRec) -> J {
    match prop(Some(&n.policy), "name") {
        None | Some(J::Null) => jstr(&slug(&n.hostname)),
        Some(v) => v.clone(),
    }
}

/// `row()` (lib/repo/nodes.ts): one decided machine, with the controller's
/// word joined in. `seen` is null when the controller could not be asked.
fn node_row(
    n: &NodeRec,
    household: &HashSet<String>,
    seen: Option<&HashMap<String, J>>,
    now_ms: f64,
) -> Result<J, OpError> {
    let s = seen.and_then(|m| m.get(&n.id));
    let policy = match &n.policy {
        J::Null => obj(vec![]),
        p => p.clone(),
    };
    // `policy.displayName?.trim() || n.hostname`.
    let name = match prop(Some(&policy), "displayName") {
        None | Some(J::Null) => n.hostname.clone(),
        Some(J::Str(d)) => {
            let d = String::from_utf16(d).map_err(|_| OpError::Failed)?;
            match d.trim_matches(js_space) {
                "" => n.hostname.clone(),
                t => t.to_owned(),
            }
        }
        Some(_) => return Err(OpError::Failed),
    };
    let heard = match prop(s, "last_seen") {
        Some(J::Str(t)) => String::from_utf16(t)
            .ok()
            .as_deref()
            .and_then(date_parse)
            .unwrap_or(f64::NAN),
        _ => f64::NAN,
    };
    let last_seen = n
        .last_seen_ms
        .max(if heard.is_finite() { heard } else { 0.0 });
    let device = match &n.device {
        J::Null => J::Null,
        J::Obj(f) => {
            let mut f = f.clone();
            let accessories = or(member(&f, "accessories"), &J::Arr(vec![])).clone();
            super::machines::assign(&mut f, "accessories", accessories);
            J::Obj(f)
        }
        _ => return Err(OpError::Failed),
    };
    Ok(obj(vec![
        ("id", jstr(&n.id)),
        ("publicKey", jstr(&n.public_key)),
        ("fingerprint", jstr(&fingerprint(&n.public_key))),
        ("state", jstr(&n.state)),
        ("hostname", jstr(&n.hostname)),
        ("name", jstr(&name)),
        ("netName", net_name(n)),
        (
            "namedByHousehold",
            J::Bool(
                n.mac
                    .as_ref()
                    .is_some_and(|m| household.contains(&m.to_lowercase())),
            ),
        ),
        ("os", jstr(&n.os)),
        ("arch", n.arch.clone()),
        (
            "agentVersion",
            or(prop(s, "agent_version"), &n.agent_version).clone(),
        ),
        ("mac", n.mac.as_deref().map_or(J::Null, jstr)),
        ("lanIp", or(prop(s, "lan_ip"), &n.lan_ip).clone()),
        ("firstSeenAt", jstr(&n.first_seen.1)),
        (
            "lastSeenAt",
            jstr(&iso_ms(last_seen).ok_or(OpError::Failed)?),
        ),
        ("approvedAt", n.approved_at.clone()),
        ("approvedBy", n.approved_by.clone()),
        ("revokedAt", n.revoked_at.clone()),
        ("policy", policy),
        ("policyChangedBy", n.policy_changed_by.clone()),
        ("policyChangedAt", n.policy_changed_at.clone()),
        (
            "connected",
            match seen {
                None => J::Null,
                Some(_) => J::Bool(matches!(prop(s, "connected"), Some(J::Bool(true)))),
            },
        ),
        ("claude", or(prop(s, "claude"), &J::Null).clone()),
        ("lastSeenAgo", J::Num((now_ms - last_seen) / 1000.0)),
        ("light", J::Bool(light(&n.os))),
        ("device", device),
    ]))
}
pub(super) fn light(os: &str) -> bool {
    matches!(os, "ios" | "ipados")
}
fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_millis() as f64)
}

fn json(raw: &RawValue) -> Result<J, OpError> {
    parse(raw.get()).ok_or(OpError::Failed)
}
fn reply(v: &J) -> Reply {
    RawValue::from_string(stringify(Some(v))).map_err(|_| OpError::Failed)
}

/// A summary in the order Node's wire decoder rebuilds it (`nodeSummaryShape`
/// in wire.ts): `kind` after `claude`, where the agent writes it after
/// `state`. A pending machine's summary reaches the page as decoded.
fn node_order(s: J) -> J {
    let J::Obj(mut fields) = s else { return s };
    if let Some(k) = fields.iter().position(|(key, _)| *key == s16("kind")) {
        let kind = fields.remove(k);
        let at = fields
            .iter()
            .position(|(key, _)| *key == s16("claude"))
            .map_or(fields.len(), |c| c + 1);
        fields.insert(at, kind);
    }
    J::Obj(fields)
}

/// `nodes.list`'s machines, or the controller's message when it could not
/// be asked.
async fn controller_list() -> Result<Result<Vec<J>, String>, OpError> {
    Ok(match call(ApiRequest::NodesList).await? {
        Ok(raw) => match prop(Some(&json(&raw)?), "nodes") {
            Some(J::Arr(list)) => Ok(list.iter().cloned().map(node_order).collect()),
            _ => return Err(OpError::Failed),
        },
        Err(e) => Err(e.msg),
    })
}
fn by_id(list: &[J]) -> HashMap<String, J> {
    list.iter()
        .filter_map(|s| Some((text(prop(Some(s), "id"))?, s.clone())))
        .collect()
}

pub(in crate::service::web) use box_providers::box_policy;
pub(in crate::service::web) use models::default_alias;

/// `listNodes(ctx)` for the boards: every decided machine, the controller
/// asked here for its word (none, when it could not be asked).
pub(in crate::service::web) async fn listed(
    ctx: &super::operations::Context,
) -> Result<Vec<J>, OpError> {
    let seen = controller_list().await.ok().and_then(Result::ok);
    list_nodes(&Env::of(ctx), seen.as_deref()).await
}

/// `listNodes(ctx, seen)`: every decided machine.
async fn list_nodes(env: &Env, seen: Option<&[J]>) -> Result<Vec<J>, OpError> {
    let (rows, household) = (rows().await?, household(env).await);
    let seen = seen.map(by_id);
    let now = now_ms();
    rows.iter()
        .map(|n| node_row(n, &household, seen.as_ref(), now))
        .collect()
}

// ── machines.machine_nodes ──────────────────────────────────────────────────

/// `fetchMachineNodesFn`: every approved node, as the pickers offer them.
pub(super) async fn machine_nodes(env: &Env, value: Value) -> Reply {
    ignored(value);
    let seen = controller_list().await?.ok();
    let list = list_nodes(env, seen.as_deref()).await?;
    let approved = list
        .into_iter()
        .filter(|n| matches!(prop(Some(n), "state"), Some(J::Str(s)) if *s == s16("approved")))
        .collect();
    reply(&J::Arr(approved))
}

// ── machine.list (lib/dashboard/machines.ts) ────────────────────────────────

/// Latin letters with a diacritic, and the letter ICU's root collation
/// weighs them as at the primary level (the accent is the secondary level).
const FOLD: &[(&str, char)] = &[
    ("àáâãäåāăą", 'a'),
    ("çćĉċč", 'c'),
    ("ďđ", 'd'),
    ("èéêëēĕėęě", 'e'),
    ("ĝğġģ", 'g'),
    ("ĥħ", 'h'),
    ("ìíîïĩīĭįı", 'i'),
    ("ĵ", 'j'),
    ("ķ", 'k'),
    ("ĺļľŀł", 'l'),
    ("ñńņň", 'n'),
    ("òóôõöøōŏő", 'o'),
    ("ŕŗř", 'r'),
    ("śŝşš", 's'),
    ("ţťŧ", 't'),
    ("ùúûüũūŭůűų", 'u'),
    ("ŵ", 'w'),
    ("ýÿŷ", 'y'),
    ("źżž", 'z'),
];
/// A letter's base and whether it carried an accent.
fn fold(c: char) -> (char, bool) {
    let lower = c.to_lowercase().next().unwrap_or(c);
    FOLD.iter()
        .find(|(set, _)| set.contains(lower))
        .map_or((lower, false), |(_, base)| (*base, true))
}
/// A primary weight under ICU's root collation, for the characters a
/// machine's name holds: spaces and punctuation, then digits, then letters
/// without case; anything else by its code point, after them.
fn primary(c: char) -> (u8, u32) {
    const PUNCT: &str = " _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";
    let (base, _) = fold(c);
    if let Some(i) = PUNCT.find(c) {
        (0, i as u32)
    } else if c.is_ascii_digit() {
        (1, c as u32)
    } else if base.is_ascii_alphabetic() {
        (2, base as u32)
    } else {
        (3, base as u32)
    }
}
/// `a.localeCompare(b)` (ICU's root collation, approximated): primary
/// weights first, then unaccented before accented, then lower case before
/// upper.
pub(super) fn locale_cmp(a: &str, b: &str) -> Ordering {
    let p = |s: &str| s.chars().map(primary).collect::<Vec<_>>();
    let accents = |s: &str| s.chars().map(|c| fold(c).1).collect::<Vec<_>>();
    let case = |s: &str| s.chars().map(char::is_uppercase).collect::<Vec<_>>();
    p(a).cmp(&p(b))
        .then_with(|| accents(a).cmp(&accents(b)))
        .then_with(|| case(a).cmp(&case(b)))
}

/// `controllerView`: where machines dial the controller, from `system.info`.
async fn controller_view() -> Result<J, OpError> {
    let info = match call(ApiRequest::SystemInfo).await? {
        Ok(raw) => json(&raw)?,
        Err(e) => {
            return Ok(obj(vec![
                ("reachable", J::Bool(false)),
                ("error", jstr(&e.msg)),
            ]));
        }
    };
    let field = |k: &str| prop(Some(&info), k).cloned().ok_or(OpError::Failed);
    match prop(Some(&info), "controller") {
        Some(J::Null) | None => {
            let mode = js_string(&field("mode")?).ok_or(OpError::Failed)?;
            Ok(obj(vec![
                ("reachable", J::Bool(false)),
                (
                    "error",
                    jstr(&format!("the agent on the box runs as {mode}")),
                ),
            ]))
        }
        Some(c) => {
            let address = match prop(Some(c), "advertise") {
                Some(J::Arr(a)) => a.first().cloned().unwrap_or(J::Null),
                _ => return Err(OpError::Failed),
            };
            Ok(obj(vec![
                ("reachable", J::Bool(true)),
                ("version", field("version")?),
                ("address", address),
                (
                    "fingerprint",
                    prop(Some(c), "fingerprint")
                        .cloned()
                        .ok_or(OpError::Failed)?,
                ),
                (
                    "rotation",
                    prop(Some(c), "rotation").cloned().ok_or(OpError::Failed)?,
                ),
            ]))
        }
    }
}

/// `lanDomain` (host/providers/fleet.ts) over `networkFacts`: the export's
/// `lanDomain`, `lan` when it is empty or the file does not decode.
pub(in crate::service) async fn lan_domain(export: Option<&std::path::Path>) -> String {
    let decoded = match export {
        Some(dir) => snapshot(&dir.join("network.json"), Some(&[1.0]), network_facts).await,
        None => None,
    };
    match decoded {
        Some(d) if !d.is_empty() => d,
        _ => "lan".into(),
    }
}
/// The `network.json` decoder (host/contract/domains/network.ts): the whole
/// shape must hold for its `lanDomain` to be read.
fn network_facts(v: Option<&Value>) -> Option<String> {
    let o = v?.as_object()?;
    let optional = |k: &str, check: &dyn Fn(&Value) -> bool| o.get(k).is_none_or(check);
    let strs = |v: &Value| v.as_array().is_some_and(|a| a.iter().all(Value::is_string));
    let hosts = |v: &Value| {
        v.as_array().is_some_and(|a| {
            a.iter().all(|h| {
                h.as_object().is_some_and(|h| {
                    h.get("ip").is_some_and(Value::is_string)
                        && h.get("host").is_some_and(Value::is_string)
                })
            })
        })
    };
    let dhcp = |v: &Value| {
        v.as_object().is_some_and(|d| {
            d.get("active").is_none_or(Value::is_boolean)
                && ["router", "start", "end", "leaseTime"]
                    .iter()
                    .all(|k| d.get(*k).is_none_or(Value::is_string))
        })
    };
    let ok = optional("lanDomain", &Value::is_string)
        && optional("lanHosts", &hosts)
        && optional("dnsUpstreams", &strs)
        && optional("dhcp", &dhcp);
    ok.then(|| {
        o.get("lanDomain")
            .and_then(Value::as_str)
            .unwrap_or("")
            .into()
    })
}

/// `machine.list` (`fetchMachinesFn`, `loadMachines`): Settings ›
/// Machines' cards.
pub(super) async fn machine_list(env: &Env, value: Value) -> Reply {
    ignored(value);
    let listed = controller_list().await?;
    let (seen, list_error) = match &listed {
        Ok(list) => (list.as_slice(), J::Null),
        Err(msg) => (&[][..], jstr(msg)),
    };
    let rows = list_nodes(env, listed.as_ref().ok().map(Vec::as_slice)).await?;
    let domain = lan_domain(env.export.as_deref()).await;
    let view = controller_view().await?;
    let session = json(&session_host_line(call(ApiRequest::SantreeStatus).await?)?)?;

    // `joinMachines`: the decided rows, then every key waiting with no row.
    let decided: HashSet<String> = rows
        .iter()
        .filter_map(|n| text(prop(Some(n), "id")))
        .collect();
    struct Machine {
        node: Option<J>,
        pending: Option<J>,
    }
    let mut machines: Vec<Machine> = rows
        .into_iter()
        .map(|node| Machine {
            node: Some(node),
            pending: None,
        })
        .chain(
            seen.iter()
                .filter(|s| {
                    matches!(prop(Some(s), "state"), Some(J::Str(v)) if *v == s16("pending"))
                        && !text(prop(Some(s), "id")).is_some_and(|id| decided.contains(&id))
                })
                .map(|s| Machine {
                    node: None,
                    pending: Some(s.clone()),
                }),
        )
        .collect();
    let label = |m: &Machine| -> String {
        let pick = [
            prop(m.node.as_ref(), "name"),
            prop(m.pending.as_ref(), "hostname"),
            prop(m.pending.as_ref(), "id"),
        ];
        pick.into_iter()
            .flatten()
            .find(|v| !matches!(v, J::Null))
            .and_then(js_string)
            .unwrap_or_default()
    };
    let rank = |m: &Machine| match prop(m.node.as_ref(), "state").and_then(js_string) {
        None => 0,
        Some(s) => match s.as_str() {
            "pending" => 0,
            "approved" => 1,
            "revoked" => 2,
            _ => 9,
        },
    };
    machines.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| locale_cmp(&label(a), &label(b)))
    });
    let by = by_id(seen);
    let cards = machines
        .into_iter()
        .map(|m| {
            let mut status = J::Null;
            let mut shape = J::Null;
            if let Some(node) = &m.node {
                let s = text(prop(Some(node), "id")).and_then(|id| by.get(&id));
                let approved =
                    matches!(prop(Some(node), "state"), Some(J::Str(v)) if *v == s16("approved"));
                if let (true, true, Some(s)) = (approved, truthy(prop(Some(node), "connected")), s)
                {
                    status = prop(Some(s), "status").cloned().unwrap_or(J::Null);
                    let (form, model) = (prop(Some(s), "form"), prop(Some(s), "model"));
                    if !(matches!(form, Some(J::Null)) && matches!(model, Some(J::Null))) {
                        shape = obj(vec![
                            ("form", form.cloned().unwrap_or(J::Null)),
                            ("model", model.cloned().unwrap_or(J::Null)),
                        ]);
                    }
                }
            }
            obj(vec![
                ("node", m.node.unwrap_or(J::Null)),
                ("pending", m.pending.unwrap_or(J::Null)),
                ("status", status),
                ("shape", shape),
            ])
        })
        .collect();
    // Runs that may or may not have run (wave 6.3.4): none unless Rust owns
    // the machines; a controller that cannot say shows none, as Node does.
    let unknown = match call(ApiRequest::MachinesUnknown).await? {
        Ok(raw) => prop(Some(&json(&raw)?), "runs")
            .cloned()
            .unwrap_or(J::Arr(vec![])),
        Err(_) => J::Arr(vec![]),
    };
    let can_pair = env.can_pair;
    reply(&obj(vec![
        ("lanDomain", jstr(&domain)),
        ("controller", view),
        // The controller's last desired set and its answer (6.3.6: it sends
        // the set itself, machines_owner/tail.rs).
        (
            "sync",
            parse(&crate::service::machines_owner::tail::last_sync().to_string())
                .unwrap_or(J::Null),
        ),
        ("sessionHost", session),
        ("machines", J::Arr(cards)),
        ("listError", list_error),
        ("canPair", J::Bool(can_pair)),
        ("unknownRuns", unknown),
    ]))
}

// ── claude.node_claude (lib/dashboard/node-claude.ts) ───────────────────────

#[derive(Deserialize)]
struct IdIn {
    id: String,
}

/// `readNode`: the controller's detail of one machine, or why there is none
/// (`answered`: the controller said so, rather than could not be asked).
pub(super) async fn read_node(id: &str, full: bool) -> Result<(Option<J>, J, bool), OpError> {
    Ok(
        match call(ApiRequest::NodesGet(NodeGet {
            id: id.into(),
            full,
        }))
        .await?
        {
            Ok(raw) => (Some(json(&raw)?), J::Null, true),
            Err(ApiError {
                code: ErrorCode::NotFound,
                ..
            }) => (
                None,
                jstr("not connected, and the controller has not heard from it since it started"),
                true,
            ),
            Err(e) => (None, jstr(&format!("the controller: {}", e.msg)), false),
        },
    )
}

/// `getNode(id, read)`: the row with what the controller said of it.
pub(super) async fn get_node(
    env: &Env,
    id: &str,
    detail: Option<&J>,
    answered: bool,
) -> Result<Option<J>, OpError> {
    let (rows, household) = (rows().await?, household(env).await);
    let Some(n) = rows.iter().find(|n| n.id == id) else {
        return Ok(None);
    };
    let seen = match detail {
        Some(d) => Some(HashMap::from([(id.to_owned(), d.clone())])),
        None if answered => Some(HashMap::new()),
        None => None,
    };
    node_row(n, &household, seen.as_ref(), now_ms()).map(Some)
}

pub(super) async fn node_claude(env: &Env, value: Value) -> Reply {
    let IdIn { id } = input(value)?;
    if !node_id(&id) {
        return Err(OpError::Invalid);
    }
    let (detail, error, answered) = read_node(&id, false).await?;
    let Some(node) = get_node(env, &id, detail.as_ref(), answered).await? else {
        return reply(&J::Null);
    };
    let with = |status: J, report: J, report_error: J, roster: J, missing: J, error: J| {
        obj(vec![
            ("node", node.clone()),
            ("status", status),
            ("report", report),
            ("reportError", report_error),
            ("roster", roster),
            ("rosterMissing", missing),
            ("error", error),
        ])
    };
    let none = |error: J| with(J::Null, J::Null, J::Null, J::Null, J::Null, error);
    let Some(d) = detail else {
        return reply(&none(error));
    };
    let status = prop(Some(&d), "status").cloned().ok_or(OpError::Failed)?;
    if status == J::Null {
        return reply(&none(jstr(if truthy(prop(Some(&d), "connected")) {
            "connected, but no status has arrived yet"
        } else {
            "not connected"
        })));
    }
    let (report, report_error) =
        match call(ApiRequest::NodesClaude(NodeId { id: id.clone() })).await? {
            Ok(raw) => (
                prop(Some(&json(&raw)?), "report")
                    .cloned()
                    .ok_or(OpError::Failed)?,
                J::Null,
            ),
            Err(e) => (J::Null, jstr(&e.msg)),
        };
    let (roster, missing) = match call(ApiRequest::NodesClaudeRoster(NodeId { id })).await? {
        Ok(raw) => match prop(Some(&json(&raw)?), "roster") {
            Some(J::Null) => (
                J::Null,
                jstr("the machine has not sent a roster since the controller started"),
            ),
            Some(r) => (r.clone(), J::Null),
            None => return Err(OpError::Failed),
        },
        Err(e) => (J::Null, jstr(&e.msg)),
    };
    reply(&with(
        status,
        report,
        report_error,
        roster,
        missing,
        J::Null,
    ))
}

// ── nodes.nodes_change (host/apply-flow.ts `nodesChange`) ───────────────────

/// `JSON.stringify(v, null, 2)`.
pub(super) fn pretty(out: &mut String, v: &J, indent: &str) {
    let inner = format!("{indent}  ");
    match v {
        J::Arr(items) if !items.is_empty() => {
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&inner);
                pretty(out, item, &inner);
            }
            out.push('\n');
            out.push_str(indent);
            out.push(']');
        }
        J::Obj(fields) if !fields.is_empty() => {
            // `stringify` orders the keys as JavaScript does; take its order.
            let J::Obj(ordered) = parse(&stringify(Some(&J::Obj(
                fields.iter().map(|(k, _)| (k.clone(), J::Null)).collect(),
            ))))
            .unwrap_or(J::Obj(vec![])) else {
                return;
            };
            out.push_str("{\n");
            for (i, (k, _)) in ordered.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&inner);
                out.push_str(&stringify(Some(&J::Str(k.clone()))));
                out.push_str(": ");
                let value = fields.iter().find(|(f, _)| f == k).map(|(_, v)| v);
                pretty(out, value.unwrap_or(&J::Null), &inner);
            }
            out.push('\n');
            out.push_str(indent);
            out.push('}');
        }
        _ => out.push_str(&stringify(Some(v))),
    }
}

/// `nodesForFile`, one approved machine: `{id, name, os, providers}`, every
/// node provider kind with its port and offer (`providersOf`).
struct Wanted {
    id: String,
    name: J,
    os: String,
    /// `(kind, port, offer)` for each kind of `NODE_PROVIDER_KINDS`.
    providers: Vec<(&'static str, J, J)>,
}
/// `NODE_PROVIDER_KINDS` with `DEFAULT_PORT` (lib/providers/kinds.ts).
const NODE_PROVIDER_KINDS: &[(&str, u16)] =
    daedalus_controller_core::nodes_file::NODE_PROVIDER_KINDS;

fn wanted(rows: &[NodeRec]) -> Vec<Wanted> {
    rows.iter()
        .filter(|n| n.state == "approved" && !light(&n.os))
        .map(|n| {
            let empty = obj(vec![]);
            let p = or(Some(&n.policy), &empty);
            Wanted {
                id: n.id.clone(),
                name: net_name(n),
                os: n.os.clone(),
                providers: NODE_PROVIDER_KINDS
                    .iter()
                    .map(|(k, port)| {
                        let kind = prop(prop(Some(p), "providers"), k);
                        (
                            *k,
                            or(prop(kind, "port"), &J::Num(f64::from(*port))).clone(),
                            or(prop(kind, "offer"), &J::Bool(false)).clone(),
                        )
                    })
                    .collect(),
            }
        })
        .collect()
}

/// `renderNodesFile`: schema 2, with the committed bindings carried.
fn render(wanted: &[Wanted], bindings: &Bindings) -> String {
    render_as(wanted, Some(bindings))
}

/// The same machines as an engine before 6.6.6 wrote them (schema 1, no
/// bindings): taken as the table until the controller's next write
/// migrates the file.
fn render_v1(wanted: &[Wanted]) -> String {
    render_as(wanted, None)
}

fn render_as(wanted: &[Wanted], bindings: Option<&Bindings>) -> String {
    let mut sorted: Vec<&Wanted> = wanted.iter().collect();
    sorted.sort_by(|a, b| a.id.encode_utf16().cmp(b.id.encode_utf16()));
    let nodes = sorted
        .iter()
        .map(|n| {
            let mut offered: Vec<_> = n
                .providers
                .iter()
                .filter(|(_, _, offer)| truthy(Some(offer)))
                .collect();
            offered.sort_by(|a, b| a.0.cmp(b.0));
            obj(vec![
                ("id", jstr(&n.id)),
                ("name", n.name.clone()),
                ("os", jstr(&n.os)),
                (
                    "providers",
                    J::Obj(
                        offered
                            .into_iter()
                            .map(|(k, port, _)| (s16(k), obj(vec![("port", port.clone())])))
                            .collect(),
                    ),
                ),
            ])
        })
        .collect();
    let mut doc = vec![
        (
            "schemaVersion",
            J::Num(if bindings.is_some() { 2.0 } else { 1.0 }),
        ),
        ("nodes", J::Arr(nodes)),
    ];
    if let Some(bindings) = bindings {
        // Sorted by alias (a BTreeMap; aliases are ASCII, so UTF-16 order is
        // the same), each in the order the controller writes it.
        let bound = bindings
            .iter()
            .map(|(alias, b)| {
                let machine = b.machine.as_deref().map_or(J::Null, jstr);
                (
                    s16(alias),
                    obj(vec![
                        ("machine", machine),
                        ("kind", jstr(&b.kind)),
                        ("model", jstr(&b.model)),
                        ("revision", J::Num(b.revision as f64)),
                    ]),
                )
            })
            .collect();
        doc.push(("bindings", J::Obj(bound)));
    }
    let mut out = String::new();
    pretty(&mut out, &obj(doc), "");
    out.push('\n');
    out
}

/// The `nodes.json` export (host/contract/domains/nodes.ts): who writes
/// site/nodes.json, and the file the running generation was built from.
struct Export {
    core: bool,
    sha256: Option<String>,
    nodes: J,
    /// The bindings the running generation was built with (nodes.nix;
    /// absent: none).
    bindings: Bindings,
}
fn nodes_export(v: Option<&Value>) -> Option<Export> {
    let o = v?.as_object()?;
    let core = match o.get("writer") {
        None => false,
        Some(Value::String(w)) if w == "legacy" => false,
        Some(Value::String(w)) if w == "core" => true,
        Some(_) => return None,
    };
    let (sha256, nodes) = match o.get("built") {
        None => (None, J::Arr(vec![])),
        Some(b) => {
            let b = b.as_object()?;
            let sha = match b.get("sha256")? {
                Value::Null => None,
                Value::String(s) => Some(s.clone()),
                _ => return None,
            };
            let nodes = match b.get("nodes") {
                None => J::Arr(vec![]),
                Some(n @ Value::Array(_)) => parse(&n.to_string())?,
                Some(_) => return None,
            };
            (sha, nodes)
        }
    };
    // A key this reader cannot type is no bindings: never a reason to lose
    // the writer.
    let bindings = o
        .get("bindings")
        .and_then(|b| serde_json::from_value(b.clone()).ok())
        .unwrap_or_default();
    Some(Export {
        core,
        sha256,
        nodes,
        bindings,
    })
}

/// `parseNodesFile`: each machine's id, name and offered kinds, sorted; None
/// where Node throws.
/// One machine of a nodes file: its id, name and offered kinds.
type FileNode = (String, String, Vec<Vec<u16>>);
fn parse_nodes_file(raw: &J) -> Option<Vec<FileNode>> {
    let J::Obj(f) = raw else { return None };
    let int = |v: Option<&J>| match v {
        Some(J::Num(n)) => n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0,
        _ => false,
    };
    if !int(member(f, "schemaVersion")) {
        return None;
    }
    let J::Arr(list) = member(f, "nodes")? else {
        return None;
    };
    let mut out = vec![];
    for n in list {
        let J::Obj(n) = n else { return None };
        let field = |k: &str| text(member(n, k));
        let (id, name, _os) = (field("id")?, field("name")?, field("os")?);
        let kinds = match member(n, "providers") {
            None => vec![],
            Some(J::Obj(p)) => {
                let mut kinds = vec![];
                for (k, v) in p {
                    let J::Obj(v) = v else { return None };
                    if !int(member(v, "port")) {
                        return None;
                    }
                    kinds.push(k.clone());
                }
                kinds.sort();
                kinds
            }
            Some(_) => return None,
        };
        out.push((id, name, kinds));
    }
    // Schema 1 holds no bindings, schema 2 always does (lib/nodes-file.ts
    // `parseNodesFile`): each an alias of the gateway's form naming a machine
    // of the file, "box" or none, with a revision of at least 1.
    let bindings = match member(f, "bindings") {
        None | Some(J::Null) => None,
        Some(J::Obj(b)) => Some(b),
        Some(_) => return None,
    };
    match (member(f, "schemaVersion"), bindings) {
        (Some(J::Num(v)), None) if *v == 1.0 => {}
        (Some(J::Num(v)), Some(b)) if *v == 2.0 => {
            for (alias, b) in b {
                let J::Obj(b) = b else { return None };
                let machine = match member(b, "machine") {
                    Some(J::Null) => None,
                    Some(J::Str(_)) => Some(text(member(b, "machine"))?),
                    _ => return None,
                };
                let revision = match member(b, "revision") {
                    Some(r @ J::Num(n)) if int(Some(r)) => *n,
                    _ => return None,
                };
                text(member(b, "kind"))?;
                text(member(b, "model"))?;
                let known =
                    |m: &String| m == render_nodes::BOX || out.iter().any(|(id, _, _)| id == m);
                if !render_nodes::alias(&String::from_utf16_lossy(alias))
                    || revision < 1.0
                    || !machine.as_ref().is_none_or(known)
                {
                    return None;
                }
            }
        }
        _ => return None,
    }
    let label = |s: &str| {
        let b = s.as_bytes();
        let ok = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
        !b.is_empty()
            && b.len() <= 32
            && ok(&b[0])
            && ok(&b[b.len() - 1])
            && b.iter().all(|c| ok(c) || *c == b'-')
    };
    let mut names = HashSet::new();
    for (_, name, _) in &out {
        if !label(name) || !names.insert(name.clone()) {
            return None;
        }
    }
    Some(out)
}

const UNREADABLE: &str = "Cannot read nodes.json. Check file access before applying.";
const NOT_YET: &str = "nodes.json does not hold the machines yet: the controller commits it after each change. Try again in a moment.";
const INVALID: &str =
    "Invalid or unsupported nodes.json. Check the file and engine version before applying.";

/// `nodesChange`'s fields, or none when nothing would change.
fn change(
    rows: &[NodeRec],
    export: &Export,
    committed: Result<Option<String>, ()>,
) -> Option<Vec<String>> {
    let wanted = wanted(rows);
    let Ok(committed) = committed else {
        return Some(vec![UNREADABLE.into()]);
    };
    let ids = Value::Array(
        wanted
            .iter()
            .map(|n| serde_json::json!({"id": n.id}))
            .collect(),
    );
    let held = committed
        .as_deref()
        .and_then(|t| render_nodes::bindings_of(t.as_bytes()))
        .unwrap_or_default();
    let bindings = render_nodes::carry(&held, &ids);
    let text = render(&wanted, &bindings);
    let as_table = committed.as_deref() == Some(text.as_str())
        || committed.as_deref() == Some(render_v1(&wanted).as_str())
        || (committed.is_none() && wanted.is_empty());
    let before_nodes = if export.core {
        if !as_table {
            return Some(vec![NOT_YET.into()]);
        }
        let sha = committed
            .as_ref()
            .map(|t| hex::encode(Sha256::digest(t.as_bytes())));
        if export.sha256 == sha {
            return Some(vec![]);
        }
        Some(export.nodes.clone())
    } else {
        if as_table {
            return Some(vec![]);
        }
        match &committed {
            None => Some(J::Arr(vec![])),
            // `JSON.parse(text).nodes`, null when that throws.
            Some(t) => match parse(t) {
                Some(J::Obj(f)) => member(&f, "nodes").cloned(),
                Some(J::Null) | None => Some(J::Null),
                Some(_) => None,
            },
        }
    };
    let mut wrapped = vec![(s16("schemaVersion"), J::Num(1.0))];
    if let Some(n) = before_nodes {
        wrapped.push((s16("nodes"), n));
    }
    let Some(before) = parse_nodes_file(&J::Obj(wrapped)) else {
        return Some(vec![INVALID.into()]);
    };
    if !export.core {
        if let Some(t) = &committed {
            if parse(t).as_ref().and_then(parse_nodes_file).is_none() {
                return Some(vec![INVALID.into()]);
            }
        }
    }
    // A Map: a repeated id keeps its first place and its last value.
    let mut map: Vec<FileNode> = vec![];
    for (id, name, kinds) in before {
        match map.iter_mut().find(|(k, _, _)| *k == id) {
            Some(slot) => (slot.1, slot.2) = (name, kinds),
            None => map.push((id, name, kinds)),
        }
    }
    let mut fields = vec![];
    for n in &wanted {
        // A label that is neither text nor a number is not one Node words.
        let name = js_string(&n.name)?;
        let mut offers: Vec<&str> = n
            .providers
            .iter()
            .filter(|(_, _, offer)| truthy(Some(offer)))
            .map(|(k, _, _)| *k)
            .collect();
        offers.sort_unstable();
        let Some((_, was_name, was_kinds)) = map.iter().find(|(id, _, _)| *id == n.id) else {
            fields.push(if offers.is_empty() {
                format!("{name} joined")
            } else {
                format!("{name} joined (offers {})", offers.join(", "))
            });
            continue;
        };
        if !matches!(&n.name, J::Str(s) if *s == s16(was_name)) {
            fields.push(format!("{was_name} renamed {name}"));
        }
        for k in &offers {
            if !was_kinds.contains(&s16(k)) {
                fields.push(format!("{name} offers {k}"));
            }
        }
        for k in was_kinds {
            let k = String::from_utf16_lossy(k);
            if !offers.contains(&k.as_str()) {
                fields.push(format!("{name} stops offering {k}"));
            }
        }
    }
    for (id, was_name, _) in &map {
        if !wanted.iter().any(|n| n.id == *id) {
            fields.push(format!("{was_name} left"));
        }
    }
    if export.core {
        // The bindings against the ones the running generation was built
        // with, in the controller's words.
        let now: Vec<(&str, String)> = wanted
            .iter()
            .filter_map(|n| match &n.name {
                J::Str(s) => Some((n.id.as_str(), String::from_utf16_lossy(s))),
                _ => None,
            })
            .collect();
        let mut names: std::collections::BTreeMap<&str, &str> = map
            .iter()
            .map(|(id, n, _)| (id.as_str(), n.as_str()))
            .collect();
        names.extend(now.iter().map(|(id, n)| (*id, n.as_str())));
        fields.extend(render_nodes::binding_fields(
            &export.bindings,
            &bindings,
            &names,
        ));
    }
    if fields.is_empty() {
        fields.push(format!("{} nodes", wanted.len()));
    }
    Some(fields)
}

pub(super) async fn nodes_change(env: &Env, value: Value) -> Reply {
    ignored(value);
    let site = env.site.as_ref().ok_or(OpError::Failed)?;
    let export = match &env.export {
        Some(dir) => snapshot(&dir.join("nodes.json"), Some(&[1.0]), nodes_export).await,
        None => None,
    }
    .unwrap_or(Export {
        core: false,
        sha256: None,
        nodes: J::Arr(vec![]),
        bindings: Bindings::new(),
    });
    let rows = rows().await?;
    let committed = match tokio::fs::read(site.join("nodes.json")).await {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    };
    let fields: Vec<J> = change(&rows, &export, committed)
        .ok_or(OpError::Failed)?
        .iter()
        .map(|f| jstr(f))
        .collect();
    reply(&J::Arr(fields))
}

// ── the registry's entries (operations.rs `HANDLERS`) ──────────────────────

type Entry<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Reply> + Send + 'a>>;
pub(super) fn machine_nodes_entry(ctx: &super::operations::Context, v: Value) -> Entry<'_> {
    Box::pin(async move { machine_nodes(&Env::of(ctx), v).await })
}
pub(super) fn machine_list_entry(ctx: &super::operations::Context, v: Value) -> Entry<'_> {
    Box::pin(async move { machine_list(&Env::of(ctx), v).await })
}
pub(super) fn node_claude_entry(ctx: &super::operations::Context, v: Value) -> Entry<'_> {
    Box::pin(async move { node_claude(&Env::of(ctx), v).await })
}
pub(super) fn nodes_change_entry(ctx: &super::operations::Context, v: Value) -> Entry<'_> {
    Box::pin(async move { nodes_change(&Env::of(ctx), v).await })
}
pub(super) fn machine_report_entry(ctx: &super::operations::Context, v: Value) -> Entry<'_> {
    Box::pin(async move { system::machine_report(&Env::of(ctx), v).await })
}
pub(super) fn accessory_system_entry(ctx: &super::operations::Context, v: Value) -> Entry<'_> {
    Box::pin(async move { system::accessory_system(&Env::of(ctx), v).await })
}
pub(super) fn provider_models_entry(ctx: &super::operations::Context, v: Value) -> Entry<'_> {
    Box::pin(async move { models::provider_models(&Env::of(ctx), v).await })
}
pub(super) fn provider_notes_entry(ctx: &super::operations::Context, v: Value) -> Entry<'_> {
    Box::pin(async move { models::provider_notes(&Env::of(ctx), v).await })
}
pub(super) fn box_providers_entry(ctx: &super::operations::Context, v: Value) -> Entry<'_> {
    Box::pin(async move { box_providers::box_providers(&Env::of(ctx), v).await })
}
/// `machines.box_head`. `DAEDALUS_CONTROLLER_HOST_FACTS` names the host
/// snapshot `daedalus-system-snapshot` writes, the file the app reads as
/// `HOST_FACTS_PATH`.
pub(super) fn box_head_entry(ctx: &super::operations::Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let facts = std::env::var_os("DAEDALUS_CONTROLLER_HOST_FACTS").map(PathBuf::from);
        head::box_head(ctx.export.as_deref(), facts.as_deref(), v).await
    })
}

// ── what each side answers from its own source ─────────────────────────────

/// Fields each side answers from its own clock or memory (spec 4, listed
/// with their reason, 2026-12-17):
///
/// - `lastSeenAgo`, on every machine row (`machines.machine_nodes`,
///   `machine.list`, `claude.node_claude`): seconds from the row's last
///   sighting to the moment that side read it, on its own clock.
/// - `machine.list` `sync`: the last desired set this process sent and its
///   answer, kept in its memory (machines_owner/tail.rs `last_sync`); since
///   6.3.6 Node sends none and answers null.
///
/// - `machine.report` `cpuSpark` and `metricsState`: at `both` Node reads the
///   box's Prometheus itself; the controller answers as Node does when it
///   selects the metric (empty, `pending`) and fills it from its own history
///   reader (daily/direct.rs).
/// - `checkedAt` of the board's, the Mac's and a phone's or watch's lists
///   (`machine.report` `releases`, `macos`, `ios`;
///   `machines.accessory_system` `accessory.releases`): when that side read
///   the vendor, each through its own cache.
/// - A watch's `at` (`machine.report` `accessories[]`,
///   `machines.accessory_system` `accessory`): the moment of the read when
///   the phone's sample does not say when the watch was read.
///
/// - `nodes.provider_models` `error`, when both say a connected machine's
///   agent has not reported for some minutes: the minutes are counted on
///   each side's clock.
///
/// The ids whose replies hold them, and the keys masked to null before the
/// two replies are compared whole.
///
/// One explained difference, where Node is the one behind (2026-12-17): a
/// connected machine's `status.policy` (`machine.report`,
/// `claude.node_claude`, `machine.list` `machines[]`) is the policy the
/// machine holds, link/wire.rs `Policy`. Node reads it through a decoder
/// written before `runners`, `agent_pin` and the Lemonade policy's `pin`,
/// `wanted`, `always_on` and `allowed_origins` (lib/agent/status.ts
/// `policy`; generated/Policy.ts declares them all), and its `obj` drops what
/// it does not list, so the page never receives them; no page reads them.
/// Rust sends the document as the machine sent it. The comparison projects
/// Rust's reply onto the keys Node's decoder keeps (`NODE_POLICY`) before
/// the rest is compared; the reply itself is not cut.
///
/// And one order (2026-12-18): `league.match` `keys` is Node's `frameKeys`,
/// a GROUP BY with no ORDER BY, so its rows come in the order PostgreSQL's
/// hash aggregate leaves them, which no page relies on; Rust lists them by
/// kind and key. Both lists are put in that order before they are compared.
///
/// And two that follow Node's memory, not the data (2026-12-18). Node answers
/// a reader or a game it saw arrive from what it holds in memory, and one it
/// did not see (it arrived before Node started) from Postgres; Rust answers
/// the copy of Postgres until its own memory has the frame. So after either
/// side restarts, the two can tell the same row two ways:
///
/// - `aoe.now` `machines[].at`: the agent sends it to the second
///   (`…:12Z`); Node's memory keeps that text, a read of the row gives it as
///   `toISOString` (`…:12.000Z`). Equal when both name the same instant.
/// - `aoe.match` `lobby` and `map`: Node's memory keeps the agent's key
///   order, the row has jsonb's. Each object's keys are put in one order
///   before the two are compared.
pub(super) fn own_fields(id: &str, rust: &[u8], legacy: &[u8]) -> bool {
    if id == "league.match" {
        return match (keys_in_order(rust), keys_in_order(legacy)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
    }
    if id == "aoe.now" {
        return same_instants(rust, legacy);
    }
    if id == "aoe.match" {
        return match (lobby_in_order(rust), lobby_in_order(legacy)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
    }
    match node_policy_view(id, rust) {
        Some(projected) => {
            projected.as_bytes() == legacy || masked_fields(id, projected.as_bytes(), legacy)
        }
        None => masked_fields(id, rust, legacy),
    }
}
/// A `league.match` reply with `value.keys` sorted by kind, then key.
fn keys_in_order(body: &[u8]) -> Option<String> {
    let mut v = parse(std::str::from_utf8(body).ok()?)?;
    let J::Obj(f) = &mut v else { return None };
    let (_, value) = f.iter_mut().find(|(k, _)| *k == s16("value"))?;
    if let J::Obj(f) = value {
        if let Some((_, J::Arr(keys))) = f.iter_mut().find(|(k, _)| *k == s16("keys")) {
            let of = |k: &J, name: &str| match prop(Some(k), name) {
                Some(J::Str(s)) => s.clone(),
                _ => vec![],
            };
            keys.sort_by(|a, b| {
                of(a, "kind")
                    .cmp(&of(b, "kind"))
                    .then_with(|| of(a, "key").cmp(&of(b, "key")))
            });
        }
    }
    Some(stringify(Some(&v)))
}

/// `value` of a reply, mutably, when the reply is an object holding one.
fn value_of(v: &mut J) -> Option<&mut J> {
    let J::Obj(f) = v else { return None };
    f.iter_mut()
        .find(|(k, _)| *k == s16("value"))
        .map(|(_, v)| v)
}

/// Two `aoe.now` replies, alike but for `machines[].at` texts that name the
/// same instant: Rust's is given Node's spelling, and the two compared whole.
fn same_instants(rust: &[u8], legacy: &[u8]) -> bool {
    let read = |b: &[u8]| parse(std::str::from_utf8(b).ok()?);
    let (Some(mut r), Some(mut l)) = (read(rust), read(legacy)) else {
        return false;
    };
    fn machines(v: &mut J) -> Option<&mut Vec<J>> {
        let J::Obj(f) = value_of(v)? else { return None };
        match f.iter_mut().find(|(k, _)| *k == s16("machines")) {
            Some((_, J::Arr(m))) => Some(m),
            _ => None,
        }
    }
    let at = |m: &J| match prop(Some(m), "at") {
        Some(J::Str(s)) => String::from_utf16(s).ok(),
        _ => None,
    };
    let Some(theirs) = machines(&mut l).map(|m| m.iter().map(at).collect::<Vec<_>>()) else {
        return false;
    };
    let Some(ours) = machines(&mut r) else {
        return false;
    };
    if ours.len() != theirs.len() {
        return false;
    }
    for (a, y) in ours.iter_mut().zip(theirs) {
        let (Some(x), Some(y)) = (at(a), y) else {
            continue;
        };
        if x != y && micros(&x).is_some() && micros(&x) == micros(&y) {
            if let J::Obj(f) = a {
                if let Some((_, v)) = f.iter_mut().find(|(k, _)| *k == s16("at")) {
                    *v = J::Str(y.encode_utf16().collect());
                }
            }
        }
    }
    stringify(Some(&r)) == stringify(Some(&l))
}

/// Every object's keys under it in one order, depth first.
fn keys_sorted(v: &mut J) {
    match v {
        J::Obj(f) => {
            f.sort_by(|a, b| a.0.cmp(&b.0));
            f.iter_mut().for_each(|(_, v)| keys_sorted(v));
        }
        J::Arr(a) => a.iter_mut().for_each(keys_sorted),
        _ => {}
    }
}

/// An `aoe.match` reply with `value.lobby` and `value.map` in one key order.
fn lobby_in_order(body: &[u8]) -> Option<String> {
    let mut v = parse(std::str::from_utf8(body).ok()?)?;
    if let Some(J::Obj(f)) = value_of(&mut v) {
        for (k, v) in f.iter_mut() {
            if *k == s16("lobby") || *k == s16("map") {
                keys_sorted(v);
            }
        }
    }
    Some(stringify(Some(&v)))
}

/// The keys of a machine's policy Node's status decoder keeps, by level:
/// the policy's own, then under `providers`, then under `lemonade`.
const NODE_POLICY: [&[&str]; 3] = [
    &[
        "awake_hold",
        "claude_remote_control",
        "claude_workdir",
        "providers",
        "santree",
        "session_host",
    ],
    &["lemonade"],
    &["port"],
];
/// Rust's reply with every `status.policy` cut to `NODE_POLICY`, for the ids
/// that carry a machine's status; `None` for the others or a body that is no
/// JSON.
fn node_policy_view(id: &str, rust: &[u8]) -> Option<String> {
    fn keep(v: &mut J, level: usize) {
        let (J::Obj(fields), Some(keys)) = (v, NODE_POLICY.get(level)) else {
            return;
        };
        fields.retain(|(k, _)| keys.iter().any(|key| *k == s16(key)));
        for (_, child) in fields.iter_mut() {
            keep(child, level + 1);
        }
    }
    fn policy_of(status: &mut J) {
        if let J::Obj(f) = status {
            if let Some((_, p)) = f.iter_mut().find(|(k, _)| *k == s16("policy")) {
                keep(p, 0);
            }
        }
    }
    fn field<'a>(v: &'a mut J, key: &str) -> Option<&'a mut J> {
        match v {
            J::Obj(f) => f.iter_mut().find(|(k, _)| *k == s16(key)).map(|(_, v)| v),
            _ => None,
        }
    }
    let list = match id {
        "machine.report" | "claude.node_claude" => false,
        "machine.list" => true,
        _ => return None,
    };
    let mut v = parse(std::str::from_utf8(rust).ok()?)?;
    let value = field(&mut v, "value")?;
    if list {
        if let Some(J::Arr(machines)) = field(value, "machines") {
            for m in machines {
                if let Some(status) = field(m, "status") {
                    policy_of(status);
                }
            }
        }
    } else if let Some(status) = field(value, "status") {
        policy_of(status);
    }
    Some(stringify(Some(&v)))
}
fn masked_fields(id: &str, rust: &[u8], legacy: &[u8]) -> bool {
    if id == "nodes.provider_models" {
        const SILENT: &str = "its agent has not reported for ";
        let masked = |body: &[u8]| -> Option<String> {
            let mut v = parse(std::str::from_utf8(body).ok()?)?;
            let J::Obj(f) = &mut v else { return None };
            let (_, value) = f.iter_mut().find(|(k, _)| *k == s16("value"))?;
            let J::Obj(f) = value else { return None };
            let (_, error) = f.iter_mut().find(|(k, _)| *k == s16("error"))?;
            match error {
                J::Str(s) if String::from_utf16_lossy(s).starts_with(SILENT) => *error = J::Null,
                _ => return None,
            }
            Some(stringify(Some(&v)))
        };
        return matches!((masked(rust), masked(legacy)), (Some(a), Some(b)) if a == b);
    }
    let paths: &[&[&str]] = match id {
        "machine.report" => &[
            &["node", "lastSeenAgo"],
            &["cpuSpark"],
            &["metricsState"],
            &["releases", "checkedAt"],
            &["macos", "checkedAt"],
            &["ios", "checkedAt"],
            &["accessories", "[]", "at"],
        ],
        "machines.accessory_system" => &[
            &["phone", "lastSeenAgo"],
            &["accessory", "at"],
            &["accessory", "releases", "checkedAt"],
        ],
        _ => &[],
    };
    if !paths.is_empty() {
        let masked = |body: &[u8]| -> Option<String> {
            let mut v = parse(std::str::from_utf8(body).ok()?)?;
            if let J::Obj(f) = &mut v {
                if let Some((_, value)) = f.iter_mut().find(|(k, _)| *k == s16("value")) {
                    for path in paths {
                        mask_path(value, path);
                    }
                }
            }
            Some(stringify(Some(&v)))
        };
        return matches!((masked(rust), masked(legacy)), (Some(a), Some(b)) if a == b);
    }
    let keys: &[&str] = match id {
        "machines.machine_nodes" | "claude.node_claude" => &["lastSeenAgo"],
        "machine.list" => &["lastSeenAgo", "sync"],
        _ => return false,
    };
    let masked = |body: &[u8]| -> Option<String> {
        let mut v = parse(std::str::from_utf8(body).ok()?)?;
        mask(&mut v, keys, 0);
        Some(stringify(Some(&v)))
    };
    matches!((masked(rust), masked(legacy)), (Some(a), Some(b)) if a == b)
}
/// One listed field by its path below the envelope's value (`[]`: every
/// item): set to null where it is; `metricsState`, which one side writes and
/// the other does not, is taken out of both.
fn mask_path(v: &mut J, path: &[&str]) {
    let Some((head, rest)) = path.split_first() else {
        return;
    };
    match v {
        J::Arr(items) if *head == "[]" => items.iter_mut().for_each(|v| mask_path(v, rest)),
        J::Obj(fields) if rest.is_empty() && *head == "metricsState" => {
            fields.retain(|(k, _)| *k != s16(head));
        }
        J::Obj(fields) => {
            if let Some((_, v)) = fields.iter_mut().find(|(k, _)| *k == s16(head)) {
                if rest.is_empty() {
                    *v = J::Null;
                } else {
                    mask_path(v, rest);
                }
            }
        }
        _ => {}
    }
}
/// The listed keys of the envelope's value: `sync` at the top, `lastSeenAgo`
/// on a machine row wherever it sits (`value[]`, `value.node`,
/// `value.machines[].node`).
fn mask(v: &mut J, keys: &[&str], depth: usize) {
    if depth > 4 {
        return;
    }
    match v {
        J::Obj(fields) => {
            for (k, v) in fields.iter_mut() {
                if keys.iter().any(|key| *k == s16(key)) {
                    *v = J::Null;
                } else {
                    mask(v, keys, depth + 1);
                }
            }
        }
        J::Arr(items) => items.iter_mut().for_each(|v| mask(v, keys, depth + 1)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::super::machines::{Fake, FAKE};
    use super::super::operations::envelope;
    use super::*;
    use daedalus_store::history::Checkpoint;
    use std::path::Path;

    fn fixture() -> Value {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("src/service/web/fixtures/nodes.json");
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }
    fn api_error(code: &Value, msg: &Value) -> ApiError {
        serde_json::from_value(serde_json::json!({ "code": code, "msg": msg })).unwrap()
    }
    /// The feed reader as the recorder played it: each request Node made,
    /// with the reply it got (`null` for none). A request the case does not
    /// hold is a question Node never asked, so it fails the case.
    fn vendor_fake(
        calls: Value,
    ) -> impl Fn(&daedalus_queries::release::wire::Request) -> Option<String> {
        let calls = calls.as_array().cloned().unwrap_or_default();
        move |request| {
            let asked = serde_json::to_value(request).unwrap();
            let call = calls
                .iter()
                .find(|c| c["request"] == asked)
                .unwrap_or_else(|| panic!("a feed question Node never asked: {asked}"));
            call["reply"].as_str().map(str::to_owned)
        }
    }
    /// The controller as the recorder played it: an answer per method, per
    /// machine for `nodes.get`, and `unsupported` for a method the case
    /// does not name.
    fn controller(answers: Value) -> impl Fn(&ApiRequest) -> Result<Box<RawValue>, ApiError> {
        move |request| {
            let (method, id) = match request {
                ApiRequest::NodesList => ("nodes.list", None),
                ApiRequest::SystemInfo => ("system.info", None),
                ApiRequest::SantreeStatus => ("santree.status", None),
                ApiRequest::MachinesUnknown => ("machines.unknown", None),
                ApiRequest::NodesGet(g) => ("nodes.get", Some(g.id.clone())),
                ApiRequest::NodesClaude(n) => ("nodes.claude", Some(n.id.clone())),
                ApiRequest::NodesClaudeRoster(n) => ("nodes.claude_roster", Some(n.id.clone())),
                ApiRequest::NodesProviders(n) => ("nodes.providers", Some(n.id.clone())),
                other => panic!("an unexpected call: {other:?}"),
            };
            let Some(a) = answers.get(method) else {
                return Err(api_error(
                    &"unsupported".into(),
                    &format!("no {method} in this case").into(),
                ));
            };
            let a = if a.get("ok").is_some() || a.get("err").is_some() {
                a.clone()
            } else {
                a.get(id.unwrap_or_default())
                    .cloned()
                    .unwrap_or(serde_json::json!({ "err": ["not_found", "no such machine"] }))
            };
            match a["ok"].as_str() {
                Some(ok) => Ok(RawValue::from_string(ok.into()).unwrap()),
                None => Err(api_error(&a["err"][0], &a["err"][1])),
            }
        }
    }

    #[tokio::test]
    async fn the_nodes_reads_answer_as_node() {
        let f = fixture();
        let request = f["requestId"].as_str().unwrap();
        let dir = std::env::temp_dir().join(format!("nodes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("core.sqlite");
        let images: Vec<&str> = f["images"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i.as_str().unwrap())
            .collect();
        // The machines are the registry's (6.3.6): the history copy holds
        // none of them.
        let mut store = daedalus_store::Store::open(&file).unwrap();
        store
            .seed_history(
                Checkpoint {
                    epoch: [2; 16],
                    position: 1,
                },
                &[],
            )
            .unwrap();
        crate::controller::decisions::exec::mirror::registry_for_tests(&mut store, &images)
            .unwrap();
        drop(store);
        let dhcp = dir.join("hosts");
        std::fs::write(&dhcp, f["dhcp"].as_str().unwrap()).unwrap();

        let cases = f["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 67);
        for (n, case) in cases.iter().enumerate() {
            let (op, name) = (case["op"].as_str().unwrap(), case["name"].as_str().unwrap());
            let root = dir.join(format!("case-{n}"));
            let (site, export) = (root.join("site"), root.join("export"));
            std::fs::create_dir_all(&site).unwrap();
            std::fs::create_dir_all(&export).unwrap();
            if let Some(domain) = case["lanDomain"].as_str() {
                let network = serde_json::json!({
                    "daedalusExport": 1, "schemaVersion": 1, "generatedAt": "x",
                    "data": { "lanDomain": domain },
                });
                std::fs::write(export.join("network.json"), network.to_string()).unwrap();
            }
            match &case["committed"] {
                Value::String(s) if s == "dir" => {
                    std::fs::create_dir(site.join("nodes.json")).unwrap()
                }
                Value::String(s) => std::fs::write(site.join("nodes.json"), s).unwrap(),
                _ => {}
            }
            if let Some(e) = case["export"].as_str() {
                std::fs::write(export.join("nodes.json"), e).unwrap();
            }
            let boards = root.join("boards");
            std::fs::create_dir_all(&boards).unwrap();
            if let Some(files) = case["boards"].as_object() {
                for (file, text) in files {
                    std::fs::write(boards.join(file), text.as_str().unwrap()).unwrap();
                }
            }
            let env = Env {
                site: Some(site),
                export: Some(export),
                dhcp: Some(dhcp.clone()),
                can_pair: case["canPair"].as_bool().unwrap_or(true),
                feeds: None,
                boards: Some(boards),
            };
            let input = case.get("input").cloned().unwrap_or(Value::Null);
            let fake = Fake {
                answer: Box::new(controller(case["answers"].clone())),
                vendor: Box::new(vendor_fake(case["vendor"].clone())),
                store: file.clone(),
            };
            let reply = FAKE
                .scope(fake, async {
                    match op {
                        "machines.machine_nodes" => machine_nodes(&env, input).await,
                        "machine.list" => machine_list(&env, input).await,
                        "claude.node_claude" => node_claude(&env, input).await,
                        "nodes.nodes_change" => nodes_change(&env, input).await,
                        "machine.report" => system::machine_report(&env, input).await,
                        "machines.accessory_system" => system::accessory_system(&env, input).await,
                        "nodes.provider_models" => models::provider_models(&env, input).await,
                        other => panic!("{other}"),
                    }
                })
                .await;
            let Some(node) = case["reply"].as_str() else {
                assert!(reply.is_err(), "{op} {name}: Node failed, Rust answered");
                continue;
            };
            let node = node.as_bytes();
            let rust = envelope(
                request,
                &reply.unwrap_or_else(|e| panic!("{op} {name}: {e:?}")),
            )
            .unwrap();
            // The fixture is Node reading Postgres's `nodes` (jsonb's key
            // order inside `policy` and `device`); the registry keeps each
            // image as serde writes it (keys sorted), and both sides read
            // the registry since 6.3.5. An object's key order means
            // nothing, so a row may differ in it alone.
            let sorted = |b: &[u8]| {
                serde_json::from_slice::<Value>(b)
                    .and_then(|v| serde_json::to_vec(&v))
                    .unwrap_or_default()
            };
            assert!(
                rust == node
                    || own_fields(op, &rust, node)
                    || own_fields(op, &sorted(&rust), &sorted(node)),
                "{op} {name}\nrust {}\nnode {}",
                String::from_utf8_lossy(&rust),
                String::from_utf8_lossy(node),
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_nodes_file_reads_at_schema_1_or_2_with_its_bindings_checked() {
        let read = |t: &str| parse_nodes_file(&parse(t).unwrap()).map(|n| n.len());
        let node = r#"{"id":"a1","name":"pc","os":"linux","providers":{"lemonade":{"port":1}}}"#;
        let bound = |b: &str| format!(r#"{{"schemaVersion":2,"nodes":[{node}],"bindings":{b}}}"#);
        let chat = |m: &str, r: &str| {
            format!(r#"{{"chat":{{"machine":{m},"kind":"lemonade","model":"q","revision":{r}}}}}"#)
        };
        assert_eq!(
            read(&format!(r#"{{"schemaVersion":1,"nodes":[{node}]}}"#)),
            Some(1)
        );
        assert_eq!(read(&bound("{}")), Some(1));
        for m in [r#""a1""#, r#""box""#, "null"] {
            assert_eq!(read(&bound(&chat(m, "2"))), Some(1), "{m}");
        }
        for bad in [
            r#"{"schemaVersion":1,"nodes":[],"bindings":{}}"#.to_owned(),
            r#"{"schemaVersion":2,"nodes":[]}"#.to_owned(),
            r#"{"schemaVersion":3,"nodes":[],"bindings":{}}"#.to_owned(),
            bound(&chat(r#""b2""#, "1")),
            bound(&chat(r#""a1""#, "0")),
            bound(&chat("1", "1")),
            bound(r#"{"Chat":{"machine":null,"kind":"k","model":"m","revision":1}}"#),
            bound(r#"{"chat":{"machine":null,"model":"m","revision":1}}"#),
        ] {
            assert_eq!(read(&bad), None, "{bad}");
        }
    }

    #[test]
    fn household_lines_read_as_node_reads_them() {
        let macs = macs_of(
            "# x\n AA:bb:cc:00:11:22, phone\n\nzz:01\ndhcp-host=de:ad:be:ef:00:02\n#de:ad:be:ef:00:01\n",
        );
        assert_eq!(macs, HashSet::from(["aa:bb:cc:00:11:22".to_owned()]));
    }

    #[test]
    fn collation_sorts_as_node_sorts() {
        let want: Vec<String> = serde_json::from_value(fixture()["collation"].clone()).unwrap();
        let mut names = want.clone();
        names.sort();
        names.reverse();
        names.sort_by(|a, b| locale_cmp(a, b));
        assert_eq!(names, want);
    }

    #[test]
    fn a_network_file_with_a_wrong_shape_has_no_domain() {
        let read = |v: Value| network_facts(Some(&v));
        assert_eq!(
            read(serde_json::json!({ "lanDomain": "home.arpa" })),
            Some("home.arpa".into())
        );
        assert_eq!(read(serde_json::json!({})), Some(String::new()));
        assert_eq!(
            read(serde_json::json!({ "lanDomain": "x", "dnsUpstreams": [1] })),
            None
        );
        assert_eq!(
            read(serde_json::json!({ "dhcp": { "active": "yes" } })),
            None
        );
    }

    #[test]
    fn a_policy_key_node_s_decoder_drops_is_an_explained_difference() {
        let node = br#"{"version":1,"requestId":"r","value":{"status":{"policy":{"awake_hold":true,"providers":{"lemonade":{"port":13305}}}}}}"#;
        let rust = br#"{"version":1,"requestId":"r","value":{"status":{"policy":{"awake_hold":true,"providers":{"lemonade":{"port":13305,"allowed_origins":["x"]}},"runners":true,"agent_pin":null}}}}"#;
        assert!(own_fields("machine.report", rust, node));
        assert!(own_fields("claude.node_claude", rust, node));
        // A key Node keeps still counts.
        let moved = br#"{"version":1,"requestId":"r","value":{"status":{"policy":{"awake_hold":false,"providers":{"lemonade":{"port":13305}}}}}}"#;
        assert!(!own_fields("machine.report", moved, node));
        // Only where a machine's status is: elsewhere the keys are compared.
        assert!(!own_fields("machines.machine_nodes", rust, node));
        let list = |s: &str| {
            format!(
                r#"{{"version":1,"requestId":"r","value":{{"machines":[{{"status":null}},{{"status":{s}}}],"sync":null}}}}"#
            )
        };
        let (node_s, rust_s) = (
            r#"{"policy":{"santree":false}}"#,
            r#"{"policy":{"santree":false,"runners":false}}"#,
        );
        assert!(own_fields(
            "machine.list",
            list(rust_s).as_bytes(),
            list(node_s).as_bytes()
        ));
    }

    #[test]
    fn league_match_keys_are_compared_in_one_order() {
        let body = |keys: &str| {
            format!(r#"{{"version":1,"requestId":"r","value":{{"game":1,"keys":[{keys}]}}}}"#)
        };
        let live = r#"{"kind":"live","key":"live","count":3,"bytes":90}"#;
        let shot = r#"{"kind":"screen","key":"minimap","count":2,"bytes":null}"#;
        let rust = body(&format!("{live},{shot}"));
        let node = body(&format!("{shot},{live}"));
        assert!(own_fields("league.match", rust.as_bytes(), node.as_bytes()));
        let fewer = body(&format!(
            "{shot},{}",
            live.replace("\"count\":3", "\"count\":2")
        ));
        assert!(!own_fields(
            "league.match",
            rust.as_bytes(),
            fewer.as_bytes()
        ));
        // Any other id keeps its order.
        assert!(!own_fields(
            "machine.list",
            rust.as_bytes(),
            node.as_bytes()
        ));
    }

    #[test]
    fn aoe_now_compares_reader_times_as_instants() {
        let body = |at: &str, found: bool| {
            format!(
                r#"{{"version":1,"requestId":"r","value":{{"machines":[{{"id":"a","at":"{at}","found":{found}}}]}}}}"#
            )
        };
        let node = body("2026-12-18T00:05:12Z", true);
        let rust = body("2026-12-18T00:05:12.000Z", true);
        assert!(own_fields("aoe.now", rust.as_bytes(), node.as_bytes()));
        let later = body("2026-12-18T00:05:13.000Z", true);
        assert!(!own_fields("aoe.now", later.as_bytes(), node.as_bytes()));
        let other = body("2026-12-18T00:05:12.000Z", false);
        assert!(!own_fields("aoe.now", other.as_bytes(), node.as_bytes()));
    }

    #[test]
    fn aoe_match_compares_the_lobby_in_one_key_order() {
        let body = |lobby: &str, keys: &str| {
            format!(
                r#"{{"version":1,"requestId":"r","value":{{"lobby":{lobby},"map":{{"w":1,"h":2}},"keys":{keys}}}}}"#
            )
        };
        let node = body(r#"{"speed":1.5,"players":[{"name":"x","civ":2}]}"#, "[1,2]");
        let rust = body(r#"{"players":[{"civ":2,"name":"x"}],"speed":1.5}"#, "[1,2]");
        assert!(own_fields("aoe.match", rust.as_bytes(), node.as_bytes()));
        let other = body(r#"{"players":[{"civ":3,"name":"x"}],"speed":1.5}"#, "[1,2]");
        assert!(!own_fields("aoe.match", other.as_bytes(), node.as_bytes()));
        // Outside the lobby and the map, order still counts.
        let moved = body(r#"{"players":[{"civ":2,"name":"x"}],"speed":1.5}"#, "[2,1]");
        assert!(!own_fields("aoe.match", moved.as_bytes(), node.as_bytes()));
    }
}
