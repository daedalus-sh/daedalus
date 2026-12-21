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
//! activation after 20 s, the rollback with its restore commit, and the push.
//!
//! A step that does not answer ends the run with exit 1 and the status still
//! `running` at its phase: the unit's reaper (`daedalus-apply-reaper`) marks it
//! failed and closes the quiet window, as for the verb.
use anyhow::{bail, Context, Result};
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

/// How a run ended. `Failed` is the verb's `fail`: the status says it and
/// the unit exits 1; `Lost` leaves the status at its phase for the reaper.
#[derive(Debug, PartialEq)]
pub enum End {
    Done(&'static str),
    Failed(String, String),
    Lost,
}

struct Run<'a, S: Steps> {
    s: &'a mut S,
    operation: String,
    commit: String,
    written: Vec<String>,
}

/// One step that must answer, or the run is lost.
macro_rules! ask {
    ($run:expr, $effect:expr) => {
        match $run.s.step(&$effect) {
            Some(r) => r,
            None => return End::Lost,
        }
    };
}

impl<S: Steps> Run<'_, S> {
    fn status(&mut self, state: &str, phase: &str, error: &str) -> bool {
        self.s.status(&json!({
            "state": state,
            "phase": phase,
            "error": error,
            "commit": self.commit,
            "operation": self.operation,
        }))
    }
    fn running(&mut self, phase: &str) -> Option<()> {
        self.status("running", phase, "").then_some(())
    }
    fn fail(&mut self, phase: &str, why: impl Into<String>) -> End {
        let why = why.into();
        self.status("failed", phase, &why);
        End::Failed(phase.into(), why)
    }
    /// Put back every file this run wrote. A restore that does not answer is
    /// the verb's too: `site_restore` logs and goes on.
    fn restore_all(&mut self) {
        for f in self.written.clone() {
            let _ = self.s.step(&json!({"step": "restore", "name": f}));
        }
    }
    fn log(&mut self, line: &str) {
        let _ = self.s.step(&json!({"step": "log-line", "text": line}));
    }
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
        operation: String::new(),
        commit: String::new(),
        written: Vec::new(),
    };
    // Every Apply is an operation the controller planned (agent
    // controller/api/apply.rs): its id goes into the status and the commit's
    // `Daedalus-Operation:` trailer (host/apply-reconcile.sh finds it there).
    if !is_operation(raw_op) {
        return run.fail(
            "validating",
            "the operation id is not sixteen lowercase hex. Nothing was changed.",
        );
    }
    run.operation = raw_op.to_owned();

    if run.running("waiting").is_none() {
        return End::Lost;
    }
    match run.s.lock(&env.lockfile, REBUILD_WAIT) {
        Ok(true) => {}
        _ => {
            return run.fail("waiting", format!(
                "another rebuild held {} for 20 minutes (flake-autoupgrade, or a manual nixos-rebuild). Nothing was changed.",
                env.lockfile.display()
            ))
        }
    }
    match run.s.lock(&env.site_lock, SITE_WAIT) {
        Ok(true) => {}
        _ => {
            return run.fail(
                "waiting",
                format!(
                    "a secret write held {} for 2 minutes. Nothing was changed.",
                    env.site_lock.display()
                ),
            )
        }
    }

    // The base, under the locks, before a byte is written.
    let facts = match ask!(run, json!({"step": "facts"})) {
        Reply::Value(v) => v,
        _ => return End::Lost,
    };
    if let Some(moved) = base_moved(&payload["base"], &facts) {
        return run.fail(
            "validating",
            format!("stale: {moved}. Nothing was changed; Apply again."),
        );
    }
    if run.running("validating").is_none() {
        return End::Lost;
    }
    if apps_format_stale(payload, &facts) {
        return run.fail(
            "validating",
            "stale: apps.json format changed. Nothing was changed.",
        );
    }
    let summary = payload["summary"]
        .as_str()
        .unwrap_or("update app registry")
        .to_owned();
    let actor = payload["actor"].as_str().unwrap_or("daedalus").to_owned();

    // ── write ────────────────────────────────────────────────────────────
    if run.running("writing").is_none() {
        return End::Lost;
    }
    let Some(files) = payload["files"].as_object() else {
        return run.fail("writing", "the payload carries no map of files");
    };
    if files.get("nodes.json").is_some_and(Value::is_string) {
        run.log("apply: nodes.json in the payload is not written: the controller writes it");
    }
    let names = managed(app_secrets);
    for f in &names {
        if !files.get(f).is_some_and(Value::is_string) {
            continue;
        }
        // Recorded once this run's backup exists, and before the put, so a
        // put that fails is still restored by name.
        if ask!(run, json!({"step": "backup", "name": f})) != Reply::Ok {
            run.restore_all();
            return run.fail("writing", format!(
                "could not keep the previous bytes of {f} as {}, so it was not written (see the journal)",
                env.operator_user
            ));
        }
        run.written.push(f.clone());
        if ask!(run, json!({"step": "put", "name": f})) != Reply::Ok {
            run.restore_all();
            return run.fail(
                "writing",
                format!(
                    "could not write {f} into {} as {} (see the journal)",
                    env.site_dir, env.operator_user
                ),
            );
        }
    }
    if run.written.is_empty() {
        return run.fail(
            "writing",
            format!("the payload carries none of {}", names.join(" ")),
        );
    }

    // ── the engine override, read after the write ─────────────────────────
    let overridden = match ask!(run, json!({"step": "override"})) {
        Reply::Value(v) => v,
        _ => return End::Lost,
    };
    let engine = overridden["on"] == true;
    if engine && overridden["clone"] != true {
        run.restore_all();
        return run.fail("writing", format!(
            "the engine override is on, but {} holds no engine clone (no flake.nix). Nothing was rebuilt; the written files were put back.",
            env.engine_clone
        ));
    }
    let (activate, activate_phase, done_phase) = if engine {
        ("test", "testing", "tested")
    } else {
        ("switch", "switching", "complete")
    };

    // ── stage, and the no-change exit ─────────────────────────────────────
    if run.running("committing").is_none() {
        return End::Lost;
    }
    if ask!(run, json!({"step": "stage", "names": run.written})) != Reply::Ok {
        return run.fail("committing", "git add failed");
    }
    let changes = match ask!(run, json!({"step": "changes", "names": run.written})) {
        Reply::Value(v) => v,
        _ => return End::Lost,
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
        run.status("done", "no-change", "");
        return End::Done("no-change");
    }

    // ── build, before anything is committed ───────────────────────────────
    if run.running("building").is_none() {
        return End::Lost;
    }
    let _ = ask!(run, json!({"step": "log-reset"}));
    if let Reply::Err(tail) = ask!(
        run,
        json!({"step": "rebuild", "action": "build", "override": engine})
    ) {
        run.restore_all();
        return run.fail("building", tail);
    }

    // ── commit, if the operator's switch asks ─────────────────────────────
    let want_commit = payload["commit"] == true;
    let prefix = prefix(&run.written);
    let trailer = format!("Daedalus-Operation: {}", run.operation);
    if want_commit {
        let subject = format!("{prefix}: {summary}");
        match ask!(
            run,
            json!({"step": "commit", "subject": subject, "actor": actor,
                               "names": run.written, "trailer": trailer})
        ) {
            Reply::Value(v) => run.commit = v.as_str().unwrap_or("").to_owned(),
            _ => return run.fail("committing", "git commit failed"),
        }
    }

    // ── activate, unless the generation needs a reboot ────────────────────
    let reboot = match ask!(run, json!({"step": "reboot-check"})) {
        Reply::Value(v) => v["reasons"].as_str().map(str::to_owned),
        _ => None,
    };
    if let Some(reasons) = &reboot {
        run.log(reasons);
    } else {
        if run.running(activate_phase).is_none() {
            return End::Lost;
        }
        // Its restarts are planned: hold back the alerts they set off.
        let _ = run.s.step(&json!({"step": "quiet-begin",
            "text": format!("daedalus Apply {}: planned restarts", run.operation)}));
        let activation = json!({"step": "rebuild", "action": activate, "override": engine});
        if let Reply::Err(_) = ask!(run, activation) {
            run.log(&format!(
                "{activate} failed once — retrying in 20s before rolling back"
            ));
            run.s.sleep(RETRY_AFTER);
            if let Reply::Err(tail) = ask!(run, activation) {
                // The tail is the failed activation's, taken before the
                // rollback's own rebuild appends to the log.
                run.restore_all();
                if want_commit && !run.commit.is_empty() {
                    let subject = format!("{prefix}: revert — {summary} (the rebuild failed)");
                    let restored = run.s.step(&json!({"step": "commit", "subject": subject,
                        "actor": actor, "names": run.written, "trailer": trailer}));
                    if !matches!(restored, Some(Reply::Value(_))) {
                        run.log(
                            "the restore is in the tree but could not be committed — commit it by hand",
                        );
                    }
                }
                let _ = run.s.step(&activation);
                run.commit.clear();
                return run.fail(activate_phase, tail);
            }
            run.log(&format!(
                "{activate} succeeded on retry (first failure was transient)"
            ));
        }
    }

    // ── push, when this Apply committed ───────────────────────────────────
    if run.running("pushing").is_none() {
        return End::Lost;
    }
    if want_commit
        && !run.commit.is_empty()
        && run.s.step(&json!({"step": "push"})) != Some(Reply::Ok)
    {
        run.log("push failed (the switch succeeded; the commit is local only)");
    }
    if let Some(reasons) = reboot {
        let note = reboot_note(
            env,
            &reasons,
            "Nothing was activated; the change is committed and built.",
        );
        run.status("done", "reboot-required", &note);
        return End::Done("reboot-required");
    }
    run.status("done", done_phase, "");
    End::Done(done_phase)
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
            eprintln!("apply: a step did not answer; the reaper marks the run");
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
                "rebuild",
                "commit",
                "reboot-check",
                "quiet-begin",
                "rebuild",
                "push"
            ]
        );
        assert_eq!(f.steps("commit")[0]["subject"], "site: site edit");
        assert_eq!(
            f.steps("commit")[0]["trailer"],
            "Daedalus-Operation: 0123456789abcdef"
        );
        assert_eq!(f.steps("rebuild")[1]["action"], "switch");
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
            "stale: the checkout's HEAD moved since the Apply was planned. Nothing was changed; Apply again."
        );
        let mut f = Fake::default().on(
            "facts",
            Reply::Value(json!({"head": "h1", "digests": {"site.json": "other"}})),
        );
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(
            f.last()["error"],
            "stale: site/site.json changed since the Apply was planned. Nothing was changed; Apply again."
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
            "a secret write held /run/lock/site.lock for 2 minutes. Nothing was changed."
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
        assert_eq!(
            f.last()["error"],
            "stale: apps.json format changed. Nothing was changed."
        );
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
            ["apply: nodes.json in the payload is not written: the controller writes it"]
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
        let rebuilds = f.steps("rebuild");
        assert_eq!(rebuilds[0]["action"], "build");
        assert_eq!(rebuilds[0]["override"], true);
        assert_eq!(rebuilds[1]["action"], "test");
        assert!(f.statuses.iter().any(|s| s["phase"] == "testing"));
        let mut f = Fake::default().on(
            "override",
            Reply::Value(json!({"on": true, "clone": false})),
        );
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(f.last()["error"], "the engine override is on, but /home/op/projects/daedalus holds no engine clone (no flake.nix). Nothing was rebuilt; the written files were put back.");
        assert_eq!(f.steps("restore").len(), 3);
        assert!(f.steps("rebuild").is_empty());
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
        assert!(f.steps("rebuild").is_empty());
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
        let mut f = Fake::default().on("rebuild", Reply::Err("error: assertion".into()));
        apply(&mut f, &env(), &payload(), &[]);
        assert_eq!(f.last()["phase"], "building");
        assert_eq!(f.last()["error"], "error: assertion");
        assert_eq!(f.steps("restore").len(), 3);
        assert!(f.steps("commit").is_empty());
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
        assert_eq!(f.steps("rebuild").len(), 1);
        assert!(f.steps("quiet-begin").is_empty());
        assert_eq!(f.steps("push").len(), 1);
        assert_eq!(
            f.last()["error"],
            "kernel 6.18 → 6.19\n\nNothing was activated; the change is committed and built. Install it for the next boot and reboot:\n  sudo nixos-rebuild boot --flake /etc/nixos#box && sudo systemctl reboot"
        );
    }

    #[test]
    fn a_failed_switch_is_retried_once_after_twenty_seconds() {
        let mut f = Fake::default()
            .on("rebuild", Reply::Ok)
            .on("rebuild", Reply::Err("unit failed".into()));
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
            .on("rebuild", Reply::Ok)
            .on("rebuild", Reply::Err("first".into()))
            .on("rebuild", Reply::Err("second".into()));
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
        assert_eq!(f.steps("rebuild").len(), 4, "the rollback activates again");
        assert!(f.steps("push").is_empty());
        // Without the commit switch: no restore commit, nothing pushed.
        let mut p = payload();
        p["commit"] = json!(false);
        let mut f = Fake::default()
            .on("rebuild", Reply::Ok)
            .on("rebuild", Reply::Err("first".into()))
            .on("rebuild", Reply::Err("second".into()));
        apply(&mut f, &env(), &p, &[]);
        assert!(f.steps("commit").is_empty());
        let mut f = Fake::default()
            .on("rebuild", Reply::Ok)
            .on("rebuild", Reply::Err("first".into()))
            .on("rebuild", Reply::Err("second".into()))
            .on("commit", Reply::Value(json!("abc")))
            .on("commit", Reply::Err("index.lock".into()));
        apply(&mut f, &env(), &payload(), &[]);
        assert!(f.logged().contains(
            &"the restore is in the tree but could not be committed — commit it by hand".to_owned()
        ));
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
        assert_eq!(f.steps("reboot-check").len(), 0);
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
}
