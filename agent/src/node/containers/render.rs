//! A run of the plan as the arguments of one `podman run`, and every refusal
//! that needs only the plan to be read. Pure: nothing here touches the
//! machine.

use super::state::State;
use daedalus_plan::document::{App, Fact, Filled, Folder, Piece, Plan, Run};
use daedalus_plan::names;
use daedalus_plan::parts::{self, part_name};
use daedalus_plan::places::{self, Places};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// On everything the runner makes, and what it asks podman for its own by.
pub const MACHINE: &str = "daedalus.machine";
pub const REVISION: &str = "daedalus.revision";

/// The ports given out inside a Mac's small Linux (`Machine::publishes`).
pub const PORTS: std::ops::Range<u16> = 20000..30000;

/// A `.` is in no ID, so no two runs share a name.
pub fn container(app: &str, run: &str) -> String {
    format!("daedalus-{app}.{run}")
}

pub fn network(app: &str) -> String {
    format!("daedalus-{app}")
}

pub fn port_key(app: &str, run: &str, port: u16) -> String {
    format!("{app}/{run}/{port}")
}

/// Every port the plan's addresses name, once.
pub fn ports(plan: &Plan) -> Vec<String> {
    let mut keys: Vec<String> = plan
        .apps
        .iter()
        .flat_map(|(id, app)| {
            app.addresses
                .values()
                .map(move |a| port_key(id, &a.run, a.port))
        })
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

pub fn digest(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    hex::encode(h.finalize())
}

/// `repository@sha256:…`, the tag dropped: podman takes one or the other.
/// None when there is no digest.
pub fn image(reference: &str) -> Option<String> {
    let (name, digest) = reference.split_once('@')?;
    let hash = digest.strip_prefix("sha256:")?;
    let plain = |c: char| c.is_ascii_alphanumeric() || "./_-:".contains(c);
    if hash.len() != 64
        || !hash.bytes().all(|b| b.is_ascii_hexdigit())
        || !name.starts_with(|c: char| c.is_ascii_alphanumeric())
        || !name.chars().all(plain)
    {
        return None;
    }
    let repository = match name.rfind(':') {
        Some(at) if !name[at..].contains('/') => &name[..at],
        _ => name,
    };
    // A short name would be looked up in whatever registries are configured.
    let (registry, _) = repository.split_once('/')?;
    registry
        .contains(['.', ':'])
        .then(|| format!("{repository}@{digest}"))
}

/// Who a folder is: the container's root when the plan names nobody.
pub fn owner(f: &Folder) -> (u32, u32) {
    let user = f.user.unwrap_or(0);
    (user, f.group.unwrap_or(user))
}

/// Where a file of the plan is kept, by what is in it: a new text is a new
/// path, so the run before it still finds the old one.
/// One with pieces goes by them, in the folder that is memory: a name never
/// says anything of a value.
pub fn file(files: &str, private: &str, app: &str, text: &Filled) -> String {
    match text {
        Filled::Text(text) => format!("{files}/{app}-{}", &digest(&[text])[..32]),
        Filled::Pieces(all) => {
            let all = serde_json::to_string(all).unwrap_or_default();
            format!("{private}/{app}-{}", &digest(&[&all])[..32])
        }
    }
}

/// The secret itself: the last line of its file that sets its variable.
fn secret<'a>(a: &App, name: &str, text: &'a str) -> Option<&'a str> {
    let variable = a.secrets.get(name)?.variable.as_deref()?;
    let set = |l: &'a str| l.strip_prefix(variable)?.strip_prefix('=');
    text.lines()
        .filter_map(set)
        .next_back()
        .filter(|v| !v.is_empty())
}

/// Why a value the app asks for by a secret's name cannot be made, for a
/// person. `held` has each secret that is here, and `paths` where it is.
pub fn unmet(
    a: &App,
    held: &BTreeMap<String, String>,
    path: impl Fn(&str) -> String,
) -> Option<String> {
    let variables = a.runs.values().flat_map(|r| r.environment.values());
    let files = a
        .files
        .iter()
        .filter_map(|(n, f)| Some((Some(n), f.text.as_ref()?)));
    for (file, v) in variables.map(|v| (None, v)).chain(files) {
        for name in v.secrets() {
            let value = held.get(name).and_then(|text| secret(a, name, text));
            let why = match (value, file) {
                (None, _) => "is empty or not there, and its settings need it".to_string(),
                (Some(v), Some(file)) if names::breaks_a_file(v) => format!(
                    "has a quote, a backslash or a line break in it, and its file \"{file}\" cannot hold that"
                ),
                _ => continue,
            };
            return Some(format!(
                "Its secret \"{name}\" {why}. Put it right in {}, and the app starts by itself.",
                path(name)
            ));
        }
    }
    None
}

fn id(s: &str) -> bool {
    (1..=63).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A path podman's `key=value,…` options carry as it is, and that leads
/// nowhere but where it says.
pub fn path(s: &str) -> bool {
    s.len() > 1
        && s.starts_with('/')
        && !s.chars().any(|c| c.is_control() || ",:\"\\".contains(c))
        && s[1..].split('/').all(|p| !matches!(p, "" | "." | ".."))
}

/// Everything wrong with the plan itself, each with its field: `root` is the
/// Daedalus folder here, `places` what is kept elsewhere.
pub fn refusals(plan: &Plan, root: &str, places: &Places) -> Vec<String> {
    let mut no = Vec::new();
    let mut folders: BTreeMap<String, &str> = BTreeMap::new();
    for (app, a) in &plan.apps {
        let mut names = vec![(app, "")];
        names.extend(a.runs.keys().map(|n| (n, "runs.")));
        names.extend(a.secrets.keys().map(|n| (n, "secrets.")));
        for (name, kind) in names {
            if !id(name) {
                no.push(format!("apps.{app}: {kind}{name} is not a name it can use"));
            }
        }
        for (name, f) in &a.folders {
            let at = format!("apps.{app}.folders.{name}");
            if !path(&format!("/{name}")) {
                no.push(format!("{at}: not a name it can use"));
                continue;
            }
            let found = match places::find(root, places, app, name, f) {
                Ok(found) => found,
                Err(why) => {
                    let own = places::own_name(name);
                    no.push(format!(
                        "{at}: {why}. Run: sudo daedalus-agent containers place {app} {own} PATH"
                    ));
                    continue;
                }
            };
            if f.owner == *app {
                let taken = folders
                    .iter()
                    .find(|(p, other)| **other != app.as_str() && overlap(p, &found.path));
                if let Some((_, other)) = taken {
                    no.push(format!("{at}: {} is {other}'s folder", found.path));
                }
                folders.insert(found.path, app);
            } else if f.person().is_none() && !found.recorded {
                let lent = plan.apps.get(&f.owner).and_then(|a| a.folders.get(name));
                if !lent.is_some_and(|l| l.owner == f.owner && l.kind == f.kind) {
                    no.push(format!(
                        "{at}: {} lends it, and has no such folder here",
                        f.owner
                    ));
                }
            }
        }
        for (name, f) in &a.files {
            if f.text.is_none() || f.asset.is_some() || f.repository.is_some() {
                no.push(format!(
                    "apps.{app}.files.{name}: only a file whose text is in the plan"
                ));
            }
        }
        for (name, r) in &a.runs {
            let at = format!("apps.{app}.runs.{name}");
            if image(&r.image).is_none() {
                no.push(format!(
                    "{at}.image: {} is not a full name with a sha256 digest",
                    r.image
                ));
            }
            if r.arguments.iter().any(|a| a.contains('\0')) {
                no.push(format!("{at}.arguments: they cannot be passed on"));
            }
            if (r.ready.iter().filter_map(|w| w.path.as_deref())).any(|p| !parts::path(p)) {
                no.push(format!("{at}.ready.path: not a path"));
            }
            for (k, v) in &r.environment {
                let name = !k.is_empty()
                    && !k.starts_with(|c: char| c.is_ascii_digit())
                    && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
                let plain = match v {
                    Filled::Text(text) => !text.contains('\0'),
                    Filled::Pieces(all) => !all
                        .iter()
                        .any(|p| matches!(p, Piece::Text(t) if t.contains('\0'))),
                };
                if !name || !plain {
                    no.push(format!("{at}.environment: {k} cannot be passed on"));
                }
            }
            for m in &r.mounts {
                if !path(m.target.strip_suffix('/').unwrap_or(&m.target)) {
                    no.push(format!("{at}.mounts: {} is not a path", m.target));
                }
            }
        }
        for (name, x) in &a.addresses {
            if x.subnet.is_some() {
                no.push(format!(
                    "apps.{app}.addresses.{name}.subnet: the network's range is podman's to choose"
                ));
            }
            if x.health.as_ref().is_some_and(|h| {
                !h.starts_with('/') || h.contains(|c: char| c.is_control() || c == ' ')
            }) {
                no.push(format!("apps.{app}.addresses.{name}.health: not a path"));
            }
        }
    }
    no
}

/// One path is the other, or inside it.
pub fn overlap(a: &str, b: &str) -> bool {
    let inside = |a: &str, b: &str| b.strip_prefix(a).is_some_and(|r| r.starts_with('/'));
    a == b || inside(a, b) || inside(b, a)
}

/// One container, ready to start.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendered {
    pub name: String,
    /// Changes when anything about the run does; on the container as a label.
    pub revision: String,
    /// `run …`, without the secrets and what is below.
    pub args: Vec<String>,
    pub image: String,
    /// The words for the image's own program.
    pub arguments: Vec<String>,
    /// The secrets, a line each, later ones winning.
    pub env: Option<String>,
    /// The files it mounts that had pieces, by path, filled in.
    pub files: Vec<(String, String)>,
}

/// What a run needs that is not in the plan.
pub struct Here<'a> {
    pub machine: &'a str,
    /// The home's time, for a run that sets none.
    pub timezone: Option<&'a str>,
    pub files: &'a str,
    pub private: &'a str,
    /// Where a visit comes from: the range of the app's own network.
    pub proxy: Option<&'a str>,
    pub state: &'a State,
    pub root: &'a str,
    pub places: &'a Places,
    /// The app's secrets, by name: the lines of an env file.
    pub secrets: &'a BTreeMap<String, String>,
}

fn fill(a: &App, at: &str, v: &Filled, here: &Here) -> Result<String, String> {
    let mut text = String::new();
    let pieces = match v {
        Filled::Text(text) => return Ok(text.clone()),
        Filled::Pieces(all) => all,
    };
    for p in pieces {
        text.push_str(match p {
            Piece::Text(text) => text,
            Piece::Secret { secret: name } => {
                let held = here.secrets.get(name);
                held.and_then(|text| secret(a, name, text))
                    .ok_or_else(|| format!("{at}: the secret {name} is empty or not there"))?
            }
            Piece::Home { home: Fact::Proxy } => here
                .proxy
                .ok_or_else(|| format!("{at}: the app's network has no range"))?,
            Piece::Peer { .. } => return Err(format!("{at}: another app's address")),
        });
    }
    Ok(text)
}

pub fn run(app: &str, a: &App, name: &str, r: &Run, here: &Here) -> Result<Rendered, String> {
    let at = format!("apps.{app}.runs.{name}");
    let own = container(app, name);
    let mut args: Vec<String> = [
        "run",
        "--detach",
        "--pull=never",
        // Its own file, which rolls over: the apps' user has no journal.
        "--log-driver=k8s-file",
        "--log-opt=max-size=10mb",
        // As on NixOS (nix/lib/plan/nixos.nix). The memory is a ceiling: what
        // is not used is not taken.
        "--security-opt=no-new-privileges",
        "--shm-size=1g",
    ]
    .map(String::from)
    .to_vec();
    let mut restart = "always";
    let mut put = |k: &str, v: String| args.push(format!("--{k}={v}"));
    put("name", own.clone());
    put("network", network(app));
    // What the app's other parts call it, here as on NixOS.
    put("network-alias", part_name(app, name));
    put("stop-timeout", r.stops_in().to_string());
    if let Some(zone) = here.timezone.filter(|_| !r.environment.contains_key("TZ")) {
        put("env", format!("TZ={zone}"));
    }
    // Never an argument, which anybody on this machine can read.
    let mut named = Vec::new();
    for (k, v) in &r.environment {
        let line = format!("{k}={}", fill(a, &at, v, here)?);
        if v.secrets().next().is_some() {
            named.push(line);
        } else {
            put("env", line);
        }
    }
    let mut files = Vec::new();
    for m in &r.mounts {
        let source = match (&m.folder, &m.file) {
            (Some(f), None) => {
                let folder = a
                    .folders
                    .get(f)
                    .ok_or_else(|| format!("{at}: no folder {f}"))?;
                let found = places::find(here.root, here.places, app, f, folder)
                    .map_err(|e| format!("{at}: {e}"))?;
                // Podman's own restart would take the empty folder a missing
                // disk leaves; the runner looks first.
                if found.disk.is_some() {
                    restart = "no";
                }
                found.path
            }
            (None, Some(f)) => {
                let text = a.files.get(f).and_then(|f| f.text.as_ref());
                let text = text.ok_or_else(|| format!("{at}: no text for the file {f}"))?;
                let path = file(here.files, here.private, app, text);
                if let Filled::Pieces(_) = text {
                    files.push((path.clone(), fill(a, &at, text, here)?));
                }
                path
            }
            _ => return Err(format!("{at}: {} is not one thing", m.target)),
        };
        let mut mount = format!("type=bind,source={source},destination={}", m.target);
        if m.read_only || m.file.is_some() {
            mount.push_str(",ro=true");
        }
        put("mount", mount);
    }
    put("restart", restart.into());
    if let Some(l) = &r.limits {
        if let Some(mb) = l.memory_mb {
            put("memory", format!("{mb}m"));
        }
        if let Some(mb) = l.swap_mb {
            put("memory-swap", format!("{mb}m"));
        }
        if let Some(n) = &l.cpus {
            put("cpus", n.to_string());
        }
        if let Some(n) = l.pids {
            put("pids-limit", n.to_string());
        }
    }
    let mut published = Vec::new();
    for x in a.addresses.values().filter(|x| x.run == name) {
        if published.contains(&x.port) {
            continue;
        }
        published.push(x.port);
        // Only inside a Mac's small Linux is one set aside.
        let Some(host) = here.state.ports.get(&port_key(app, name, x.port)) else {
            continue;
        };
        put("publish", format!("127.0.0.1:{host}:{}", x.port));
    }

    let mut env = String::new();
    let mut watched = Vec::new();
    for s in &r.secrets {
        let value = here
            .secrets
            .get(s)
            .ok_or_else(|| format!("apps.{app}.secrets.{s}: its value is not on this computer"))?;
        if a.secrets.get(s).is_some_and(|s| s.restarts) {
            watched.push(value.as_str());
        }
        env.push_str(value.trim_end());
        env.push('\n');
    }
    for line in &named {
        env.push_str(line);
        env.push('\n');
    }
    let image = image(&r.image).ok_or_else(|| format!("{at}.image: no digest"))?;
    let words = serde_json::to_string(&r.arguments).unwrap_or_default();
    let mut parts: Vec<&str> = args.iter().map(String::as_str).collect();
    parts.push(&image);
    parts.push(&words);
    parts.extend(r.secrets.iter().map(String::as_str));
    parts.extend(watched);
    parts.extend(named.iter().map(String::as_str));
    parts.extend(files.iter().map(|(_, text)| text.as_str()));
    let revision = digest(&parts);
    args.push(format!("--label={MACHINE}={}", here.machine));
    args.push(format!("--label={REVISION}={revision}"));
    Ok(Rendered {
        name: own,
        revision,
        args,
        image,
        arguments: r.arguments.clone(),
        env: (!env.is_empty()).then_some(env),
        files,
    })
}
