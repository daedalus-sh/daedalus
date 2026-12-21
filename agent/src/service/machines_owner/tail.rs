//! 6.3.6: what the app still did around a machine, done by the controller.
//! Until this wave four pieces of the app's machine code ran beside Rust's
//! ownership: the minute loop that kept each machine's last-known facts and
//! the DHCP lines, the `nodes.policy_request` and `nodes.left` events, and
//! the machine-steps door the decisions handed their tail to. All four are
//! here now, on the registry, and the app keeps none of them:
//!
//! - **The desired set** (`sync_desired`): every row of the registry, as
//!   `nodes.set_desired` takes it (controller/roster/desired.rs), sent by
//!   the controller to itself. Sent when it differs from the last set sent
//!   (each owner tick, so a restart sends it at once), and always when a
//!   decision asks for it now. After each set that changed, site/nodes.json
//!   follows (`request_nodes_file`).
//! - **What follows a decision** (`after_decision`): the DHCP lines, the
//!   desired set, a gateway sync asked for.
//! - **The minute's observation** (`observe`): what the link saw of each
//!   approved machine into its row (`observed`), a phone's own facts
//!   (`device`), the DHCP lines when an address, a MAC or a name moved.
//! - **The machine's own requests** (`start_events`): a settings request
//!   writes the keys it names (`policy_request`); a log-out forgets the
//!   machine as the Forget decision does, its row with it (`left`).
//! - **The rest of the door**: the runner release (`refresh_runner_pins`),
//!   the session host's restart (`restart_session_host`) and the
//!   `providers.box` setting (`write_setting`).
//!
//! The DHCP lines and the setting are still handed to their owners (the
//! root helper's `nodes-dhcp`, the app's `settings` row through the
//! machines role's one write function, machines-writer.sh): what moved is
//! who decides them.
use crate::api::wire::{ApiRequest, NodeGet, NodesTableRow, NodesWriteFile, RootRun, SetDesired};
use crate::controller::api::Api;
use crate::controller::decisions::exec::{door, mirror::Sql};
use anyhow::{bail, ensure, Context, Result};
use daedalus_store::{
    ownership::{
        machines::{Image, Owner},
        Executor, Fence,
    },
    Store,
};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::Duration;

fn text<'a>(i: &'a Image, k: &str) -> Option<&'a str> {
    i.get(k).and_then(Value::as_str)
}

fn approved(i: &Image) -> bool {
    text(i, "state") == Some("approved")
}

fn light(i: &Image) -> bool {
    matches!(text(i, "os"), Some("ios" | "ipados"))
}

fn policy(i: &Image) -> Option<&Map<String, Value>> {
    i.get("policy").and_then(Value::as_object)
}

/// `netNameOf`: the policy's label, else the hostname's slug.
fn net_name(i: &Image) -> String {
    match policy(i).and_then(|p| p.get("name")) {
        Some(Value::String(s)) => s.clone(),
        _ => crate::controller::roster::slug(text(i, "hostname").unwrap_or("")),
    }
}

fn store_file() -> Result<PathBuf> {
    std::env::var_os("DAEDALUS_CONTROLLER_STORE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .context("the controller keeps no store")
}

/// The store and the owner's fence, while Rust owns the machines and no
/// handoff pauses them; None otherwise (nothing is written then).
fn owned() -> Result<Option<(Store, Owner)>> {
    let store = Store::open(&store_file()?)?;
    let Some(owner) = store.machines_owner()? else {
        return Ok(None);
    };
    if owner.executor != Executor::Rust || owner.paused {
        return Ok(None);
    }
    Ok(Some((store, owner)))
}

/// One write through the machines door (decisions/exec/door.rs) under the
/// owner's fence, as `principal` (the controller's own, or the machine's).
fn door_write(
    store: &mut Store,
    fence: Fence<'_>,
    principal: &str,
    kind: &str,
    input: &Value,
) -> Result<Value> {
    use rand_core::{OsRng, RngCore};
    let mut key = [0u8; 16];
    OsRng.fill_bytes(&mut key);
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
    let call = door::Call {
        fence,
        principal,
        key: &hex::encode(key),
        now: &now,
    };
    door::write(store, &call, kind, input)
}

fn call(api: &Api, request: ApiRequest) -> Result<Value> {
    let raw = api
        .call(request)
        .map_err(|e| anyhow::anyhow!("{}", e.msg))?;
    Ok(serde_json::from_str(raw.get())?)
}

/// `rootAnswerText`: the helper's words, else the verb and its outcome.
fn root_answer_text(a: &Value, what: &str) -> String {
    match a["detail"].as_str() {
        Some(d) if !d.is_empty() => d.to_owned(),
        _ => format!("{what} {}", a["outcome"].as_str().unwrap_or("failed")),
    }
}

// ── the desired set ─────────────────────────────────────────────────────────

/// A registry row as the roster's `Record` reads it: the columns by their
/// camelCase names. The device facts are left out: the set never reads them.
pub(super) fn record_of(i: &Image) -> Result<crate::controller::roster::Record> {
    const COLUMNS: [(&str, &str); 17] = [
        ("id", "id"),
        ("public_key", "publicKey"),
        ("state", "state"),
        ("hostname", "hostname"),
        ("os", "os"),
        ("arch", "arch"),
        ("agent_version", "agentVersion"),
        ("mac", "mac"),
        ("lan_ip", "lanIp"),
        ("first_seen_at", "firstSeenAt"),
        ("last_seen_at", "lastSeenAt"),
        ("approved_at", "approvedAt"),
        ("approved_by", "approvedBy"),
        ("revoked_at", "revokedAt"),
        ("policy", "policy"),
        ("policy_changed_by", "policyChangedBy"),
        ("policy_changed_at", "policyChangedAt"),
    ];
    let mut o = Map::new();
    for (column, name) in COLUMNS {
        o.insert(name.into(), i.get(column).cloned().unwrap_or(Value::Null));
    }
    serde_json::from_value(Value::Object(o)).context("a registry row the set cannot read")
}

/// The whole set, from every row: refused whole when one row is invalid,
/// since a partial set would revoke the machines it leaves out.
pub(super) fn desired_from(images: &[Image], lan: &str, base: &str) -> Result<SetDesired> {
    let records = images.iter().map(record_of).collect::<Result<Vec<_>>>()?;
    crate::controller::roster::desired::set(records, lan, base).map_err(|e| anyhow::anyhow!(e))
}

/// The LAN's domain the export publishes (`network.json`), `lan` when none:
/// the pages' own reading (web/nodes.rs `lan_domain`), on this thread.
fn lan_domain() -> Result<String> {
    let export = std::env::var_os("DAEDALUS_CONTROLLER_EXPORT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    Ok(rt.block_on(crate::service::web::nodes::lan_domain(export.as_deref())))
}

/// The domain the box's web apps sit under (site.json `identity.baseDomain`).
fn base_domain() -> Result<String> {
    let site = site_dir().context("no site directory")?;
    let v: Value = serde_json::from_slice(&std::fs::read(site.join("site.json"))?)?;
    v["identity"]["baseDomain"]
        .as_str()
        .filter(|d| !d.is_empty())
        .map(str::to_owned)
        .context("site.json names no base domain")
}

fn site_dir() -> Option<PathBuf> {
    std::env::var_os("DAEDALUS_CONTROLLER_SITE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The last set the controller took, and the lock that keeps two sends from
/// racing: the set is read and sent under it, so the last sent is the last read.
static DESIRED: Mutex<Option<SetDesired>> = Mutex::new(None);

/// Send the registry's set: always with `force` (`syncDesired`: every decision,
/// request and moved address), and on the owner's tick only when it differs
/// from the last one sent, which a restart has none of. True when sent.
/// Nothing while Rust does not own the machines.
pub(in crate::service) fn sync_desired(api: &Api, force: bool) -> Result<bool> {
    let mut last = DESIRED.lock().unwrap_or_else(|e| e.into_inner());
    let Some((store, _)) = owned()? else {
        return Ok(false);
    };
    let images = store.machines()?;
    drop(store);
    let set = desired_from(&images, &lan_domain()?, &base_domain()?)?;
    if !force && last.as_ref() == Some(&set) {
        return Ok(false);
    }
    let sent = sent_of(&images);
    let at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let answer = call(api, ApiRequest::NodesSetDesired(set.clone()));
    // site/nodes.json follows the same table, whatever the answer.
    request_nodes_file();
    let (answer, error) = match &answer {
        Ok(a) => (a.clone(), Value::Null),
        Err(e) => (Value::Null, json!(format!("{e:#}"))),
    };
    let record = json!({"at": at, "sent": sent, "skipped": [], "answer": answer, "error": error});
    tracing::info!(sync = %record, "controller: set_desired");
    *LAST_SYNC.lock().unwrap_or_else(|e| e.into_inner()) = Some(record);
    ensure!(
        error.is_null(),
        "nodes.set_desired: {}",
        error.as_str().unwrap_or("")
    );
    *last = Some(set);
    Ok(true)
}

/// Each row's id and state, by id: what a set sends (`DesiredSync.sent`).
pub(super) fn sent_of(images: &[Image]) -> Vec<Value> {
    let mut sent: Vec<(&str, &str)> = images
        .iter()
        .map(|i| {
            let state = if approved(i) { "approved" } else { "revoked" };
            (text(i, "id").unwrap_or(""), state)
        })
        .collect();
    sent.sort();
    sent.into_iter()
        .map(|(id, state)| json!({"id": id, "state": state}))
        .collect()
}

/// The last set sent and how the controller answered (`DesiredSync`), for
/// Settings › Machines' "keys handed over" (web/nodes.rs `machine.list`).
static LAST_SYNC: Mutex<Option<Value>> = Mutex::new(None);

pub(in crate::service) fn last_sync() -> Value {
    LAST_SYNC
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or(Value::Null)
}

// ── site/nodes.json ─────────────────────────────────────────────────────────

static NODES_FILE: OnceLock<mpsc::SyncSender<()>> = OnceLock::new();

/// A nodes-file sync, not awaited: queued once however often it is asked,
/// and run on its own thread, since the commit may wait on the rebuild lock.
pub(in crate::service) fn request_nodes_file() {
    let tx = NODES_FILE.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<()>(1);
        let _ = std::thread::Builder::new()
            .name("nodes-file".into())
            .spawn(move || {
                for () in rx {
                    if let Err(e) = sync_nodes_file() {
                        tracing::warn!(error = %format!("{e:#}"), "nodes-file: not written");
                    }
                }
            });
        tx
    });
    // Full: one is queued already, and it reads the rows afresh.
    let _ = tx.try_send(());
}

/// `syncNodesFile`: the base read BEFORE the rows, three tries while `stale`.
fn sync_nodes_file() -> Result<()> {
    use daedalus_controller_core::nodes_file::base_of;
    let api = crate::service::web::machines::api().context("no controller API yet")?;
    let site = site_dir().context("no site directory")?;
    for _ in 0..3 {
        let committed = match std::fs::read(site.join("nodes.json")) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => bail!("site/nodes.json cannot be read: {e}"),
        };
        let base = base_of(committed.as_deref());
        let Some((store, _)) = owned()? else {
            return Ok(());
        };
        let rows = store
            .machines()?
            .iter()
            .map(|i| NodesTableRow {
                id: text(i, "id").unwrap_or("").to_owned(),
                state: text(i, "state").unwrap_or("").to_owned(),
                os: text(i, "os").unwrap_or("").to_owned(),
                hostname: text(i, "hostname").unwrap_or("").to_owned(),
                policy: i.get("policy").cloned().unwrap_or(Value::Null),
            })
            .collect();
        drop(store);
        let answer = call(
            &api,
            ApiRequest::NodesWriteFile(NodesWriteFile {
                rows,
                base,
                actor: "daedalus".into(),
                // No new binding: the controller carries the committed ones (K3, 6.6.6).
                bind: None,
            }),
        )?;
        let outcome = answer["outcome"].as_str().unwrap_or("").to_owned();
        tracing::info!(%outcome, commit = %answer["commit"], "nodes-file");
        if outcome != "stale" {
            return Ok(());
        }
    }
    Ok(())
}

// ── the DHCP lines ──────────────────────────────────────────────────────────

/// The MACs a dnsmasq hostsfile names, lowercased; comments and blanks skipped.
pub(super) fn macs_of(text: &str) -> BTreeSet<String> {
    let mac = |f: &str| {
        f.len() == 17
            && f.split(':').count() == 6
            && f.split(':')
                .all(|b| b.len() == 2 && b.bytes().all(|c| c.is_ascii_hexdigit()))
    };
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .flat_map(|l| l.split(','))
        .map(|f| f.trim().to_ascii_lowercase())
        .filter(|f| mac(f))
        .collect()
}

/// One `dhcp-host` line per approved row with a MAC the household file does
/// not name: `<MAC>,<name>`, or `<MAC>,<IPv4>,<name>` when its policy pins
/// the address. Sorted by id; empty when there is none.
pub(super) fn dhcp_document(images: &[Image], household: &BTreeSet<String>) -> String {
    let mut lines: Vec<(String, String)> = images
        .iter()
        .filter(|i| approved(i))
        .filter_map(|i| {
            let mac = text(i, "mac")?;
            if household.contains(&mac.to_ascii_lowercase()) {
                return None;
            }
            let pinned = policy(i).and_then(|p| p.get("pinAddress")) == Some(&Value::Bool(true));
            let name = net_name(i);
            let line = match text(i, "lan_ip").filter(|_| pinned) {
                Some(ip) => format!("{mac},{ip},{name}"),
                None => format!("{mac},{name}"),
            };
            Some((text(i, "id").unwrap_or("").to_owned(), line))
        })
        .collect();
    lines.sort();
    if lines.is_empty() {
        return String::new();
    }
    let mut out = lines
        .into_iter()
        .map(|(_, l)| l)
        .collect::<Vec<_>>()
        .join("\n");
    out.push('\n');
    out
}

/// The lines the host kept from the last run (root's, read-only here).
fn kept_path() -> Option<PathBuf> {
    std::env::var_os("DAEDALUS_NODES_DHCP_KEPT")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn dhcp_missing() -> bool {
    kept_path().is_some_and(|p| !p.exists())
}

/// Hand the lines to the root helper's `nodes-dhcp`, unless it keeps exactly
/// them already: each run reloads pi-hole for the whole house. True when they
/// were handed over. A MAC the household's reservations name is theirs; no
/// file to read is no reservation (`householdMacs`).
pub(in crate::service) fn publish_dhcp(api: &Api) -> Result<bool> {
    let Some(kept) = kept_path() else {
        return Ok(false);
    };
    let household = match std::env::var_os("DAEDALUS_CONTROLLER_DHCP_HOSTS") {
        Some(p) => std::fs::read_to_string(p)
            .map(|t| macs_of(&t))
            .unwrap_or_default(),
        None => BTreeSet::new(),
    };
    let Some((store, _)) = owned()? else {
        return Ok(false);
    };
    let body = dhcp_document(&store.machines()?, &household);
    drop(store);
    if std::fs::read_to_string(&kept).ok().as_deref() == Some(body.as_str()) {
        return Ok(false);
    }
    let answer = call(
        api,
        ApiRequest::RootRun(RootRun {
            verb: "nodes-dhcp".into(),
            selectors: Default::default(),
            payload: Some(body),
            detach: None,
        }),
    )?;
    if answer["outcome"] != "done" {
        bail!("{}", root_answer_text(&answer, "nodes-dhcp"));
    }
    Ok(true)
}

/// What follows every decision and policy save: the DHCP lines, the desired
/// set, and a gateway sync asked for. Logged, never failed: the lines and
/// the set are consequences, not the act.
pub(in crate::service) fn after_decision(api: &Api) {
    if let Err(e) = publish_dhcp(api) {
        tracing::warn!(error = %format!("{e:#}"), "dhcp hosts not written");
    }
    if let Err(e) = sync_desired(api, true) {
        tracing::warn!(error = %format!("{e:#}"), "nodes: the desired set not sent");
    }
    crate::controller::decisions::exec::gateway::request();
}

// ── the minute's observation ────────────────────────────────────────────────

/// Columns a sighting moves, by their registry names: what the link saw
/// (`nodes.list`) that the row does not say yet. Only from a summary that
/// carries the hello; a field the machine did not report keeps the row's.
pub(super) fn observed(i: &Image, seen: &Value) -> Option<Map<String, Value>> {
    let hostname = seen["hostname"].as_str()?;
    let mut out = Map::new();
    if text(i, "hostname") != Some(hostname) {
        out.insert("hostname".into(), json!(hostname));
    }
    for (column, field) in [
        ("os", "os"),
        ("arch", "arch"),
        ("agent_version", "agent_version"),
        ("mac", "mac"),
        ("lan_ip", "lan_ip"),
    ] {
        if let Some(v) = seen[field].as_str() {
            if text(i, column) != Some(v) {
                out.insert(column.into(), json!(v));
            }
        }
    }
    let at = |v: Option<&str>| v.and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok());
    if let Some(last) = at(seen["last_seen"].as_str()) {
        if at(text(i, "last_seen_at")).is_none_or(|row| last > row) {
            out.insert("last_seen_at".into(), seen["last_seen"].clone());
        }
    }
    (!out.is_empty()).then_some(out)
}

/// A watch's "watchOS 26.1" → "26.1".
fn bare_version(v: &Value) -> Value {
    let s = v.as_str().unwrap_or("");
    let s = s
        .strip_prefix("watchOS ")
        .or_else(|| s.strip_prefix("watchos "))
        .unwrap_or(s)
        .trim();
    if s.is_empty() {
        Value::Null
    } else {
        json!(s)
    }
}

fn or_prior(now: &Value, prior: Option<&Value>) -> Value {
    if now.is_null() {
        prior.cloned().unwrap_or(Value::Null)
    } else {
        now.clone()
    }
}

/// The watches of one telemetry sample (`accessoriesOf`).
fn accessories_of(t: &Value, at: &str) -> Value {
    let list = t["accessories"].as_array().cloned().unwrap_or_default();
    Value::Array(
        list.iter()
            .filter(|a| a["kind"] == "watch")
            .map(|a| {
                let storage = if a["storage_total_bytes"].is_null() && a["storage_free_bytes"].is_null() {
                    Value::Null
                } else {
                    json!({"totalBytes": a["storage_total_bytes"], "freeBytes": a["storage_free_bytes"]})
                };
                let battery = if a["battery"].is_null() {
                    Value::Null
                } else {
                    json!({"percent": a["battery"]["percent"], "charging": a["battery"]["charging"]})
                };
                let sampled = a["sampled_at"]
                    .as_str()
                    .filter(|s| chrono::DateTime::parse_from_rfc3339(s).is_ok());
                json!({
                    "kind": "watch",
                    "name": a["name"],
                    "model": a["model"],
                    "osVersion": bare_version(&a["os_version"]),
                    "osBuild": a["os_build"],
                    "battery": battery,
                    "storage": storage,
                    "at": sampled.unwrap_or(at),
                })
            })
            .collect(),
    )
}

/// `deviceFactsFrom`: what a phone's detail says, over what its row kept; a
/// field it did not report this time keeps its last value, but for the
/// accessories, which a sample lists whole. None when there is nothing new.
pub(super) fn device_facts(d: &Value, prior: Option<&Value>, at: &str) -> Option<Value> {
    let s = &d["status"];
    let t = &d["telemetry"];
    if s.is_null() && t.is_null() {
        return None;
    }
    let p = |k: &str| prior.and_then(|p| p.get(k)).filter(|v| !v.is_null());
    // The volume the storage figure is about: its largest, the first of equals.
    let disk = t["disks"].as_array().and_then(|disks| {
        let size = |d: &Value| d["total_bytes"].as_u64().unwrap_or(0);
        disks
            .iter()
            .fold(None, |best: Option<&Value>, d| match best {
                Some(b) if size(b) >= size(d) => Some(b),
                _ => Some(d),
            })
            .cloned()
    });
    let model = if t.is_null() || t["machine"]["model"].is_null() {
        d["model"].clone()
    } else {
        t["machine"]["model"].clone()
    };
    let os_version = match s["os_version"].as_str() {
        Some("") | None => Value::Null,
        Some(v) => json!(v),
    };
    let app = if d["agent_version"].is_null() {
        s["version"].clone()
    } else {
        d["agent_version"].clone()
    };
    let memory = if t["memory"]["total_bytes"].is_null() {
        s["memory_bytes"].clone()
    } else {
        t["memory"]["total_bytes"].clone()
    };
    Some(json!({
        "model": or_prior(&model, p("model")),
        "osVersion": or_prior(&os_version, p("osVersion")),
        "appVersion": or_prior(&app, p("appVersion")),
        "battery": if t["battery"].is_null() {
            p("battery").cloned().unwrap_or(Value::Null)
        } else {
            json!({"percent": t["battery"]["percent"], "charging": t["battery"]["charging"]})
        },
        "storage": match &disk {
            None => p("storage").cloned().unwrap_or(Value::Null),
            Some(d) => json!({"totalBytes": d["total_bytes"], "freeBytes": d["free_bytes"]}),
        },
        "memoryBytes": or_prior(&memory, p("memoryBytes")),
        "accessories": if t.is_null() {
            p("accessories").cloned().unwrap_or(json!([]))
        } else {
            accessories_of(t, at)
        },
        "at": at,
    }))
}

/// Whether two readings say the same thing, their times aside; a row kept
/// before accessories existed reads as having none.
pub(super) fn same_device(a: &Value, b: Option<&Value>) -> bool {
    let norm = |v: &Value| {
        let mut v = v.clone();
        if let Some(o) = v.as_object_mut() {
            o.remove("at");
            o.entry("accessories").or_insert(json!([]));
        }
        v
    };
    b.is_some_and(|b| norm(a) == norm(b))
}

/// One minute's turn: the approved rows' facts from what the link saw, each
/// connected phone's own, the DHCP lines when a line could have moved (or
/// was never handed over), the desired set when an address moved, and
/// site/nodes.json when a name or an OS did.
pub(in crate::service) fn observe(api: &Api) -> Result<()> {
    let seen = call(api, ApiRequest::NodesList)?;
    let seen = seen["nodes"].as_array().cloned().unwrap_or_default();
    if seen.is_empty() {
        return Ok(());
    }
    let Some((mut store, owner)) = owned()? else {
        return Ok(());
    };
    let images = store.machines()?;
    let by_id = |id: &str| seen.iter().find(|s| s["id"] == id);
    let mut rows = vec![];
    let (mut dhcp, mut address, mut file) = (dhcp_missing(), false, false);
    for i in images.iter().filter(|i| approved(i)) {
        let id = text(i, "id").unwrap_or("");
        let Some(facts) = by_id(id).and_then(|s| observed(i, s)) else {
            continue;
        };
        dhcp |= ["lan_ip", "mac", "hostname"]
            .iter()
            .any(|k| facts.contains_key(*k));
        address |= facts.contains_key("lan_ip");
        file |= facts.contains_key("hostname") || facts.contains_key("os");
        rows.push(json!({"id": id, "facts": facts}));
    }
    if !rows.is_empty() {
        door_write(
            &mut store,
            owner.fence(),
            "controller",
            "observed",
            &json!({ "rows": rows }),
        )?;
    }
    let at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    for i in images.iter().filter(|i| approved(i) && light(i)) {
        let id = text(i, "id").unwrap_or("");
        if by_id(id).is_none_or(|s| s["connected"] != true) {
            continue;
        }
        let detail = match call(
            api,
            ApiRequest::NodesGet(NodeGet {
                id: id.to_owned(),
                full: true,
            }),
        ) {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!(node = id, error = %format!("{e:#}"), "nodes: device facts not kept");
                continue;
            }
        };
        let kept = i.get("device").filter(|v| !v.is_null());
        let Some(facts) = device_facts(&detail, kept, &at) else {
            continue;
        };
        if !same_device(&facts, kept) {
            door_write(
                &mut store,
                owner.fence(),
                "controller",
                "device",
                &json!({"id": id, "device": facts}),
            )?;
        }
    }
    drop(store);
    if dhcp {
        if let Err(e) = publish_dhcp(api) {
            tracing::warn!(error = %format!("{e:#}"), "dhcp hosts not written");
        }
    }
    // A new address is a new origin for its Lemonade; the set says so.
    if address {
        sync_desired(api, true)?;
    }
    if file {
        request_nodes_file();
    }
    Ok(())
}

// ── the machine's own requests ──────────────────────────────────────────────

/// A settings request's keys as the policy names them: keep awake, Claude
/// Remote Control, santree (only ever off, checked where it enters).
pub(super) fn policy_set(changes: &Value) -> Map<String, Value> {
    [
        ("awake_hold", "awakeHold"),
        ("claude_remote_control", "claudeRemoteControl"),
        ("santree", "santree"),
    ]
    .into_iter()
    .filter_map(|(k, name)| changes[k].as_bool().map(|b| (name.to_owned(), json!(b))))
    .collect()
}

/// `nodes.policy_request`: the keys written into an approved row that does
/// not hold them already, then the set. Never the DHCP lines or the gateway:
/// none of these keys moves either. True when the row changed.
pub(in crate::service) fn policy_request(api: &Api, id: &str, changes: &Value) -> Result<bool> {
    let set = policy_set(changes);
    if set.is_empty() {
        return Ok(false);
    }
    let Some((mut store, owner)) = owned()? else {
        bail!("Rust does not own the machines now");
    };
    let row = door_write(
        &mut store,
        owner.fence(),
        &format!("node:{id}"),
        "policy_request",
        &json!({"id": id, "set": set}),
    )?;
    drop(store);
    if row.is_null() {
        return Ok(false);
    }
    let said: Vec<String> = set.iter().map(|(k, v)| format!("{k}={v}")).collect();
    tracing::info!(node = id, set = %said.join(" "), "nodes: set from the machine");
    sync_desired(api, true)?;
    Ok(true)
}

/// Listen to the link's events in-process: a machine's settings request and
/// its log-out are the controller's to act on now. One thread, in order.
pub(in crate::service) fn start_events(events: &crate::ipc::rpc::Events) {
    if std::env::var_os("DAEDALUS_MACHINES_OWNER").is_none_or(|v| v.is_empty()) {
        return;
    }
    let rx = events.subscribe();
    let spawned = std::thread::Builder::new()
        .name("machine-requests".into())
        .spawn(move || {
            for line in rx {
                let Ok(event) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let id = event["p"]["id"].as_str().unwrap_or("").to_owned();
                let what = event["e"].as_str().unwrap_or("");
                if !matches!(what, "nodes.left" | "nodes.policy_request") {
                    continue;
                }
                let Some(api) = crate::service::web::machines::api() else {
                    tracing::warn!(node = %id, event = what, "not acted on: no controller API yet");
                    continue;
                };
                let done = if what == "nodes.left" {
                    left(&id).map(drop)
                } else {
                    policy_request(&api, &id, &event["p"]["changes"]).map(drop)
                };
                if let Err(e) = done {
                    tracing::warn!(node = %id, event = what, error = %format!("{e:#}"), "not acted on");
                }
            }
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "machine requests thread");
    }
}

/// `nodes.left`: the machine already forgot its log-in, so it is forgotten
/// here as the Forget decision forgets it, as the machine itself: its token
/// and tunnel, its row in the registry, then what follows a decision.
pub(in crate::service) fn left(id: &str) -> Result<Value> {
    ensure!(
        daedalus_store::ownership::machines::valid_node_id(id),
        "not a node id"
    );
    crate::service::web::machine_writes::forget_as_machine(id)
}

// ── the runner release ──────────────────────────────────────────────────────

/// Whether the stored pin is the resolved one (the same archive and digest).
pub(super) fn pin_held(held: Option<&Value>, pin: &Value) -> bool {
    held.is_some_and(|h| h["url"] == pin["url"] && h["sha256"] == pin["sha256"])
}

/// The feed reader's answer to one request, on this thread: the reader runs
/// as its own user (`DAEDALUS_FEEDS_UID`), and a socket anyone else serves is
/// not asked.
fn ask_feeds(socket: &Path, request: &daedalus_queries::release::wire::Request) -> Option<Value> {
    use std::io::{Read, Write};
    let limit = daedalus_queries::release::wire::MAX_REPLY;
    let mut s = std::os::unix::net::UnixStream::connect(socket).ok()?;
    let peer = crate::os::peer_uid(&s)?;
    (Some(peer) == crate::service::edge::adapter_uid("FEEDS")).then_some(())?;
    s.set_read_timeout(Some(Duration::from_secs(32))).ok()?;
    s.set_write_timeout(Some(Duration::from_secs(32))).ok()?;
    s.write_all(&serde_json::to_vec(request).ok()?).ok()?;
    s.shutdown(std::net::Shutdown::Write).ok()?;
    let mut reply = Vec::new();
    s.take(limit as u64 + 1).read_to_end(&mut reply).ok()?;
    (!reply.is_empty() && reply.len() <= limit).then_some(())?;
    // `null`: the reader resolved nothing (`ok: false`).
    serde_json::from_slice::<Value>(&reply)
        .ok()
        .filter(|v| v.is_object())
}

/// The machines whose pin moved, and those that could not be, with why.
pub(in crate::service) type Refreshed = (Vec<String>, Vec<(String, String)>);

/// `refreshRunnerPins`: every machine that runs runners onto the newest
/// stable release of GitHub's runner for its OS and processor, resolved by
/// the feed reader. What could not be resolved keeps its pin and is named.
pub(in crate::service) fn refresh_runner_pins(api: &Api) -> Result<Refreshed> {
    use daedalus_queries::release::wire::{InstallerKind, InstallerQuery, Request};
    let feeds = std::env::var_os("DAEDALUS_FEED_SOCKET").map(PathBuf::from);
    let Some((mut store, owner)) = owned()? else {
        return Ok((vec![], vec![]));
    };
    let (mut moved, mut failed) = (vec![], vec![]);
    for i in store.machines()? {
        if !approved(&i) || policy(&i).and_then(|p| p.get("runners")) != Some(&Value::Bool(true)) {
            continue;
        }
        let id = text(&i, "id").unwrap_or("").to_owned();
        let request = Request::Installer(InstallerQuery {
            provider: InstallerKind::Runner,
            os: text(&i, "os").unwrap_or("").to_owned(),
            arch: text(&i, "arch").unwrap_or("").to_owned(),
            os_name: String::new(),
            os_version: String::new(),
            version: None,
        });
        let Some(pin) = feeds.as_deref().and_then(|f| ask_feeds(f, &request)) else {
            failed.push((
                id,
                "GitHub did not answer for the runner’s releases".to_owned(),
            ));
            continue;
        };
        if pin_held(policy(&i).and_then(|p| p.get("runnersPin")), &pin) {
            continue;
        }
        match door_write(
            &mut store,
            owner.fence(),
            "controller",
            "runner_pin",
            &json!({"id": id, "pin": pin}),
        ) {
            Ok(Value::Bool(true)) => moved.push(id),
            Ok(_) => {}
            Err(e) => failed.push((id, format!("{e:#}"))),
        }
    }
    drop(store);
    if !moved.is_empty() {
        tracing::info!(moved = ?moved, "runners: the release moved");
        sync_desired(api, true)?;
    }
    Ok((moved, failed))
}

// ── the session host and the box's providers ────────────────────────────────

/// The root helper's `session-host-restart`, answered as `runRoot` answers:
/// `{outcome, detail}`, a failure among them, never a throw.
pub(in crate::service) fn restart_session_host(api: &Api, actor: &str) -> Value {
    tracing::info!(%actor, "session-host: restart asked");
    match call(
        api,
        ApiRequest::RootRun(RootRun {
            verb: "session-host-restart".into(),
            selectors: Default::default(),
            payload: None,
            detach: None,
        }),
    ) {
        Ok(a) => json!({
            "outcome": if a["outcome"].is_null() { json!("failed") } else { a["outcome"].clone() },
            "detail": a["detail"],
        }),
        Err(e) => json!({"outcome": "failed", "detail": format!("{e:#}")}),
    }
}

/// A string literal (standard_conforming_strings, Postgres's default).
fn literal(s: &str) -> Result<String> {
    ensure!(!s.contains('\0'), "a NUL in a value");
    Ok(format!("'{}'", s.replace('\'', "''")))
}

/// The one setting a decision writes, `providers.box`, into the app's
/// `settings` row through the machines role's one write function
/// (machines-writer.sh `machines_writer.write_box_providers`), which the
/// history capture then carries back into the store.
pub(in crate::service) fn write_setting(sql: &mut dyn Sql, key: &str, value: &Value) -> Result<()> {
    ensure!(
        key == crate::controller::decisions::BOX_PROVIDERS_KEY,
        "no setting `{key}`"
    );
    sql.run(&format!(
        "BEGIN READ WRITE;
SET LOCAL statement_timeout='10s';
SELECT machines_writer.write_box_providers({}::jsonb);
COMMIT;",
        literal(&serde_json::to_string(value)?)?
    ))?;
    Ok(())
}

/// Whether the setting holds `value` now: a lost write's evidence.
pub(in crate::service) fn setting_holds(
    sql: &mut dyn Sql,
    key: &str,
    value: &Value,
) -> Result<bool> {
    ensure!(
        key == crate::controller::decisions::BOX_PROVIDERS_KEY,
        "no setting `{key}`"
    );
    let out = sql.run(&format!(
        "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout='10s';
SELECT machines_writer.box_providers() IS NOT DISTINCT FROM {}::jsonb;
COMMIT;",
        literal(&serde_json::to_string(value)?)?
    ))?;
    match out.iter().find(|l| !l.is_empty()).map(|l| l.trim()) {
        Some("t") => Ok(true),
        Some("f") => Ok(false),
        other => bail!("unexpected answer {other:?}"),
    }
}

// ── the cleanup nothing does ────────────────────────────────────────────────

/// The file, beside the store, that lists the machines whose token or
/// tunnel nothing removed: a host whose enrollment is not the controller's
/// (no witness, exec.rs) has no writer for either any more. Each entry is a
/// fault, not a note: the census check `machines-cleanup`
/// (nix/stacks/daedalus/assets/census-machines-cleanup.sh) reads it, red
/// while it lists any machine.
pub(in crate::service) const CLEANUP_OWED: &str = "machines-cleanup-owed.json";

/// The owed file beside `store`.
pub(in crate::service) fn cleanup_owed_file(store: &Path) -> PathBuf {
    store.with_file_name(CLEANUP_OWED)
}

/// Record that machine `id`'s `what` (`token` or `tunnel`) was not removed.
/// The file is `{"<node id>": ["token", "tunnel"]}`, keys and lists sorted,
/// written whole through a temporary file and a rename.
pub(in crate::service) fn owe_cleanup(file: &Path, id: &str, what: &str) -> Result<()> {
    ensure!(
        matches!(what, "token" | "tunnel"),
        "no cleanup step `{what}`"
    );
    ensure!(
        !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()),
        "not a machine id"
    );
    let mut owed: std::collections::BTreeMap<String, BTreeSet<String>> = match std::fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is not the owed list", file.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", file.display())),
    };
    if !owed
        .entry(id.to_owned())
        .or_default()
        .insert(what.to_owned())
    {
        return Ok(());
    }
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&owed)?)
        .with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, file).with_context(|| format!("replacing {}", file.display()))?;
    Ok(())
}

// ── the owner's tick ────────────────────────────────────────────────────────

/// What the owner thread keeps between ticks for this module.
#[derive(Default)]
pub(super) struct Ticks {
    observed: Option<std::time::Instant>,
    failing: Option<String>,
}

const MINUTE: Duration = Duration::from_secs(60);

/// One owner tick: the set when it moved, and the observation once a minute.
/// A failure is logged once per distinct error.
pub(super) fn tick(api: &Api, t: &mut Ticks) {
    let turn = (|| -> Result<()> {
        sync_desired(api, false)?;
        if t.observed.is_none_or(|at| at.elapsed() >= MINUTE) {
            t.observed = Some(std::time::Instant::now());
            observe(api)?;
        }
        Ok(())
    })();
    match turn {
        Ok(()) => {
            if t.failing.take().is_some() {
                tracing::info!("machines: the desired set and observation recovered");
            }
        }
        Err(e) => {
            let text = format!("{e:#}");
            if t.failing.as_deref() != Some(&text) {
                tracing::warn!(error = %text, "machines: the desired set or observation failed");
                t.failing = Some(text);
            }
        }
    }
}

#[cfg(test)]
mod tests;
