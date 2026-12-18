use super::*;
use serde_json::Value;
use std::path::Path;

fn digest(c: char) -> String {
    format!("sha256:{}", c.to_string().repeat(64))
}

const LOCK: &str = r#"{"managedBy":"daedalus","version":1,
  "images": {
    "web": {
      "digest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "repository": "docker.io/library/web",
      "tag": "1"
    }
  }
}"#;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "image-update-{name}-{}-{}",
        std::process::id(),
        now()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn header(lockfile: &Path) -> Header {
    serde_json::from_value(json!({
        "kind": "image",
        "id": "run-1",
        "request": {"targets": [{"container": "web", "toTag": ""}], "actor": "admin"},
        "pins": {"web": {
            "repo": "docker.io/library/web", "tag": "1", "digest": digest('a'),
            "updatable": true,
            "pinnedIn": {"repo": "config", "path": "site/images.lock.json"}
        }},
        "site": {"engineOverride": false, "flake": "/srv/config", "hostname": "box",
                 "lockfile": lockfile.to_str().unwrap(), "workspaces": "/srv/projects"}
    }))
    .unwrap()
}

/// The host's half as a table: each effect kind's reply, and what was asked.
#[derive(Default)]
struct Fake {
    replies: Vec<(&'static str, Value)>,
    asked: Vec<(String, Option<u64>)>,
    statuses: Vec<Value>,
    mute: Option<&'static str>,
}

impl Fake {
    fn happy() -> Self {
        Fake {
            replies: vec![
                (
                    "resolve-digest",
                    json!({"reply": "text", "value": digest('b')}),
                ),
                ("pull", json!({"reply": "ok"})),
                (
                    "read-image-lock",
                    json!({"reply": "lock", "value": {"text": LOCK, "clean": true}}),
                ),
                ("publish-image-lock", json!({"reply": "ok"})),
                ("commit", json!({"reply": "sha", "value": "abc1234"})),
                ("build", json!({"reply": "ok"})),
                ("reboot-check", json!({"reply": "reboot", "value": null})),
                (
                    "health-baseline",
                    json!({"reply": "baseline", "value": null}),
                ),
                ("switch", json!({"reply": "ok"})),
                ("verify-images", json!({"reply": "list", "value": []})),
                ("revert", json!({"reply": "ok"})),
                ("switch-back", json!({"reply": "ok"})),
                ("push", json!({"reply": "ok"})),
            ],
            ..Fake::default()
        }
    }
    fn set(&mut self, kind: &'static str, reply: Value) {
        for r in &mut self.replies {
            if r.0 == kind {
                r.1 = reply.clone();
            }
        }
    }
    fn kinds(&self) -> Vec<&str> {
        self.asked.iter().map(|a| a.0.as_str()).collect()
    }
    fn phases(&self) -> Vec<String> {
        self.statuses
            .iter()
            .map(|s| {
                format!(
                    "{}/{}",
                    s["state"].as_str().unwrap(),
                    s["phase"].as_str().unwrap()
                )
            })
            .collect()
    }
}

impl Steps for Fake {
    fn step(&mut self, effect: &str, switched_at: Option<u64>) -> Option<String> {
        let e: Value = serde_json::from_str(effect).unwrap();
        let kind = e["effect"].as_str().unwrap().to_string();
        self.asked.push((kind.clone(), switched_at));
        if self.mute == Some(kind.as_str()) {
            return None;
        }
        let reply = self.replies.iter().find(|r| r.0 == kind)?;
        Some(format!("noise on stdout\n{}\n", reply.1))
    }
    fn status(&mut self, status: &str) -> bool {
        self.statuses.push(serde_json::from_str(status).unwrap());
        true
    }
}

#[test]
fn a_run_goes_end_to_end_and_reports_each_phase_as_the_verb_does() {
    let dir = scratch("happy");
    let lockfile = dir.join("rebuild.lock");
    let mut host = StepHost::new(Fake::happy(), lockfile.clone(), None);
    assert_eq!(drive(header(&lockfile), &mut host).unwrap(), 0);
    assert_eq!(
        host.steps.kinds(),
        [
            "resolve-digest",
            "pull",
            "read-image-lock",
            "publish-image-lock",
            "commit",
            "build",
            "reboot-check",
            "health-baseline",
            "switch",
            "verify-images",
            "push"
        ]
    );
    assert_eq!(
        host.steps.phases(),
        [
            "running/validating",
            "running/resolving",
            "running/pulling",
            "running/waiting",
            "running/writing",
            "running/committing",
            "running/building",
            "running/switching",
            "running/verifying",
            "running/pushing",
            "done/complete"
        ]
    );
    let last = host.steps.statuses.last().unwrap();
    assert_eq!(last["id"], "run-1");
    assert_eq!(last["targets"], json!(["web"]));
    assert_eq!(last["commit"], "abc1234");
    assert_eq!(last["moves"][0]["toDigest"], digest('b'));
    assert_eq!(last["moves"][0]["changed"], true);
    // Only what follows the switch knows when it returned.
    let at = |k: &str| host.steps.asked.iter().find(|a| a.0 == k).unwrap().1;
    assert_eq!(at("switch"), None);
    assert!(at("verify-images").is_some());
    // The lock is this process's until it ends.
    assert!(host.lock.is_some());
    let other = File::options().write(true).open(&lockfile).unwrap();
    assert!(other.try_lock().is_err());
    // The machine's own decisions reach the step: the bytes to publish.
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_bad_image_after_the_switch_is_reverted_and_switched_back() {
    let dir = scratch("verify");
    let lockfile = dir.join("rebuild.lock");
    let mut fake = Fake::happy();
    fake.set(
        "verify-images",
        json!({"reply": "list", "value": ["web(running sha256:old)"]}),
    );
    let mut host = StepHost::new(fake, lockfile.clone(), None);
    assert_eq!(drive(header(&lockfile), &mut host).unwrap(), 1);
    let kinds = host.steps.kinds();
    assert_eq!(
        kinds[kinds.len() - 3..],
        ["verify-images", "revert", "switch-back"]
    );
    let last = host.steps.statuses.last().unwrap();
    assert_eq!(last["state"], "failed");
    assert_eq!(last["phase"], "verifying");
    assert_eq!(
        last["error"],
        "the switch succeeded but these are not running the new image: web(running sha256:old) — rolled back"
    );
    // Reverted: the status names no commit any more.
    assert_eq!(last["commit"], "");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_rebuild_lock_held_elsewhere_fails_the_run_at_waiting_with_nothing_changed() {
    let dir = scratch("lock");
    let lockfile = dir.join("rebuild.lock");
    let holder = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lockfile)
        .unwrap();
    holder.lock().unwrap();
    let mut host = StepHost::new(Fake::happy(), lockfile.clone(), None);
    host.lock_wait = Duration::from_millis(200);
    assert_eq!(drive(header(&lockfile), &mut host).unwrap(), 1);
    assert_eq!(host.steps.kinds(), ["resolve-digest", "pull"]);
    let last = host.steps.statuses.last().unwrap();
    assert_eq!(last["phase"], "waiting");
    assert!(last["error"]
        .as_str()
        .unwrap()
        .starts_with("another rebuild held"));
    drop(holder);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_step_that_gives_no_answer_leaves_the_status_running_for_the_reaper() {
    let dir = scratch("lost");
    let lockfile = dir.join("rebuild.lock");
    let mut fake = Fake::happy();
    fake.mute = Some("build");
    let mut host = StepHost::new(fake, lockfile.clone(), None);
    assert_eq!(drive(header(&lockfile), &mut host).unwrap(), 1);
    assert_eq!(host.steps.kinds().last(), Some(&"build"));
    assert_eq!(
        host.steps.phases().last().map(String::as_str),
        Some("running/building")
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_refused_request_is_failed_at_validating_without_a_step() {
    let dir = scratch("validate");
    let lockfile = dir.join("rebuild.lock");
    let mut h = header(&lockfile);
    if let Header::Image { request, .. } = &mut h {
        request.targets.clear();
    }
    let mut host = StepHost::new(Fake::happy(), lockfile, None);
    assert_eq!(drive(h, &mut host).unwrap(), 1);
    assert!(host.steps.asked.is_empty());
    assert_eq!(
        host.steps.phases(),
        ["running/validating", "failed/validating"]
    );
    assert_eq!(
        host.steps.statuses[1]["error"],
        "no container named in the request"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn with_a_trace_every_step_is_written_as_the_bash_verb_writes_it() {
    let dir = scratch("trace");
    let lockfile = dir.join("rebuild.lock");
    let trace = dir.join("run.jsonl");
    let mut host = StepHost::new(Fake::happy(), lockfile.clone(), Some(trace.clone()));
    assert_eq!(drive(header(&lockfile), &mut host).unwrap(), 0);
    let text = std::fs::read_to_string(&trace).unwrap();
    let lines: Vec<Line> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    // The eleven steps and the lock, in the order they ran.
    assert_eq!(lines.len(), 12);
    assert!(matches!(
        &lines[2],
        Line::Step {
            effect: Effect::AcquireRebuildLock,
            reply: Reply::Ok
        }
    ));
    std::fs::remove_dir_all(dir).ok();
}

#[cfg(unix)]
#[test]
fn the_script_is_called_with_the_effect_on_stdin_and_answers_on_stdout() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("script");
    let script = dir.join("image-run.sh");
    let seen = dir.join("seen");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ncat > {seen}.$1\nprintf '%s' \"${{SWITCHED_AT-}}\" > {seen}.env\n\
             [ \"$1\" = --step ] && echo '{{\"reply\":\"text\",\"value\":\"x\"}}'\nexit 0\n",
            seen = seen.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut s = Script(script);
    assert_eq!(
        s.step(r#"{"effect":"build"}"#, Some(42)).as_deref(),
        Some("{\"reply\":\"text\",\"value\":\"x\"}\n")
    );
    let read =
        |suffix: &str| std::fs::read_to_string(format!("{}.{suffix}", seen.display())).unwrap();
    assert_eq!(read("--step"), "{\"effect\":\"build\"}\n");
    assert_eq!(read("env"), "42");
    assert!(s.status(r#"{"state":"running"}"#));
    assert_eq!(read("--status"), "{\"state\":\"running\"}\n");
    std::fs::remove_dir_all(dir).ok();
}
