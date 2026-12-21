//! What the controller's Apply plans from beside the site document, read
//! here (wave 6.10.1, stream J) instead of from the app's
//! `GET /api/controller/apply-inputs` (host/apply-inputs.ts, gone with
//! this): the manifest nix built, the operator secrets moved since, the
//! machines' rows as site/nodes.json resolves them, the nodes export, the
//! Apply's status file as the host wrote it, the stamp's facts and the
//! running document. The answer is the app's version 2, field for field, so
//! controller/api/apply.rs decodes it as strictly as it decoded the app's.
//!
//! Each check and decoder is Node's own, ported exactly (stream J2,
//! apply_inputs/node.rs): `managedRegistry` with its messages, the
//! manifest's `manifestApp` with every fallback, `nixApps()`'s whole shape
//! (an export its decoder refuses is the fallback, and the manifest's read
//! then fails, as Node's threw), and the JSON round trip the answer made
//! between the two processes.
//!
//! The registry's rows and apps.json are the controller's own since 6.8.6
//! (apply/publication.rs renders them from its ledger): `records` is null
//! and `registry` empty, as the app answered.
//!
//! Each read is the app's, from the same file: the app read `/export`,
//! `/verbs`, `SITE_PATH`, its workspaces and repository snapshots; the
//! controller is handed the same directories (daedalus-deploy.nix,
//! controller.nix). The rows are the controller's store, which the app read
//! through `machines.rows`.
use super::files;
use super::site_state::{self, repo_facts, site_identity, timed_snapshot};
use daedalus_controller_core::nodes_file;
use daedalus_deploy::ojson::OJson as J;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::Path;

mod node;
use node::Snap;

/// The engine's repository, as the workspaces snapshot names its remote
/// (app lib/engine.ts `ENGINE_REPO`).
const ENGINE_REPO: &str = "daedalus-sh/daedalus";

/// The app's `applyInputs()`, or why it would have failed (its 500).
pub(crate) fn read() -> Result<Value, String> {
    let apps = nix_apps();
    managed_registry(site_dir().as_deref(), &node::policy(&apps))?;
    let manifest = manifest(&apps)?;
    let rows = machine_rows()?;
    Ok(node::wire(json!({
        "version": 2,
        "records": null,
        "registry": "",
        "manifest": manifest,
        "moved": secret_changes(&apps, site_dir().as_deref()),
        "rows": rows,
        "nodes": nodes_export(files::snapshot(files::export("nodes.json"), &[1.0]).map(|d| d.value())),
        "status": raw_status(files::path("DAEDALUS_DEPLOY_VERBS").as_deref()),
        "facts": stamp_facts(),
        "site": site_state::running_site().value(),
    })))
}

fn site_dir() -> Option<std::path::PathBuf> {
    files::path("DAEDALUS_CONTROLLER_SITE")
}

/// `nixApps()`: /export/apps.json decoded by apps.ts `shape`.
fn nix_apps() -> Snap {
    node::read_snapshot(
        files::export("apps.json").as_deref(),
        &[1.0],
        &node::nix_apps_shape,
    )
}

/// `registryFormat()` and the app's refusal of an unmanaged registry: the
/// committed apps.json read as `readFile(…, 'utf8')` reads it, then
/// `managedRegistry` exactly, with the export's approvals.
fn managed_registry(
    site: Option<&Path>,
    policy: &daedalus_deploy::desired::PublicClientSettings,
) -> Result<(), String> {
    let refused = || "Rust deployment requires a managed registry".to_owned();
    let dir = site.ok_or_else(refused)?;
    let text = match std::fs::read(dir.join("apps.json")) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(refused()),
        Err(_) => return Err("Cannot read apps.json".into()),
    };
    match node::managed_registry(&text, policy) {
        Ok(true) => Ok(()),
        Ok(false) => Err(refused()),
        Err(e) => Err(e.into()),
    }
}

/// `manifestEntries()` over `readNixManifest()`: the applied registry
/// (`decodeRegistryFile`: schemaVersion 2, each entry `manifestApp`) and
/// the export's hand-declared apps, each tagged, sorted by name as
/// `localeCompare` sorts, then one entry a name (the last of a name, at its
/// first place, as the app's `Map` keeps it).
fn manifest(apps: &Snap) -> Result<Value, String> {
    manifest_of(apps, files::export("applied.json").as_deref())
}
fn manifest_of(apps: &Snap, applied: Option<&Path>) -> Result<Value, String> {
    let unreadable = |what: &str| format!("the manifest cannot be read: {what}");
    let nix = match apps {
        Snap::Error => return Err(unreadable("/export/apps.json")),
        Snap::Missing => json!({"nixManaged": {}, "operatorSecretApps": []}),
        Snap::Decoded(d) => d.clone(),
    };
    let path = applied.ok_or_else(|| unreadable("NIX_REGISTRY_PATH"))?;
    let raw: Value = std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_str(&String::from_utf8_lossy(&b)).ok())
        .ok_or_else(|| unreadable("applied.json"))?;
    // `registryFileShape`: schemaVersion `optional(num, 1)`, then the apps.
    let shape = |o: &Map<String, Value>| {
        let version = match o.get("schemaVersion") {
            None => 1.0,
            Some(v) => v.as_f64()?,
        };
        Some((
            version,
            node::record_of(o.get("apps"), &node::manifest_app)?,
        ))
    };
    let registry = raw
        .as_object()
        .and_then(shape)
        .ok_or_else(|| unreadable("applied.json"))?;
    if registry.0 != 2.0 {
        return Err(unreadable("applied.json's schemaVersion"));
    }
    let secrets: BTreeSet<&str> = nix["operatorSecretApps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut entries: Vec<Value> = Vec::new();
    for (managed, set) in [(false, &registry.1), (true, &nix["nixManaged"])] {
        for (name, app) in set.as_object().into_iter().flatten() {
            let mut e = app.clone();
            if let Some(o) = e.as_object_mut() {
                o.insert("name".into(), json!(name));
                o.insert("managedInNix".into(), json!(managed));
                o.insert(
                    "operatorSecrets".into(),
                    json!(secrets.contains(name.as_str())),
                );
            }
            entries.push(e);
        }
    }
    let name = |v: &Value| v["name"].as_str().unwrap_or_default().to_owned();
    entries.sort_by(|a, b| daedalus_deploy::offbox::locale_compare(&name(a), &name(b)));
    let mut order: Vec<String> = Vec::new();
    let mut by_name: Map<String, Value> = Map::new();
    for e in entries {
        let n = name(&e);
        if by_name.insert(n.clone(), e).is_none() {
            order.push(n);
        }
    }
    Ok(Value::Array(
        order
            .into_iter()
            .filter_map(|n| by_name.remove(&n))
            .collect(),
    ))
}

/// `nodesForFile()`: the approved machines that are not phones or tablets,
/// resolved as site/nodes.json writes them, from the controller's rows
/// (`machines.rows` `nodes`), which it answers only while Rust owns them.
fn machine_rows() -> Result<Value, String> {
    use daedalus_store::{ownership::Executor, Store};
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE")
        .ok_or_else(|| "the controller keeps no store".to_owned())?;
    let store = Store::open(Path::new(&file)).map_err(|e| format!("{e:#}"))?;
    if !store
        .machines_owner()
        .map_err(|e| format!("{e:#}"))?
        .is_some_and(|o| o.executor == Executor::Rust)
    {
        return Err("Rust does not own the machines now".into());
    }
    let images = store.machines().map_err(|e| format!("{e:#}"))?;
    resolve_rows(images)
}
fn resolve_rows(images: Vec<Map<String, Value>>) -> Result<Value, String> {
    let table = Value::Array(images.into_iter().map(Value::Object).collect());
    nodes_file::resolve(&table).ok_or_else(|| "a machine's row is not the stored shape".into())
}

/// `secretChanges()`: the apps whose committed operator-secrets file
/// (`site/vault/apps/<name>-env.sops`) is not the one the running generation
/// was built from, by sha256 against the apps export's hashes. Nothing is
/// claimed when the export is not available (missing, or refused by its
/// decoder), or carries no hashes beside apps that have secrets (a
/// generation older than the hashes). Names are read as `readdir` gives
/// them to the app, lossily.
fn secret_changes(apps: &Snap, site: Option<&Path>) -> BTreeSet<String> {
    let mut moved = BTreeSet::new();
    let Snap::Decoded(data) = apps else {
        return moved;
    };
    let hashes = data["operatorSecretHashes"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    let with_secrets = data["operatorSecretApps"].as_array().map_or(0, Vec::len);
    if with_secrets > 0 && hashes.is_empty() {
        return moved;
    }
    let suffix = "-env.sops";
    let dir = site.map(|s| s.join("vault").join("apps"));
    let mut committed = BTreeSet::new();
    let listed = dir
        .as_ref()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .filter_map(Result::ok);
    for entry in listed {
        let file = entry.file_name().to_string_lossy().into_owned();
        let Some(name) = file.strip_suffix(suffix) else {
            continue;
        };
        committed.insert(name.to_owned());
        // Unreadable mid-write: the next look decides.
        if let Ok(bytes) = std::fs::read(entry.path()) {
            let sha = format!("{:x}", Sha256::digest(&bytes));
            if hashes.get(name).and_then(Value::as_str) != Some(sha.as_str()) {
                moved.insert(name.to_owned());
            }
        }
    }
    for name in hashes.keys() {
        if !committed.contains(name) {
            moved.insert(name.clone());
        }
    }
    moved
}

/// `nodesExport()`: who writes site/nodes.json and the file the running
/// generation was built from; the fallback (`legacy`, nothing built) when
/// the export is missing or does not decode.
fn nodes_export(data: Option<Value>) -> Value {
    let fallback = || json!({"writer": "legacy", "built": {"sha256": null, "nodes": []}});
    let Some(data) = data else {
        return fallback();
    };
    let decoded = (|| {
        let o = data.as_object()?;
        let writer = match o.get("writer") {
            None => "legacy",
            Some(Value::String(w)) if w == "legacy" || w == "core" => w.as_str(),
            Some(_) => return None,
        };
        let built = match o.get("built") {
            None => json!({"sha256": null, "nodes": []}),
            Some(b) => {
                let b = b.as_object()?;
                let sha = match b.get("sha256")? {
                    Value::Null => Value::Null,
                    Value::String(s) => Value::String(s.clone()),
                    _ => return None,
                };
                let nodes = match b.get("nodes") {
                    None => json!([]),
                    Some(n @ Value::Array(_)) => n.clone(),
                    Some(_) => return None,
                };
                json!({"sha256": sha, "nodes": nodes})
            }
        };
        Some(json!({"writer": writer, "built": built}))
    })();
    decoded.unwrap_or_else(fallback)
}

/// The Apply's status file as the host wrote it (`rawStatus`), idle when
/// it is missing or not an object.
fn raw_status(verbs: Option<&Path>) -> Value {
    let idle = json!({"id": null, "state": "idle", "phase": "", "operation": null, "commit": null});
    let dir = verbs.map_or_else(|| Path::new("/verbs").to_path_buf(), Path::to_path_buf);
    let Some(raw) = std::fs::read(dir.join("apply-status.json"))
        .ok()
        .and_then(|b| serde_json::from_str::<Value>(&String::from_utf8_lossy(&b)).ok())
    else {
        return idle;
    };
    let Some(r) = raw.as_object() else {
        return idle;
    };
    let text = |k: &str| match r.get(k) {
        Some(Value::String(s)) if !s.is_empty() => Value::String(s.clone()),
        _ => Value::Null,
    };
    let string = |k: &str, d: &str| match r.get(k) {
        Some(Value::String(s)) => Value::String(s.clone()),
        _ => Value::String(d.into()),
    };
    json!({
        "id": text("id"),
        "state": string("state", "idle"),
        "phase": string("phase", ""),
        "operation": text("operation"),
        "commit": text("commit"),
    })
}

fn non_empty(v: Option<&J>) -> Value {
    match files::str_of(v) {
        Some(s) if !s.is_empty() => Value::String(s.to_owned()),
        _ => Value::Null,
    }
}

/// `siteStampFacts()`: the engine serving the write, the configuration's
/// HEAD and the NixOS version, each null where its snapshot is missing or
/// stale. The engine's version is `engineVersion()`'s (`engine_version`).
fn stamp_facts() -> Value {
    let version = engine_version(
        files::path("DAEDALUS_ENGINE_PACKAGE_JSON").as_deref(),
        std::env::var("DAEDALUS_ENGINE_VERSION").ok(),
    );
    let workspaces = timed_snapshot(
        files::path("DAEDALUS_DEPLOY_WORKSPACES").as_deref(),
        &[1.0],
        // 3× the sync timer's 30 minutes (host/workspaces.ts).
        Some(90 * 60_000),
        |d| files::decode_workspaces(d).map(|_| d.clone()),
    );
    let engine = workspaces
        .0
        .filter(|_| workspaces.1.fresh())
        .as_ref()
        .and_then(files::decode_workspaces)
        .and_then(|(_, list)| {
            list.into_iter().find(|w| {
                files::str_of(w.get("remote")).is_some_and(|r| r.to_lowercase() == ENGINE_REPO)
            })
        });
    let engine = match engine {
        None => json!({"version": version, "head": null, "dirty": null, "branch": null}),
        Some(w) => json!({
            "version": version,
            "head": non_empty(w.get("head")),
            "dirty": w.get("dirty").map_or(Value::Null, J::value),
            "branch": non_empty(w.get("branch")),
        }),
    };
    let repo = timed_snapshot(
        files::path("DAEDALUS_DEPLOY_REPO_FACTS").as_deref(),
        &[7.0, 8.0],
        Some(15 * 60_000),
        |d| repo_facts(Some(d)),
    );
    let revision = repo.0.filter(|_| repo.1.fresh()).map_or(Value::Null, |r| {
        non_empty(r.get("head").and_then(|h| h.get("rev")))
    });
    let identity = timed_snapshot(
        files::export("site.json").as_deref(),
        &[1.0],
        None,
        site_identity,
    );
    let nixos = identity
        .0
        .filter(|_| identity.1.fresh())
        .map_or(Value::Null, |s| {
            non_empty(s.get("nixos").and_then(|n| n.get("version")))
        });
    json!({
        "engine": engine,
        "config": {"revision": revision},
        "nixos": {"version": nixos},
    })
}

/// `engineVersion()`: the `version` of the package the app runs out of,
/// null where it is missing, empty or not a string, or the file cannot be
/// read. Under `fleet.daedalus.source = "dev"` that is the checkout's
/// app/package.json, read when the Apply asks, as the app read its mount
/// (`DAEDALUS_ENGINE_PACKAGE_JSON`); otherwise the image's, which is the
/// locked engine's app/package.json, evaluated by nix
/// (`DAEDALUS_ENGINE_VERSION`).
fn engine_version(package: Option<&Path>, built: Option<String>) -> Option<String> {
    let version = match package {
        Some(file) => std::fs::read(file)
            .ok()
            .and_then(|b| serde_json::from_str::<Value>(&String::from_utf8_lossy(&b)).ok())
            .and_then(|p| p.get("version")?.as_str().map(str::to_owned)),
        None => built,
    };
    version.filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests;
