//! `daedalus-agent apply-run`: the Apply's NixOS adapter (Daedalus 1.0 wave
//! 6.5.6). Every decision host/apply.sh made is made here; host/apply-run.sh
//! only acts, one effect per call, as host/image-run.sh does for the image
//! update (6.7.4).
//!
//! It runs inside the root unit the verb always ran in (`daedalus-apply@<run>`),
//! started by host/apply-run.sh, which reads the run's request (host/lib.sh
//! `run_id`, `run_payload`), copies the payload once into a root-private file
//! and hands over a header on stdin: the run's id, its start, that file and
//! the app secrets nix lists for this box. From there:
//!
//! - the two locks are held here, as the verb held them on fds 9 and 7: the
//!   rebuild lock (`fleet.rebuildLock`, 20 minutes) and the site directory's
//!   (`SITE_LOCK`, 2 minutes), until the process ends;
//! - the plan is carried out by this machine's runner (nixos_runner.rs):
//!   refused or built, activated, looked at, undone;
//! - every other effect is one call of host/apply-run.sh `--step`, the effect
//!   on stdin and the reply on stdout, made of the verb's own helpers
//!   (host/lib.sh, host/site-lib.sh, host/grafana-lib.sh);
//! - the status file is written through `--status` at every phase and once at
//!   the end, in the verb's shape (`apply-status.json`).
//!
//! What it decides, each as the verb did, word for word where the page shows
//! the words: the operation id and the base it was planned against, the
//! apps.json format, the names an Apply may write, the engine override,
//! whether anything changed (the running generation's revision included),
//! the commit and its subject, reboot-required, the one retry of the
//! activation after 20 s, the check after it, and the push. Whatever goes wrong
//! after the first write is undone here, and the status says which of these it
//! came to (`Outcome`): nothing was changed; put back; not put back, with what
//! is left and the one command for it; applied and something is not well.
//!
//! Only a status file that cannot be written ends the run with the status
//! still `running`: the unit's reaper (`daedalus-apply-reaper`) marks it failed
//! and closes the quiet window, as it does for a run that was killed.
use super::nixos_runner::{Mode, Nixos};
use anyhow::{bail, Context, Result};
use daedalus_plan::document::{Observed, Probe, Runner};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The verb's `flock -w 1200 9`.
const REBUILD_WAIT: Duration = Duration::from_secs(1200);
/// The verb's `site_lock 120`.
const SITE_WAIT: Duration = Duration::from_secs(120);
/// The pause before the activation's one retry.
const RETRY_AFTER: Duration = Duration::from_secs(20);
/// The base files an operation names digests for (apply.rs `Base`).
const BASE_FILES: [&str; 5] = [
    "site.json",
    "apps.json",
    "nodes.json",
    "network.json",
    "modules.json",
];

/// The names an Apply may write, in the order the commit subject relies on:
/// site.json before every vault entry, the app secrets after the vault root
/// entries, README.md and daedalus.json last. nodes.json is never one: the
/// controller writes it (the nodes-file verb, wave 6.3.3). modules.json is
/// one, beside site.json, since the module keys left it (wave 6.5.5).
fn managed(app_secrets: &[String]) -> Vec<String> {
    let mut m: Vec<String> = [
        "apps.json",
        "site.json",
        "network.json",
        "modules.json",
        "vault/cloudflare-api-token.sops",
        "vault/github-app.sops",
        "vault/vercel-api-token.sops",
    ]
    .map(String::from)
    .to_vec();
    // Nix's list, from the committed registry; never a name the request gave.
    m.extend(
        app_secrets
            .iter()
            .filter(|s| s.starts_with("vault/apps/") && !s.contains(".."))
            .cloned(),
    );
    m.extend(["README.md".into(), "daedalus.json".into()]);
    m
}

/// What the commit's subject begins with: what was written, README.md and
/// daedalus.json aside (they ride every Apply and name nothing). site.json
/// beside exactly one vault file is a secret whose identity lives in the
/// document (the GitHub App's callback): `vault`.
fn prefix(written: &[String]) -> &'static str {
    let subject: Vec<&str> = written
        .iter()
        .map(String::as_str)
        .filter(|w| !matches!(*w, "README.md" | "daedalus.json"))
        .collect();
    match subject.as_slice() {
        ["apps.json"] => "apps",
        ["nodes.json"] => "nodes",
        ["site.json"] => "site",
        ["network.json"] => "network",
        ["modules.json"] => "modules",
        [first, ..] if first.starts_with("vault/") => "vault",
        ["site.json", second] if second.starts_with("vault/") => "vault",
        _ => "apply",
    }
}

/// The run's header, from host/apply-run.sh.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    pub id: String,
    /// The root-private copy of the payload.
    pub payload: PathBuf,
    /// `VAULT_APP_SECRETS`: `vault/apps/<name>-env.sops`, one per app.
    #[serde(default)]
    pub app_secrets: Vec<String>,
}

/// The facts nix gives the verb, from its environment.
#[derive(Clone, Debug)]
pub struct Env {
    pub lockfile: PathBuf,
    pub site_lock: PathBuf,
    pub operator_user: String,
    pub site_dir: String,
    pub engine_clone: String,
    pub flake: String,
    pub hostname: String,
    pub base_domain: String,
}
impl Env {
    fn from_env() -> Result<Self> {
        let var = |k: &str| std::env::var(k).with_context(|| format!("{k} is not set"));
        Ok(Env {
            lockfile: var("LOCKFILE")?.into(),
            site_lock: var("SITE_LOCK")?.into(),
            operator_user: var("OPERATOR_USER")?,
            site_dir: var("SITE_DIR")?,
            engine_clone: var("ENGINE_CLONE")?,
            flake: var("FLAKE")?,
            hostname: var("HOSTNAME")?,
            base_domain: var("BASE_DOMAIN")?,
        })
    }
}

/// A step's answer.
#[derive(Debug, PartialEq)]
pub enum Reply {
    Ok,
    Err(String),
    Value(Value),
}

/// How the host's half is reached: host/apply-run.sh, or a test's stand-in.
pub trait Steps {
    /// One effect's reply, or `None` when the step did not answer.
    fn step(&mut self, effect: &Value) -> Option<Reply>;
    /// Publish the status file.
    fn status(&mut self, status: &Value) -> bool;
    /// Take a lock, waiting up to `wait`; false when it was not had in time.
    fn lock(&mut self, path: &std::path::Path, wait: Duration) -> std::io::Result<bool>;
    fn sleep(&mut self, d: Duration);
}

/// host/apply-run.sh, called back with `--step` and `--status`; the locks
/// are this process's own.
pub struct Script {
    path: PathBuf,
    held: Vec<File>,
}
impl Script {
    fn call(&self, mode: &str, input: &Value) -> Option<String> {
        let mut child = Command::new(&self.path)
            .arg(mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .ok()?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = writeln!(stdin, "{input}");
        }
        let out = child.wait_with_output().ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }
}
impl Steps for Script {
    fn step(&mut self, effect: &Value) -> Option<Reply> {
        let line = self.call("--step", effect)?;
        let v: Value = serde_json::from_str(line.trim()).ok()?;
        match v["reply"].as_str()? {
            "ok" => Some(Reply::Ok),
            "err" => Some(Reply::Err(v["value"].as_str().unwrap_or("").to_owned())),
            "value" => Some(Reply::Value(v["value"].clone())),
            _ => None,
        }
    }
    fn status(&mut self, status: &Value) -> bool {
        self.call("--status", status).is_some()
    }
    fn lock(&mut self, path: &std::path::Path, wait: Duration) -> std::io::Result<bool> {
        let file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let since = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => {
                    self.held.push(file);
                    return Ok(true);
                }
                Err(std::fs::TryLockError::WouldBlock) if since.elapsed() < wait => {
                    std::thread::sleep(Duration::from_millis(500));
                }
                Err(std::fs::TryLockError::WouldBlock) => return Ok(false),
                Err(std::fs::TryLockError::Error(e)) => return Err(e),
            }
        }
    }
    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// One effect. A step that does not answer is a step that failed: the run
/// goes on to undo what it did rather than leaving it to nobody.
pub(super) fn ask(s: &mut impl Steps, effect: &Value) -> Reply {
    s.step(effect).unwrap_or_else(|| {
        Reply::Err(format!(
            "the {} step did not answer (see the journal)",
            effect["step"].as_str().unwrap_or("?")
        ))
    })
}

/// What a run left behind, in one word for the page and MCP. The status file
/// carries it beside `note`, the same thing in a sentence.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Outcome {
    /// It stopped before its first write, or found nothing to do.
    Unchanged,
    Applied,
    /// Built and committed; it takes effect at the next boot.
    NeedsReboot,
    /// Everything it had done was undone, and each undo answered.
    PutBack,
    /// Something it did is still there: `note` says what, and the next step.
    NotPutBack,
    /// Applied, and something the check looks at is not well.
    Unhealthy,
}
impl Outcome {
    fn word(self) -> &'static str {
        match self {
            Outcome::Unchanged => "unchanged",
            Outcome::Applied => "applied",
            Outcome::NeedsReboot => "needs-reboot",
            Outcome::PutBack => "put-back",
            Outcome::NotPutBack => "not-put-back",
            Outcome::Unhealthy => "unhealthy",
        }
    }
}

/// How a run ended. `Failed` is the verb's `fail`: the status says it and
/// the unit exits 1; `Lost` leaves the status at its phase for the reaper,
/// and is only a status file that could not be written.
#[derive(Debug, PartialEq)]
pub enum End {
    Done(&'static str),
    Failed(String, String),
    Lost,
}

/// What to undo beside the written files.
struct Undo {
    /// The restore commit, when this run may have committed.
    revert: Value,
    /// The activation to run again on the restored files, when one was tried.
    activation: Option<Mode>,
}

struct Run<'a, S: Steps> {
    s: &'a mut S,
    env: &'a Env,
    operation: String,
    /// HEAD when the run took its locks.
    before: String,
    commit: String,
    written: Vec<String>,
}

impl<S: Steps> Run<'_, S> {
    fn ask(&mut self, effect: Value) -> Reply {
        ask(self.s, &effect)
    }
    /// This machine's runner, over the same steps.
    fn runner(&mut self, mode: Mode) -> Nixos<'_, S> {
        Nixos {
            steps: self.s,
            mode,
        }
    }
    fn status(&mut self, state: &str, phase: &str, error: &str, end: (&str, &str)) -> bool {
        self.s.status(&json!({
            "state": state,
            "phase": phase,
            "outcome": end.0,
            "note": end.1,
            "error": error,
            "commit": self.commit,
            "operation": self.operation,
        }))
    }
    fn running(&mut self, phase: &str) -> bool {
        self.status("running", phase, "", ("", ""))
    }
    fn done(&mut self, phase: &'static str, error: &str, outcome: Outcome, note: &str) -> End {
        if self.status("done", phase, error, (outcome.word(), note)) {
            End::Done(phase)
        } else {
            End::Lost
        }
    }
    fn fail(&mut self, phase: &str, why: String, outcome: Outcome, note: &str) -> End {
        if self.status("failed", phase, &why, (outcome.word(), note)) {
            End::Failed(phase.into(), why)
        } else {
            End::Lost
        }
    }
    /// Stopped before the first write.
    fn unchanged(&mut self, phase: &str, why: impl Into<String>) -> End {
        self.fail(
            phase,
            why.into(),
            Outcome::Unchanged,
            "Nothing was changed.",
        )
    }
    /// Undo what this run did and say what came of it. Each undo rests on the
    /// one before: a restore commit or an activation over files that are not
    /// back would record, or run, the change it is meant to take away.
    fn put_back(&mut self, phase: &str, why: impl Into<String>, undo: Option<Undo>) -> End {
        if self.written.is_empty() {
            return self.unchanged(phase, why);
        }
        let mut stuck = Vec::new();
        for f in self.written.clone() {
            if self.ask(json!({"step": "restore", "name": f})) != Reply::Ok {
                stuck.push(format!("{}/{f}", self.env.site_dir));
            }
        }
        let files = stuck.is_empty();
        let committed = !self.commit.is_empty();
        let (mut reverted, mut activated) = (!committed, true);
        let mut activation = None;
        if let Some(undo) = undo {
            if committed && files {
                reverted = matches!(self.ask(undo.revert), Reply::Value(_));
            }
            if let Some(mode) = undo.activation {
                activated = files && self.runner(mode).undo().is_ok();
                activation = Some(mode.action);
            }
        }
        let at = match self.before.get(..7) {
            Some(short) => format!(" (commit {short})"),
            None => String::new(),
        };
        if files && reverted && activated {
            self.commit.clear();
            let note = match activation {
                Some(_) => format!(
                    "The files and the running system are back to what they were before this Apply{at}."
                ),
                None => format!(
                    "The files are back to what they were before this Apply{at}. The running system was never touched."
                ),
            };
            return self.fail(phase, why.into(), Outcome::PutBack, &note);
        }
        // Not back: every part that is not, and one command for all of them.
        let Env {
            flake,
            hostname,
            site_dir,
            ..
        } = self.env;
        let (mut left, mut run) = (Vec::new(), Vec::new());
        if !files {
            left.push(format!("{} still holds the new content", stuck.join(", ")));
            run.push(format!(
                "git -C {flake} restore --source={} --staged --worktree -- {}",
                if self.before.is_empty() {
                    "HEAD"
                } else {
                    &self.before
                },
                stuck.join(" ")
            ));
        }
        if !reverted {
            left.push(format!("commit {} still carries the change", self.commit));
            run.push(format!(
                "git -C {flake} commit -m 'Put back a failed Apply' -- {site_dir}"
            ));
        }
        if !activated {
            left.push("the running system may be part new and part old".into());
        }
        if let Some(action) = activation.filter(|_| !activated) {
            run.push(format!(
                "sudo nixos-rebuild {action} --flake {flake}#{hostname}"
            ));
        }
        let note = format!(
            "This Apply was not undone completely: {}. Next, on the home computer: {}",
            left.join("; "),
            run.join(" && ")
        );
        self.fail(phase, why.into(), Outcome::NotPutBack, &note)
    }
    fn log(&mut self, line: &str) {
        let _ = self.s.step(&json!({"step": "log-line", "text": line}));
    }
    /// Is what the Apply touched well? None when all is, else the sentence.
    fn unwell(
        &mut self,
        mode: Mode,
        before: Result<Observed, String>,
        probes: &[Probe],
    ) -> Option<String> {
        let found = before.and_then(|b| self.runner(mode).observe(&b.down, probes, true));
        let Ok(Observed { down, silent }) = found else {
            return Some("The change is applied, but the check after it did not answer, so nobody saw whether everything is well. Look at Health.".into());
        };
        let mut what = Vec::new();
        if !down.is_empty() {
            what.push(format!("{} not running", down.join(", ")));
        }
        if !silent.is_empty() {
            what.push(format!("{} not answering", silent.join(", ")));
        }
        (!what.is_empty()).then(|| {
            format!(
                "The change is applied, but something is not well: {}. Nothing was put back.",
                what.join("; ")
            )
        })
    }
}

/// The apps whose entry this Apply changes, and where each answers: what the
/// check after the activation asks. An app that is off, or still waits for its
/// first image, has nothing to answer with.
fn changed_apps(env: &Env, payload: &Value, facts: &Value) -> Vec<Probe> {
    let apps = |text: &Value| {
        text.as_str()
            .and_then(|t| serde_json::from_str::<Value>(t).ok())
            .and_then(|v| v["apps"].as_object().cloned())
            .unwrap_or_default()
    };
    let old = apps(&facts["apps"]);
    apps(&payload["files"]["apps.json"])
        .iter()
        .filter(|(name, a)| {
            old.get(*name) != Some(*a) && a["stage"] != "off" && a["awaitingImage"] != true
        })
        .map(|(name, a)| Probe {
            name: name.clone(),
            host: a["hostname"]
                .as_str()
                .map_or_else(|| format!("{name}.{}", env.base_domain), str::to_owned),
            path: a["auth"]["healthPath"].as_str().unwrap_or("/").to_owned(),
        })
        .collect()
}

/// The digest a base names for a file, as the verb's `base_digest` prints it.
fn base_moved(base: &Value, facts: &Value) -> Option<String> {
    if let Some(want) = base["head"].as_str().filter(|h| !h.is_empty()) {
        if facts["head"].as_str() != Some(want) {
            return Some("the checkout's HEAD moved since the Apply was planned".into());
        }
    }
    for f in BASE_FILES {
        let Some(want) = base["files"][f].as_str().filter(|d| !d.is_empty()) else {
            continue;
        };
        let got = facts["digests"][f].as_str().unwrap_or("unreadable");
        if got != want {
            return Some(format!("site/{f} changed since the Apply was planned"));
        }
    }
    None
}

/// The apps.json format check: a conversion is an explicit migration, so a
/// payload whose `[managedBy, version]` differs from the file's is stale.
fn apps_format_stale(payload: &Value, facts: &Value) -> bool {
    let Some(text) = payload["files"]["apps.json"].as_str() else {
        return false;
    };
    match &facts["apps"] {
        // No apps.json in the checkout: nothing to convert from.
        Value::Null => false,
        Value::String(current) => {
            let format = |t: &str| {
                serde_json::from_str::<Value>(t)
                    .ok()
                    .map(|v| (v["managedBy"].clone(), v["version"].clone()))
            };
            match (format(current), format(text)) {
                (Some(a), Some(b)) => a != b,
                _ => true,
            }
        }
        _ => true,
    }
}

fn reboot_note(env: &Env, reasons: &str, what: &str) -> String {
    format!(
        "{reasons}\n\n{what} Install it for the next boot and reboot:\n  sudo nixos-rebuild boot --flake {}#{} && sudo systemctl reboot",
        env.flake, env.hostname
    )
}

fn is_operation(id: &str) -> bool {
    id.len() == 16
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The Apply, from its payload to its end.
pub fn apply<S: Steps>(s: &mut S, env: &Env, payload: &Value, app_secrets: &[String]) -> End {
    let raw_op = payload["operation"].as_str().unwrap_or("");
    let mut run = Run {
        s,
        env,
        operation: String::new(),
        before: String::new(),
        commit: String::new(),
        written: Vec::new(),
    };
    // Every Apply is an operation the controller planned (agent
    // controller/api/apply.rs): its id goes into the status and the commit's
    // `Daedalus-Operation:` trailer (host/apply-reconcile.sh finds it there).
    if !is_operation(raw_op) {
        return run.unchanged(
            "validating",
            "the operation id is not sixteen lowercase hex.",
        );
    }
    run.operation = raw_op.to_owned();

    if !run.running("waiting") {
        return End::Lost;
    }
    match run.s.lock(&env.lockfile, REBUILD_WAIT) {
        Ok(true) => {}
        _ => {
            return run.unchanged("waiting", format!(
                "another rebuild held {} for 20 minutes (flake-autoupgrade, or a manual nixos-rebuild).",
                env.lockfile.display()
            ))
        }
    }
    match run.s.lock(&env.site_lock, SITE_WAIT) {
        Ok(true) => {}
        _ => {
            return run.unchanged(
                "waiting",
                format!(
                    "a secret write held {} for 2 minutes.",
                    env.site_lock.display()
                ),
            )
        }
    }

    // The base, under the locks, before a byte is written.
    let facts = match run.ask(json!({"step": "facts"})) {
        Reply::Value(v) => v,
        _ => return run.unchanged("validating", "the configuration checkout cannot be read."),
    };
    if let Some(moved) = base_moved(&payload["base"], &facts) {
        return run.unchanged("validating", format!("stale: {moved}. Apply again."));
    }
    run.before = facts["head"].as_str().unwrap_or("").to_owned();
    if !run.running("validating") {
        return End::Lost;
    }
    if apps_format_stale(payload, &facts) {
        return run.unchanged("validating", "stale: apps.json format changed.");
    }
    let summary = payload["summary"]
        .as_str()
        .unwrap_or("update app registry")
        .to_owned();
    let actor = payload["actor"].as_str().unwrap_or("daedalus").to_owned();

    // ── write ────────────────────────────────────────────────────────────
    if !run.running("writing") {
        return End::Lost;
    }
    let Some(files) = payload["files"].as_object() else {
        return run.unchanged("writing", "the payload carries no map of files");
    };
    if files.get("nodes.json").is_some_and(Value::is_string) {
        run.log("apply: nodes.json in the payload is not written: your home writes it");
    }
    let names = managed(app_secrets);
    for f in &names {
        if !files.get(f).is_some_and(Value::is_string) {
            continue;
        }
        // Recorded once this run's backup exists, and before the put, so a
        // put that fails is still restored by name.
        if run.ask(json!({"step": "backup", "name": f})) != Reply::Ok {
            let why = format!(
                "could not keep the previous bytes of {f} as {}, so it was not written (see the journal)",
                env.operator_user
            );
            return run.put_back("writing", why, None);
        }
        run.written.push(f.clone());
        if run.ask(json!({"step": "put", "name": f})) != Reply::Ok {
            let why = format!(
                "could not write {f} into {} as {} (see the journal)",
                env.site_dir, env.operator_user
            );
            return run.put_back("writing", why, None);
        }
    }
    if run.written.is_empty() {
        return run.unchanged(
            "writing",
            format!("the payload carries none of {}", names.join(" ")),
        );
    }
    // From here on a status that cannot be written does not end the run: the
    // files are in place, and leaving them there half applied is worse than a
    // page that shows an older phase. The last write decides (`done`, `fail`).

    // ── the engine override, read after the write ─────────────────────────
    let overridden = match run.ask(json!({"step": "override"})) {
        Reply::Value(v) => v,
        _ => return run.put_back("writing", "the engine override cannot be read", None),
    };
    let engine = overridden["on"] == true;
    if engine && overridden["clone"] != true {
        let why = format!(
            "the engine override is on, but {} holds no engine clone (no flake.nix). Nothing was rebuilt.",
            env.engine_clone
        );
        return run.put_back("writing", why, None);
    }
    let (activate, activate_phase, done_phase) = if engine {
        ("test", "testing", "tested")
    } else {
        ("switch", "switching", "complete")
    };
    let mode = Mode {
        action: activate,
        engine,
    };

    // ── stage, and the no-change exit ─────────────────────────────────────
    run.running("committing");
    if run.ask(json!({"step": "stage", "names": run.written})) != Reply::Ok {
        return run.put_back("committing", "git add failed", None);
    }
    let changes = match run.ask(json!({"step": "changes", "names": run.written})) {
        Reply::Value(v) => v,
        _ => return run.put_back("committing", "the checkout's changes cannot be read", None),
    };
    // An app secret and nodes.json are committed when written, so nothing
    // this Apply writes moves and the running generation still lacks them:
    // pending while they differ between its revision and HEAD, or while the
    // revision is unknown.
    let revision = changes["revision"].as_str().unwrap_or("");
    let revision = revision.strip_suffix("-dirty").unwrap_or(revision);
    let pending = revision.is_empty() || changes["secretsMoved"] != false;
    let versioned = changes["toplevel"].as_str().is_some_and(|t| !t.is_empty());
    if versioned && changes["unchanged"] == true && !pending {
        return run.done("no-change", "", Outcome::Unchanged, "Nothing was changed.");
    }

    // ── the plan, refused or built, before anything is committed ──────────
    run.running("building");
    let _ = run.ask(json!({"step": "log-reset"}));
    let mut runner = run.runner(mode);
    let checked = runner.plan().and_then(|plan| runner.check(&plan));
    let reboot = match checked {
        Ok(checked) => checked.at_boot,
        Err(why) => return run.put_back("building", why, None),
    };

    // ── commit, if the operator's switch asks ─────────────────────────────
    let want_commit = payload["commit"] == true;
    let prefix = prefix(&run.written);
    let trailer = format!("Daedalus-Operation: {}", run.operation);
    let revert = json!({"step": "commit",
        "subject": format!("{prefix}: revert — {summary} (the rebuild failed)"),
        "actor": actor, "names": run.written, "trailer": trailer});
    if want_commit {
        let subject = format!("{prefix}: {summary}");
        match run.ask(json!({"step": "commit", "subject": subject, "actor": actor,
                             "names": run.written, "trailer": trailer}))
        {
            Reply::Value(v) => run.commit = v.as_str().unwrap_or("").to_owned(),
            _ => {
                // Whether it landed all the same is the checkout's to say; when
                // it cannot, a restore commit over it is right either way.
                run.commit = match run.ask(json!({"step": "facts"})) {
                    Reply::Value(now) if now["head"] == facts["head"] => String::new(),
                    Reply::Value(now) => now["head"].as_str().unwrap_or("HEAD").to_owned(),
                    _ => "HEAD".to_owned(),
                };
                let undo = Undo {
                    revert,
                    activation: None,
                };
                return run.put_back("committing", "git commit failed", Some(undo));
            }
        }
    }

    // ── activate, unless the generation needs a reboot ────────────────────
    let mut unwell = None;
    if let Some(reasons) = &reboot {
        run.log(reasons);
    } else {
        run.running(activate_phase);
        let before = run.runner(mode).observe(&[], &[], false);
        // Its restarts are planned: hold back the alerts they set off.
        let _ = run.ask(json!({"step": "quiet-begin",
            "text": format!("daedalus Apply {}: planned restarts", run.operation)}));
        if run.runner(mode).apply().is_err() {
            run.log(&format!(
                "{activate} failed once — retrying in 20s before rolling back"
            ));
            run.s.sleep(RETRY_AFTER);
            if let Err(tail) = run.runner(mode).apply() {
                // The tail is the failed activation's, taken before the
                // rollback's own appends to the log.
                let undo = Undo {
                    revert,
                    activation: Some(mode),
                };
                return run.put_back(activate_phase, tail, Some(undo));
            }
            run.log(&format!(
                "{activate} succeeded on retry (first failure was transient)"
            ));
        }
        run.running("checking");
        unwell = run.unwell(mode, before, &changed_apps(env, payload, &facts));
    }

    // ── push, when this Apply committed ───────────────────────────────────
    run.running("pushing");
    if want_commit && !run.commit.is_empty() && run.ask(json!({"step": "push"})) != Reply::Ok {
        run.log("push failed (the switch succeeded; the commit is local only)");
    }
    if let Some(reasons) = reboot {
        let note = reboot_note(
            env,
            &reasons,
            "Nothing was activated; the change is committed and built.",
        );
        return run.done(
            "reboot-required",
            &note,
            Outcome::NeedsReboot,
            "The change takes effect at the next boot.",
        );
    }
    match unwell {
        Some(note) => run.done(done_phase, "", Outcome::Unhealthy, &note),
        None => run.done(done_phase, "", Outcome::Applied, "The change is applied."),
    }
}

/// `daedalus-agent apply-run --step <script>`, the header on stdin.
pub fn run(args: &[String]) -> Result<()> {
    let script = match args {
        [flag, path] if flag == "--step" => PathBuf::from(path),
        _ => bail!("usage: daedalus-agent apply-run --step SCRIPT (host/apply-run.sh starts it)"),
    };
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    let header: Header = serde_json::from_str(&input).context("the run's header")?;
    let env = Env::from_env()?;
    let payload: Value =
        serde_json::from_slice(&std::fs::read(&header.payload).context("the run's payload")?)
            .context("the payload is not JSON")?;
    let _ = header.id;
    let mut steps = Script {
        path: script,
        held: Vec::new(),
    };
    match apply(&mut steps, &env, &payload, &header.app_secrets) {
        End::Done(_) => Ok(()),
        End::Failed(phase, why) => {
            eprintln!("apply failed at {phase}: {why}");
            std::process::exit(1)
        }
        End::Lost => {
            eprintln!("apply: the status could not be written; the reaper marks the run");
            std::process::exit(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A host that answers from a script of replies and records every call.
    #[derive(Default)]
    struct Fake {
        replies: BTreeMap<String, Vec<Reply>>,
        calls: Vec<Value>,
        statuses: Vec<Value>,
        locks: Vec<bool>,
        slept: Vec<Duration>,
        /// Steps that do not answer.
        silent: Vec<&'static str>,
    }
    impl Fake {
        fn on(mut self, step: &str, r: Reply) -> Self {
            self.replies.entry(step.into()).or_default().push(r);
            self
        }
        fn steps(&self, name: &str) -> Vec<&Value> {
            self.calls.iter().filter(|c| c["step"] == name).collect()
        }
        fn last(&self) -> &Value {
            self.statuses.last().unwrap()
        }
        fn logged(&self) -> Vec<String> {
            self.steps("log-line")
                .iter()
                .map(|c| c["text"].as_str().unwrap().to_owned())
                .collect()
        }
    }
    impl Steps for Fake {
        fn step(&mut self, effect: &Value) -> Option<Reply> {
            self.calls.push(effect.clone());
            let name = effect["step"].as_str().unwrap().to_owned();
            if self.silent.contains(&name.as_str()) {
                return None;
            }
            let queue = self.replies.entry(name.clone()).or_default();
            if !queue.is_empty() {
                return Some(queue.remove(0));
            }
            Some(match name.as_str() {
                "facts" => Reply::Value(
                    json!({"head": "h1", "digests": {"site.json": "d1"}, "apps": null}),
                ),
                "override" => Reply::Value(json!({"on": false, "clone": false})),
                "changes" => Reply::Value(json!({"toplevel": "/etc/nixos", "unchanged": false,
                                                 "revision": "r1", "secretsMoved": false})),
                "commit" => Reply::Value(json!("abc1234")),
                "reboot-check" => Reply::Value(json!({"reasons": null})),
                "plan" => Reply::Value(
                    serde_json::from_str(include_str!("../../../nix/tests/plan.json")).unwrap(),
                ),
                "observe" => Reply::Value(json!({"down": [], "silent": []})),
                _ => Reply::Ok,
            })
        }
        fn status(&mut self, status: &Value) -> bool {
            self.statuses.push(status.clone());
            true
        }
        fn lock(&mut self, _: &std::path::Path, _: Duration) -> std::io::Result<bool> {
            Ok(if self.locks.is_empty() {
                true
            } else {
                self.locks.remove(0)
            })
        }
        fn sleep(&mut self, d: Duration) {
            self.slept.push(d);
        }
    }
    fn env() -> Env {
        Env {
            lockfile: "/run/lock/fleet-rebuild.lock".into(),
            site_lock: "/run/lock/site.lock".into(),
            operator_user: "op".into(),
            site_dir: "/etc/nixos/site".into(),
            engine_clone: "/home/op/projects/daedalus".into(),
            flake: "/etc/nixos".into(),
            hostname: "box".into(),
            base_domain: "example.org".into(),
        }
    }
    fn payload() -> Value {
        json!({"operation": "0123456789abcdef", "commit": true, "summary": "site edit",
               "actor": "op", "base": {"head": "h1", "files": {"site.json": "d1"}},
               "files": {"site.json": "{}\n", "README.md": "#\n", "daedalus.json": "{}\n"}})
    }

    #[test]
    fn an_apply_writes_builds_commits_switches_and_pushes() {
        let mut f = Fake::default();
        assert_eq!(
            apply(&mut f, &env(), &payload(), &[]),
            End::Done("complete")
        );
        let order: Vec<&str> = f
            .calls
            .iter()
            .map(|c| c["step"].as_str().unwrap())
            .collect();
        assert_eq!(
            order,
            [
                "facts",
                "backup",
                "put",
                "backup",
                "put",
                "backup",
                "put",
                "override",
                "stage",
                "changes",
                "log-reset",
                "plan",
                "check",
                "reboot-check",
                "commit",
                "observe",
                "quiet-begin",
                "apply",
                "observe",
                "push"
            ]
        );
        assert_eq!(f.steps("commit")[0]["subject"], "site: site edit");
        assert_eq!(
            f.steps("commit")[0]["trailer"],
            "Daedalus-Operation: 0123456789abcdef"
        );
        assert_eq!(f.steps("apply")[0]["action"], "switch");
        let phases: Vec<&str> = f
            .statuses
            .iter()
            .map(|s| s["phase"].as_str().unwrap())
            .collect();
        assert_eq!(
            phases,
            [
                "waiting",
                "validating",
                "writing",
                "committing",
                "building",
                "switching",
                "checking",
                "pushing",
                "complete"
            ]
        );
        assert_eq!(f.last()["commit"], "abc1234");
        assert_eq!(f.last()["operation"], "0123456789abcdef");
    }

    #[test]
    fn an_operation_is_required_and_a_moved_base_is_stale() {
        let mut f = Fake::default();
        let mut p = payload();
        p["operation"] = json!("NOT-HEX");
        assert!(
            matches!(apply(&mut f, &env(), &p, &[]), End::Failed(ref ph, _) if ph == "validating")
        );
        assert!(f.calls.is_empty(), "nothing ran before the id was checked");

        let mut f = Fake::default().on("facts", Reply::Value(json!({"head": "h2", "digests": {}})));
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(
            f.last()["error"],
            "stale: the checkout's HEAD moved since the Apply was planned. Apply again."
        );
        let mut f = Fake::default().on(
            "facts",
            Reply::Value(json!({"head": "h1", "digests": {"site.json": "other"}})),
        );
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(
            f.last()["error"],
            "stale: site/site.json changed since the Apply was planned. Apply again."
        );
        assert!(f.steps("backup").is_empty());
    }

    #[test]
    fn locks_held_elsewhere_end_the_run_before_anything_is_read() {
        let mut f = Fake {
            locks: vec![false],
            ..Default::default()
        };
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(f.last()["phase"], "waiting");
        assert!(f.last()["error"]
            .as_str()
            .unwrap()
            .starts_with("another rebuild held /run/lock/fleet-rebuild.lock for 20 minutes"));
        let mut f = Fake {
            locks: vec![true, false],
            ..Default::default()
        };
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(
            f.last()["error"],
            "a secret write held /run/lock/site.lock for 2 minutes."
        );
        assert!(f.calls.is_empty());
    }

    #[test]
    fn a_converted_registry_is_stale() {
        let mut p = payload();
        p["files"]["apps.json"] = json!(r#"{"managedBy":"daedalus","version":3}"#);
        let current = json!({"head": "h1", "digests": {"site.json": "d1"},
                             "apps": r#"{"managedBy":"daedalus","version":2,"apps":{}}"#});
        let mut f = Fake::default().on("facts", Reply::Value(current));
        apply(&mut f, &env(), &p, &[]);
        assert_eq!(f.last()["error"], "stale: apps.json format changed.");
        let same = json!({"head": "h1", "digests": {"site.json": "d1"},
                          "apps": r#"{"managedBy":"daedalus","version":3}"#});
        let mut f = Fake::default().on("facts", Reply::Value(same));
        assert_eq!(apply(&mut f, &env(), &p, &[]), End::Done("complete"));
    }

    #[test]
    fn only_managed_names_are_written_and_nodes_json_never() {
        let mut p = payload();
        p["files"]["nodes.json"] = json!("[]");
        p["files"]["../etc/passwd"] = json!("x");
        p["files"]["vault/apps/iris-env.sops"] = json!("c");
        p["files"]["vault/apps/ghost-env.sops"] = json!("c");
        p["files"]["modules.json"] = json!("{}");
        let mut f = Fake::default();
        apply(&mut f, &env(), &p, &["vault/apps/iris-env.sops".into()]);
        let put: Vec<&str> = f
            .steps("put")
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            put,
            [
                "site.json",
                "modules.json",
                "vault/apps/iris-env.sops",
                "README.md",
                "daedalus.json"
            ]
        );
        assert_eq!(
            f.logged(),
            ["apply: nodes.json in the payload is not written: your home writes it"]
        );
        let mut p = payload();
        p["files"] = json!({"other.json": "x"});
        let mut f = Fake::default();
        apply(&mut f, &env(), &p, &[]);
        assert!(f.last()["error"].as_str().unwrap().starts_with(
            "the payload carries none of apps.json site.json network.json modules.json vault/"
        ));
    }

    #[test]
    fn a_failed_backup_or_put_restores_what_was_written() {
        let mut f = Fake::default()
            .on("backup", Reply::Ok)
            .on("put", Reply::Ok)
            .on("backup", Reply::Err(String::new()));
        apply(&mut f, &env(), &payload(), &[]);
        let restored: Vec<&str> = f
            .steps("restore")
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect();
        assert_eq!(restored, ["site.json"]);
        assert_eq!(f.last()["error"], "could not keep the previous bytes of README.md as op, so it was not written (see the journal)");
        let mut f = Fake::default().on("put", Reply::Err(String::new()));
        apply(&mut f, &env(), &payload(), &[]);
        let restored: Vec<&str> = f
            .steps("restore")
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect();
        assert_eq!(restored, ["site.json"]);
        assert_eq!(
            f.last()["error"],
            "could not write site.json into /etc/nixos/site as op (see the journal)"
        );
    }

    #[test]
    fn the_engine_override_tests_instead_of_switching() {
        let mut f =
            Fake::default().on("override", Reply::Value(json!({"on": true, "clone": true})));
        assert_eq!(apply(&mut f, &env(), &payload(), &[]), End::Done("tested"));
        for step in ["plan", "check", "apply"] {
            assert_eq!(f.steps(step)[0]["engine"], true);
        }
        assert_eq!(f.steps("apply")[0]["action"], "test");
        assert!(f.statuses.iter().any(|s| s["phase"] == "testing"));
        let mut f = Fake::default().on(
            "override",
            Reply::Value(json!({"on": true, "clone": false})),
        );
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(f.last()["error"], "the engine override is on, but /home/op/projects/daedalus holds no engine clone (no flake.nix). Nothing was rebuilt.");
        assert_eq!(f.steps("restore").len(), 3);
        assert!(f.steps("plan").is_empty());
    }

    #[test]
    fn nothing_changed_ends_without_a_build_unless_a_secret_is_pending() {
        let same = |rev: &str, moved: bool| {
            Reply::Value(json!({"toplevel": "/etc/nixos", "unchanged": true,
                                "revision": rev, "secretsMoved": moved}))
        };
        let mut f = Fake::default().on("changes", same("r1-dirty", false));
        assert_eq!(
            apply(&mut f, &env(), &payload(), &[]),
            End::Done("no-change")
        );
        assert!(f.steps("plan").is_empty());
        // An app secret committed since the running generation: rebuild.
        let mut f = Fake::default().on("changes", same("r1", true));
        assert_eq!(
            apply(&mut f, &env(), &payload(), &[]),
            End::Done("complete")
        );
        // An unknown revision counts as pending.
        let mut f = Fake::default().on("changes", same("", false));
        assert_eq!(
            apply(&mut f, &env(), &payload(), &[]),
            End::Done("complete")
        );
        // A plain directory is never "unchanged".
        let mut f = Fake::default().on(
            "changes",
            Reply::Value(
                json!({"toplevel": "", "unchanged": true, "revision": "r1", "secretsMoved": false}),
            ),
        );
        assert_eq!(
            apply(&mut f, &env(), &payload(), &[]),
            End::Done("complete")
        );
    }

    #[test]
    fn a_failed_build_restores_and_commits_nothing() {
        let mut f = Fake::default().on("check", Reply::Err("error: assertion".into()));
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(f.last()["phase"], "building");
        assert_eq!(f.last()["error"], "error: assertion");
        assert_eq!(f.steps("restore").len(), 3);
        assert!(f.steps("commit").is_empty());
    }

    #[test]
    fn a_plan_the_runner_refuses_starts_nothing() {
        let mut newer: Value =
            serde_json::from_str(include_str!("../../../nix/tests/plan.json")).unwrap();
        newer["apps"]["metube"]["runs"]["metube"]["devices"] = json!(["/dev/dri"]);
        for (plan, why) in [
            (Reply::Value(newer), "unknown field `devices`"),
            (
                Reply::Err("error: plan for box: its runner (nixos) cannot".into()),
                "cannot",
            ),
        ] {
            let mut f = Fake::default().on("plan", plan);
            apply(&mut f, &env(), &payload(), &[]);
            assert!(f.last()["error"].as_str().unwrap().contains(why));
            assert_eq!(f.last()["outcome"], "put-back");
            for step in ["check", "commit", "apply", "undo"] {
                assert!(f.steps(step).is_empty(), "{step}");
            }
        }
    }

    #[test]
    fn a_reboot_level_change_is_built_and_committed_but_not_activated() {
        let mut f = Fake::default().on(
            "reboot-check",
            Reply::Value(json!({"reasons": "kernel 6.18 → 6.19"})),
        );
        assert_eq!(
            apply(&mut f, &env(), &payload(), &[]),
            End::Done("reboot-required")
        );
        assert!(f.steps("apply").is_empty());
        assert!(f.steps("quiet-begin").is_empty());
        assert_eq!(f.steps("push").len(), 1);
        assert_eq!(
            f.last()["error"],
            "kernel 6.18 → 6.19\n\nNothing was activated; the change is committed and built. Install it for the next boot and reboot:\n  sudo nixos-rebuild boot --flake /etc/nixos#box && sudo systemctl reboot"
        );
    }

    #[test]
    fn a_failed_switch_is_retried_once_after_twenty_seconds() {
        let mut f = Fake::default().on("apply", Reply::Err("unit failed".into()));
        assert_eq!(
            apply(&mut f, &env(), &payload(), &[]),
            End::Done("complete")
        );
        assert_eq!(f.slept, [RETRY_AFTER]);
        assert_eq!(
            f.logged(),
            [
                "switch failed once — retrying in 20s before rolling back",
                "switch succeeded on retry (first failure was transient)"
            ]
        );
    }

    #[test]
    fn a_switch_that_fails_twice_rolls_back_with_a_restore_commit() {
        let mut f = Fake::default()
            .on("apply", Reply::Err("first".into()))
            .on("apply", Reply::Err("second".into()));
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(f.last()["phase"], "switching");
        assert_eq!(f.last()["error"], "second");
        assert_eq!(f.last()["commit"], "");
        let commits = f.steps("commit");
        assert_eq!(commits.len(), 2);
        assert_eq!(
            commits[1]["subject"],
            "site: revert — site edit (the rebuild failed)"
        );
        assert_eq!(f.steps("undo").len(), 1, "the rollback activates again");
        assert!(f.steps("push").is_empty());
        // Without the commit switch: no restore commit, nothing pushed.
        let mut p = payload();
        p["commit"] = json!(false);
        let mut f = Fake::default()
            .on("apply", Reply::Err("first".into()))
            .on("apply", Reply::Err("second".into()));
        apply(&mut f, &env(), &p, &[]);
        assert!(f.steps("commit").is_empty());
        let mut f = Fake::default()
            .on("apply", Reply::Err("first".into()))
            .on("apply", Reply::Err("second".into()))
            .on("commit", Reply::Value(json!("abc")))
            .on("commit", Reply::Err("index.lock".into()));
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(f.last()["outcome"], "not-put-back");
    }

    #[test]
    fn a_failed_push_is_logged_not_failed() {
        let mut f = Fake::default().on("push", Reply::Err("network".into()));
        assert_eq!(
            apply(&mut f, &env(), &payload(), &[]),
            End::Done("complete")
        );
        assert_eq!(
            f.logged(),
            ["push failed (the switch succeeded; the commit is local only)"]
        );
        let mut f = Fake::default().on("stage", Reply::Err(String::new()));
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(f.last()["error"], "git add failed");
        let mut f = Fake::default().on("commit", Reply::Err(String::new()));
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(f.last()["error"], "git commit failed");
        assert!(f.steps("apply").is_empty());
    }

    #[test]
    fn subjects_name_what_was_written() {
        let w = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            prefix(&w(&["apps.json", "README.md", "daedalus.json"])),
            "apps"
        );
        assert_eq!(prefix(&w(&["site.json", "README.md"])), "site");
        assert_eq!(prefix(&w(&["modules.json"])), "modules");
        assert_eq!(prefix(&w(&["vault/apps/iris-env.sops"])), "vault");
        assert_eq!(prefix(&w(&["site.json", "vault/github-app.sops"])), "vault");
        assert_eq!(
            prefix(&w(&[
                "site.json",
                "vault/github-app.sops",
                "vault/cloudflare-api-token.sops"
            ])),
            "apply"
        );
        assert_eq!(prefix(&w(&["site.json", "modules.json"])), "apply");
        assert_eq!(prefix(&w(&["apps.json", "site.json"])), "apply");
    }

    /// The run's last word: state, outcome and note.
    fn end(f: &Fake) -> (&str, &str, &str) {
        let s = f.last();
        (
            s["state"].as_str().unwrap(),
            s["outcome"].as_str().unwrap(),
            s["note"].as_str().unwrap(),
        )
    }
    fn failing_switch() -> Fake {
        Fake::default()
            .on("apply", Reply::Err("first".into()))
            .on("apply", Reply::Err("second".into()))
    }
    const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    /// A host at a full-length HEAD, and the payload planned on it.
    fn at_head(f: Fake) -> (Fake, Value) {
        let mut p = payload();
        p["base"] = json!({"head": HEAD});
        (
            f.on(
                "facts",
                Reply::Value(json!({"head": HEAD, "digests": {}, "apps": null})),
            ),
            p,
        )
    }

    #[test]
    fn a_run_that_changed_nothing_says_so() {
        let mut f = Fake {
            locks: vec![false],
            ..Default::default()
        };
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(end(&f), ("failed", "unchanged", "Nothing was changed."));
        let mut f = Fake {
            silent: vec!["facts"],
            ..Default::default()
        };
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(end(&f).1, "unchanged");
        assert!(f.steps("backup").is_empty());
        // The first backup fails: nothing was written yet.
        let mut f = Fake::default().on("backup", Reply::Err(String::new()));
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(end(&f).1, "unchanged");
        assert!(f.steps("restore").is_empty());
    }

    #[test]
    fn a_failure_before_the_switch_puts_the_files_back() {
        let note = "The files are back to what they were before this Apply (commit aaaaaaa). The running system was never touched.";
        for f in [
            Fake::default().on("stage", Reply::Err(String::new())),
            Fake::default().on("check", Reply::Err("no".into())),
            Fake::default().on("commit", Reply::Err(String::new())),
            Fake {
                silent: vec!["override"],
                ..Default::default()
            },
            Fake {
                silent: vec!["stage"],
                ..Default::default()
            },
            Fake {
                silent: vec!["changes"],
                ..Default::default()
            },
            Fake {
                silent: vec!["reboot-check"],
                ..Default::default()
            },
        ] {
            let (f, p) = at_head(f);
            // A failed commit asks where HEAD is again.
            let mut f = f.on("facts", Reply::Value(json!({"head": HEAD})));
            apply(&mut f, &env(), &p, &[]);
            assert_eq!(end(&f), ("failed", "put-back", note), "{:?}", f.last());
            assert_eq!(f.steps("restore").len(), 3);
            assert_eq!(f.last()["commit"], "");
            assert!(f.steps("apply").is_empty(), "nothing was activated");
        }
    }

    #[test]
    fn a_failed_switch_says_what_it_was_put_back_to() {
        let (mut f, p) = at_head(failing_switch());
        apply(&mut f, &env(), &p, &[]);
        assert_eq!(
            end(&f),
            (
                "failed",
                "put-back",
                "The files and the running system are back to what they were before this Apply (commit aaaaaaa)."
            )
        );
    }

    #[test]
    fn a_file_that_cannot_be_restored_is_not_put_back() {
        let (f, p) = at_head(Fake::default());
        let mut f = f
            .on("check", Reply::Err("no".into()))
            .on("restore", Reply::Err(String::new()));
        apply(&mut f, &env(), &p, &[]);
        assert_eq!(
            end(&f),
            (
                "failed",
                "not-put-back",
                "This Apply was not undone completely: /etc/nixos/site/site.json still holds the new content. Next, on the home computer: git -C /etc/nixos restore --source=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa --staged --worktree -- /etc/nixos/site/site.json"
            )
        );
        assert_eq!(f.steps("restore").len(), 3, "the others are still restored");
        // After a switch: nothing is committed or activated over it.
        let mut f = failing_switch().on("restore", Reply::Err(String::new()));
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(f.steps("commit").len(), 1);
        assert!(f.steps("undo").is_empty());
        assert_eq!(f.last()["commit"], "abc1234");
        let note = end(&f).2;
        assert!(note.contains("commit abc1234 still carries the change; the running system may be"));
        assert!(note.ends_with("&& sudo nixos-rebuild switch --flake /etc/nixos#box"));
    }

    #[test]
    fn a_failed_restore_commit_is_not_put_back() {
        let mut f = failing_switch()
            .on("commit", Reply::Value(json!("abc1234")))
            .on("commit", Reply::Err("index.lock".into()));
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(f.last()["commit"], "abc1234", "it is still the last commit");
        assert_eq!(
            end(&f),
            (
                "failed",
                "not-put-back",
                "This Apply was not undone completely: commit abc1234 still carries the change. Next, on the home computer: git -C /etc/nixos commit -m 'Put back a failed Apply' -- /etc/nixos/site"
            )
        );
        assert_eq!(f.steps("undo").len(), 1, "the system still goes back");
    }

    #[test]
    fn a_failed_switch_back_is_not_put_back() {
        let mut f = failing_switch().on("undo", Reply::Err("third".into()));
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(f.last()["error"], "second", "the first cause stays");
        assert_eq!(
                end(&f),
                (
                    "failed",
                    "not-put-back",
                    "This Apply was not undone completely: the running system may be part new and part old. Next, on the home computer: sudo nixos-rebuild switch --flake /etc/nixos#box"
                )
            );
    }

    #[test]
    fn a_commit_that_landed_though_it_failed_is_reverted() {
        for after in [Some(json!({"head": "bbbb"})), None] {
            let (f, p) = at_head(Fake::default().on("commit", Reply::Err(String::new())));
            let mut f = f.on(
                "facts",
                after.map_or(Reply::Err(String::new()), Reply::Value),
            );
            apply(&mut f, &env(), &p, &[]);
            assert_eq!(f.steps("commit").len(), 2);
            assert_eq!(end(&f).1, "put-back");
        }
    }

    #[test]
    fn an_apply_that_leaves_something_unwell_names_it_and_undoes_nothing() {
        let mut p = payload();
        p["files"]["apps.json"] = json!(json!({"apps": {
            "same": {"stage": "live"},
            "iris": {"stage": "live", "auth": {"healthPath": "/api/healthz"}},
            "named": {"stage": "lab", "hostname": "n.example.org"},
            "off": {"stage": "off"},
            "new": {"stage": "live", "awaitingImage": true},
        }})
        .to_string());
        let facts = json!({"head": "h1", "digests": {"site.json": "d1"},
                           "apps": json!({"apps": {"same": {"stage": "live"}}}).to_string()});
        let mut f = Fake::default()
            .on("facts", Reply::Value(facts))
            .on(
                "observe",
                Reply::Value(json!({"down": ["old.service"], "silent": []})),
            )
            .on(
                "observe",
                Reply::Value(json!({"down": ["podman-x.service"], "silent": ["iris"]})),
            );
        assert_eq!(apply(&mut f, &env(), &p, &[]), End::Done("complete"));
        assert_eq!(
            end(&f),
            (
                "done",
                "unhealthy",
                "The change is applied, but something is not well: podman-x.service not running; iris not answering. Nothing was put back."
            )
        );
        assert_eq!(f.steps("observe")[1]["known"], json!(["old.service"]));
        assert_eq!(
            f.steps("observe")[1]["probes"],
            json!([{"name": "iris", "host": "iris.example.org", "path": "/api/healthz"},
                   {"name": "named", "host": "n.example.org", "path": "/"}])
        );
        assert!(f.steps("restore").is_empty());
        assert_eq!(f.steps("push").len(), 1);
        // A check nobody answered is never "all well".
        let look = || Reply::Value(json!({"down": [], "silent": []}));
        for f in [
            Fake::default().on("observe", Reply::Err(String::new())),
            Fake::default()
                .on("observe", look())
                .on("observe", Reply::Err(String::new())),
        ] {
            let mut f = f;
            apply(&mut f, &env(), &payload(), &[]);
            assert_eq!(end(&f).1, "unhealthy");
        }
        let mut f = Fake::default();
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(end(&f), ("done", "applied", "The change is applied."));
    }
}
