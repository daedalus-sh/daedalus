//! Offline conversion check. Feed one read-only transaction's JSON object
//! with three arrays of to_jsonb rows (apps, app_env_vars, app_tasks) on
//! stdin. An optional --policy PATH points to the independent Nix setting
//! as a JSON map of app names to key names to lowercase SHA-256 digests. Pass the current apps.json path, and optionally a NEW scratch path
//! for the managed candidate. Never writes the site or prints row contents.
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use daedalus_deploy::{apps, desired, ojson::OJson, projection};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    apps: Vec<Value>,
    app_env_vars: Vec<Value>,
    app_tasks: Vec<Value>,
}

fn images(list: &[Value]) -> Vec<String> {
    list.iter().map(Value::to_string).collect()
}

fn run() -> Result<(), &'static str> {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    let policy: desired::PublicClientSettings =
        if args.first().is_some_and(|arg| arg == "--policy") && args.len() >= 3 {
            let data = fs::read(&args[1]).map_err(|_| "client policy read")?;
            args.drain(..2);
            serde_json::from_slice(&data).map_err(|_| "client policy shape")?
        } else {
            Default::default()
        };
    if !(1..=2).contains(&args.len()) {
        return Err("usage: desired_apps [--policy PATH] CURRENT [NEW_SCRATCH_FILE]");
    }
    let mut data = Vec::new();
    let cap = 16 * 1024 * 1024;
    io::stdin()
        .lock()
        .take(cap + 1)
        .read_to_end(&mut data)
        .map_err(|_| "snapshot read")?;
    if data.len() as u64 > cap {
        return Err("snapshot size limit");
    }
    let snapshot: Snapshot = serde_json::from_slice(&data).map_err(|_| "snapshot shape")?;
    let rows = projection::registry(
        &images(&snapshot.apps),
        &images(&snapshot.app_env_vars),
        &images(&snapshot.app_tasks),
    )
    .map_err(|_| "snapshot columns")?;
    if rows.iter().map(|r| r.env_vars.len()).sum::<usize>() != snapshot.app_env_vars.len()
        || rows.iter().map(|r| r.tasks.len()).sum::<usize>() != snapshot.app_tasks.len()
    {
        return Err("orphan registry row");
    }
    let candidate = desired::export_with_policy(&rows, &policy)?;
    let restored = desired::import_with_policy(&candidate, &policy)?;
    let current = fs::read(Path::new(&args[0])).map_err(|_| "current registry read")?;
    if current != candidate
        && current != apps::render_registry_file(OJson::int(2), apps::export_apps(&rows)).as_bytes()
    {
        return Err("file differs from registry, preserve and resolve pending edits");
    }
    for restored_app in &restored {
        let mut from_db = rows
            .iter()
            .find(|a| a.name == restored_app.name)
            .ok_or("missing database row")?
            .clone();
        from_db.id.clear();
        from_db.updated_at.clear();
        from_db.github_repo_id = None;
        if from_db != *restored_app {
            return Err("round trip differs from database");
        }
    }
    if let Some(destination) = args.get(1) {
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut out = options
            .write(true)
            .create_new(true)
            .open(destination)
            .map_err(|_| "create private candidate")?;
        out.write_all(&candidate)
            .and_then(|()| out.sync_all())
            .map_err(|_| "write private candidate")?;
    }
    println!(
        "registry equivalent: {} editable apps, {} variables, {} tasks",
        restored.len(),
        snapshot.app_env_vars.len(),
        snapshot.app_tasks.len()
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(path) => {
            eprintln!("registry check refused: {path}");
            ExitCode::FAILURE
        }
    }
}
