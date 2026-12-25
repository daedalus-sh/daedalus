//! The pass against a world held in memory: what Node's dispatch.ts does
//! for the same rows and the same machine reports.
use super::*;
use std::collections::BTreeMap;

const NOW: f64 = 1_800_000_000_000.0;
const OWNER: i64 = 5;

#[derive(Default)]
struct Fake {
    now: f64,
    jobs: BTreeMap<i64, Map<String, Value>>,
    runners: BTreeMap<String, Map<String, Value>>,
    machines: Vec<Machine>,
    reports: HashMap<String, Value>,
    judged: HashMap<i64, RunFacts>,
    refuse_register: Option<String>,
    refuse_remove: bool,
    pins: Vec<(String, String)>,
    calls: Vec<String>,
    serial: u32,
}

impl World for Fake {
    fn now_ms(&self) -> f64 {
        self.now
    }
    fn jobs(&mut self) -> Result<Vec<Job>> {
        Ok(self.jobs.values().cloned().filter_map(Job::of).collect())
    }
    fn runners(&mut self) -> Result<Vec<Runner>> {
        Ok(self
            .runners
            .values()
            .cloned()
            .filter_map(Runner::of)
            .collect())
    }
    fn write(&mut self, puts: &[Put]) -> Result<()> {
        for p in puts {
            match p {
                Put::Row(Table::RunnerJobs, r) => {
                    self.jobs.insert(r["id"].as_i64().unwrap(), r.clone());
                }
                Put::Row(_, r) => {
                    self.runners.insert(s(r, "name").unwrap(), r.clone());
                }
                Put::Delete(Table::RunnerJobs, k) => {
                    self.jobs.remove(&k["id"].as_i64().unwrap());
                }
                Put::Delete(_, k) => {
                    self.runners.remove(&s(k, "name").unwrap());
                }
            }
        }
        Ok(())
    }
    fn machines(&mut self) -> Result<Vec<Machine>> {
        Ok(self.machines.clone())
    }
    fn report(&mut self, node: &str) -> Option<Value> {
        self.reports.get(node).cloned()
    }
    fn judge(&mut self, _owner: i64, repo: &str, run: i64) -> Judged {
        self.calls.push(format!("judge {repo} {run}"));
        match self.judged.get(&run) {
            Some(f) => Judged::Facts(f.clone()),
            None => Judged::NoAnswer,
        }
    }
    fn register(
        &mut self,
        _owner: i64,
        repo: &str,
        run: i64,
        name: &str,
        labels: &[String],
    ) -> Result<(i64, String), String> {
        self.calls
            .push(format!("register {repo} {run} {name} {}", labels.join(",")));
        match &self.refuse_register {
            Some(r) => Err(r.clone()),
            None => Ok((900 + i64::from(self.serial), "jit".into())),
        }
    }
    fn remove(&mut self, _owner: i64, repo: &str, github_id: i64) -> Result<(), String> {
        self.calls.push(format!("remove {repo} {github_id}"));
        if self.refuse_remove {
            Err("GitHub refused".into())
        } else {
            Ok(())
        }
    }
    fn start(&mut self, node: &str, name: &str, repo: &str, jitconfig: &str) -> Result<(), String> {
        self.calls
            .push(format!("start {node} {name} {repo} {jitconfig}"));
        Ok(())
    }
    fn stop(&mut self, node: &str, name: &str) -> Result<(), String> {
        self.calls.push(format!("stop {node} {name}"));
        Ok(())
    }
    fn refresh_pins(&mut self) -> Vec<(String, String)> {
        self.calls.push("pins".into());
        self.pins.clone()
    }
    fn suffix(&mut self) -> String {
        self.serial += 1;
        format!("{:08x}", self.serial)
    }
}

fn job(
    id: i64,
    repo: &str,
    run: i64,
    status: &str,
    queued: f64,
    trusted: Option<bool>,
) -> Map<String, Value> {
    let Value::Object(o) = json!({
        "id": id, "owner_id": OWNER, "repo": repo, "run_id": run, "name": format!("job {id}"), "workflow": "ci",
        "labels": ["self-hosted", "macOS", "ARM64"], "status": status, "conclusion": null,
        "runner_name": null, "trusted": trusted, "trust_note": null, "html_url": null,
        "queued_at": stamp(queued), "started_at": null, "completed_at": null,
        "updated_at": stamp(queued),
    }) else {
        unreachable!()
    };
    o
}

fn runner(
    name: &str,
    node: &str,
    repo: &str,
    state: &str,
    created: f64,
    job: Option<i64>,
) -> Map<String, Value> {
    let Value::Object(o) = json!({
        "name": name, "node_id": node, "owner_id": OWNER, "repo": repo, "labels": ["self-hosted", "macOS", "ARM64", "mac"],
        "github_id": 77, "state": state, "job_id": job, "outcome": null, "version": "2.330.0",
        "created_at": stamp(created), "ended_at": null,
    }) else {
        unreachable!()
    };
    o
}

fn mac() -> Machine {
    Machine {
        id: "m1".into(),
        name: "mac".into(),
        os: "macos".into(),
        arch: "aarch64".into(),
        approved: true,
        runners: true,
    }
}

fn report(slots: i64, runs: Value) -> Value {
    json!({
        "id": "m1", "connected": true, "received_at": iso(NOW),
        "runners": {"enabled": true, "slots": slots, "blocked": null, "version": "2.330.0", "runs": runs},
    })
}

fn world() -> Fake {
    let mut w = Fake {
        now: NOW,
        machines: vec![mac()],
        ..Fake::default()
    };
    w.reports.insert("m1".into(), report(2, json!([])));
    w
}

fn push() -> RunFacts {
    RunFacts {
        event: "push".into(),
        repository_id: 5,
        head_repository_id: Some(5),
    }
}

#[test]
fn labels_names_and_trust_follow_lib_runners() {
    assert_eq!(
        machine_labels("macos", "aarch64", "mac"),
        ["self-hosted", "macOS", "ARM64", "mac"]
    );
    assert!(machine_labels("freebsd", "x86_64", "x").is_empty());
    assert!(machine_labels("linux", "riscv64", "x").is_empty());
    let have = machine_labels("linux", "x86_64", "");
    assert!(labels_cover(&have, &["SELF-HOSTED".into(), "linux".into()]));
    assert!(!labels_cover(&have, &[]));
    assert!(!labels_cover(&have, &["gpu".into()]));
    assert_eq!(
        runner_name("Santiago's MacBook  Pro", "0a1b2c3d"),
        "dae-santiago-s-macbook-pro-0a1b2c3d"
    );
    assert_eq!(runner_name("··", "00000001"), "dae-machine-00000001");
    assert_eq!(judge_run(&push()), (true, None));
    let fork = RunFacts {
        head_repository_id: Some(6),
        ..push()
    };
    assert_eq!(
        judge_run(&fork).1.as_deref(),
        Some("its code comes from a fork")
    );
    let pr = RunFacts {
        event: "pull_request_target".into(),
        ..push()
    };
    assert_eq!(
        judge_run(&pr).1.as_deref(),
        Some("started by pull_request_target, not by a push")
    );
}

#[test]
fn plan_uses_an_idle_runner_first_then_machines_in_order() {
    let a = Job::of(job(1, "o/a", 10, "queued", NOW, Some(true))).unwrap();
    let b = Job::of(job(2, "o/a", 10, "queued", NOW, Some(true))).unwrap();
    let c = Job::of(job(3, "o/b", 11, "queued", NOW, Some(true))).unwrap();
    let labels = machine_labels("macos", "arm64", "mac");
    let idle = vec![(place(OWNER, "O/A"), labels.clone())];
    let machines = [
        Candidate {
            node: "full".into(),
            labels: labels.clone(),
            free: 0,
        },
        Candidate {
            node: "m1".into(),
            labels,
            free: 1,
        },
    ];
    let out = plan(&[&a, &b, &c], &idle, &machines);
    assert_eq!(
        out.len(),
        1,
        "one job taken by the idle runner, one start, one without a slot"
    );
    assert_eq!((out[0].job, out[0].node.as_str()), (2, "m1"));
}

#[test]
fn a_trusted_job_gets_a_runner() {
    let mut w = world();
    w.jobs
        .insert(1, job(1, "o/a", 10, "queued", NOW - 1000.0, None));
    w.judged.insert(10, push());
    let mut slot = Slot::default();
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(w.jobs[&1]["trusted"], json!(true));
    assert_eq!(
        w.calls,
        [
            "pins",
            "judge o/a 10",
            "register o/a 10 dae-mac-00000001 self-hosted,macOS,ARM64,mac",
            "start m1 dae-mac-00000001 o/a jit",
        ]
    );
    let row = &w.runners["dae-mac-00000001"];
    assert_eq!(row["state"], json!("starting"));
    assert_eq!(row["github_id"], json!(901));
    assert_eq!(row["version"], json!("2.330.0"));
    assert!(slot.notes.is_empty(), "{:?}", slot.notes);
    assert_eq!(slot.at, iso(NOW));

    // The next pass: judged already, the starting runner covers the job.
    w.calls.clear();
    pass(&mut w, &mut slot).unwrap();
    assert!(w.calls.is_empty(), "{:?}", w.calls);
}

#[test]
fn a_fork_holds_its_repository() {
    let mut w = world();
    w.jobs
        .insert(1, job(1, "o/a", 10, "queued", NOW - 1000.0, None));
    w.judged.insert(
        10,
        RunFacts {
            head_repository_id: None,
            ..push()
        },
    );
    w.runners.insert(
        "idle".into(),
        runner("idle", "m1", "o/a", "up", NOW - 1000.0, None),
    );
    let mut slot = Slot::default();
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(w.jobs[&1]["trusted"], json!(false));
    assert_eq!(
        slot.notes,
        [
            "o/a · job 1: no runner, its code comes from a fork",
            "o/a: no runner starts while that job waits",
        ]
    );
    // Nothing registers, and the repository's idle runner is stopped.
    assert_eq!(w.calls, ["pins", "judge o/a 10", "stop m1 idle"]);
}

#[test]
fn an_unanswered_run_waits_and_is_asked_again() {
    let mut w = world();
    w.jobs
        .insert(1, job(1, "o/a", 10, "queued", NOW - 1000.0, None));
    w.jobs
        .insert(2, job(2, "o/a", 10, "queued", NOW - 900.0, None));
    let mut slot = Slot::default();
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(w.calls, ["pins", "judge o/a 10"], "one question per run");
    assert!(w.jobs[&1]["trusted"].is_null());
    assert!(slot.notes[0].ends_with("GitHub did not say what started its run, so it waits"));
    w.calls.clear();
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(w.calls, ["judge o/a 10"], "the release runs hourly");
}

#[test]
fn a_refused_registration_holds_the_repository_a_minute() {
    let mut w = world();
    w.jobs
        .insert(1, job(1, "o/a", 10, "queued", NOW - 1000.0, Some(true)));
    w.refuse_register = Some("the run is not trusted".into());
    let mut slot = Slot::default();
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(slot.notes, ["o/a: the run is not trusted"]);
    assert!(w.runners.is_empty());
    w.calls.clear();
    w.now += 30_000.0;
    pass(&mut w, &mut slot).unwrap();
    assert!(w.calls.is_empty(), "{:?}", w.calls);
    w.now += 31_000.0;
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(w.calls.len(), 1);
    assert!(w.calls[0].starts_with("register o/a 10"));
}

#[test]
fn a_finished_runner_ends_and_an_unused_one_is_removed_first() {
    let mut w = world();
    w.runners.insert(
        "took".into(),
        runner("took", "m1", "o/a", "up", NOW - 5000.0, Some(1)),
    );
    w.runners.insert(
        "never".into(),
        runner("never", "m1", "o/a", "up", NOW - 4000.0, None),
    );
    w.runners.insert(
        "going".into(),
        runner("going", "m1", "o/a", "starting", NOW - 3000.0, None),
    );
    w.reports.insert(
        "m1".into(),
        report(
            2,
            json!([
                {"name": "took", "phase": "finished", "message": ""},
                {"name": "never", "phase": "stopped", "message": "stopped: idle"},
                {"name": "going", "phase": "running", "message": ""},
            ]),
        ),
    );
    w.refuse_remove = true;
    let mut slot = Slot::default();
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(w.runners["took"]["state"], json!("ended"));
    assert_eq!(w.runners["took"]["outcome"], json!("finished"));
    assert_eq!(
        w.runners["never"]["state"],
        json!("up"),
        "still registered: the row stays"
    );
    assert_eq!(w.runners["going"]["state"], json!("up"));
    assert_eq!(
        slot.notes,
        ["never is still registered on o/a: GitHub refused"]
    );

    w.refuse_remove = false;
    w.calls.clear();
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(w.calls, ["remove o/a 77"]);
    assert_eq!(w.runners["never"]["outcome"], json!("stopped: idle"));
}

#[test]
fn a_runner_the_machine_forgot_ends_after_the_grace() {
    let mut w = world();
    w.runners.insert(
        "lost".into(),
        runner("lost", "m1", "o/a", "starting", NOW - 4.0 * 60_000.0, None),
    );
    let mut slot = Slot::default();
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(
        w.runners["lost"]["outcome"],
        json!("the computer has no record of it")
    );
    assert_eq!(w.calls, ["pins", "remove o/a 77"]);

    let mut w = world();
    w.runners.insert(
        "new".into(),
        runner("new", "m1", "o/a", "starting", NOW - 60_000.0, None),
    );
    pass(&mut w, &mut Slot::default()).unwrap();
    assert_eq!(w.runners["new"]["state"], json!("starting"));
}

#[test]
fn an_idle_runner_is_stopped_after_ten_minutes() {
    let mut w = world();
    w.runners.insert(
        "idle".into(),
        runner("idle", "m1", "o/a", "up", NOW - 11.0 * 60_000.0, None),
    );
    w.reports.insert(
        "m1".into(),
        report(2, json!([{"name": "idle", "phase": "running"}])),
    );
    let mut slot = Slot::default();
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(w.calls, ["pins", "stop m1 idle"]);
    assert_eq!(
        w.runners["idle"]["state"],
        json!("up"),
        "the next report ends it"
    );
}

#[test]
fn the_release_drops_old_rows_and_reports_pins() {
    let mut w = world();
    w.pins = vec![("m1".into(), "the machine is away".into())];
    w.jobs.insert(
        1,
        job(
            1,
            "o/a",
            10,
            "queued",
            NOW - 25.0 * 3_600_000.0,
            Some(false),
        ),
    );
    w.jobs.insert(
        2,
        job(
            2,
            "o/a",
            11,
            "completed",
            NOW - 31.0 * 86_400_000.0,
            Some(true),
        ),
    );
    w.jobs.insert(
        3,
        job(3, "o/a", 12, "completed", NOW - 86_400_000.0, Some(true)),
    );
    w.runners.insert(
        "old".into(),
        runner(
            "old",
            "m1",
            "o/a",
            "ended",
            NOW - 31.0 * 86_400_000.0,
            Some(2),
        ),
    );
    let mut slot = Slot::default();
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(w.jobs.keys().copied().collect::<Vec<_>>(), [3]);
    assert!(w.runners.is_empty());
    assert_eq!(slot.notes, ["runner release for m1: the machine is away"]);
}

#[test]
fn a_blocked_or_missing_machine_is_a_note() {
    let mut w = world();
    w.jobs
        .insert(1, job(1, "o/a", 10, "queued", NOW, Some(true)));
    w.reports.get_mut("m1").unwrap()["runners"]["blocked"] = json!("the runner needs macOS 14");
    let mut slot = Slot::default();
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(slot.notes, ["mac: the runner needs macOS 14"]);

    let mut w = world();
    w.machines[0].runners = false;
    w.jobs
        .insert(1, job(1, "o/a", 10, "queued", NOW, Some(true)));
    let mut slot = Slot::default();
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(
        slot.notes,
        ["o/a job 1: no machine carries self-hosted, macOS, ARM64"]
    );
}

#[test]
fn a_delivery_is_read_as_node_reads_it() {
    let good = json!({
        "id": 1, "owner_id": 5, "repo": "o/a", "run_id": 2, "name": "build", "workflow": null,
        "labels": ["self-hosted"], "status": "in_progress", "conclusion": null,
        "runner_name": "dae-mac-1", "html_url": "https://evil.example/x",
        "queued_at": "2026-12-17T10:00:00Z", "started_at": "2026-12-17T10:01:00Z",
        "completed_at": null,
    });
    let d = delivery(good.as_object().unwrap()).unwrap();
    assert_eq!(d.html_url, None, "only GitHub's own links are kept");
    assert_eq!(d.started_ms, date_parse("2026-12-17T10:01:00Z"));
    for (k, v) in [
        ("status", json!("waiting")),
        ("repo", json!("o")),
        ("id", json!(0)),
        ("owner_id", json!(null)),
        ("labels", json!(vec!["x"; 17])),
        ("queued_at", json!("yesterday")),
        ("name", json!(null)),
    ] {
        let mut bad = good.clone();
        bad[k] = v;
        assert!(delivery(bad.as_object().unwrap()).is_err(), "{k}");
    }
    assert_eq!(
        rank("queued") < rank("in_progress"),
        rank("in_progress") < rank("completed")
    );
}

/// A Mac slept past its runner's row: the runner it kept held its one slot,
/// and every runner handed to it after that was refused.
#[test]
fn a_runner_no_row_tracks_is_stopped_and_fills_its_slot() {
    let queued = || {
        let mut w = world();
        w.jobs
            .insert(1, job(1, "o/a", 10, "queued", NOW - 5000.0, Some(true)));
        w
    };
    let mut w = queued();
    w.reports.insert(
        "m1".into(),
        report(
            1,
            json!([
                {"name": "old", "phase": "finished", "job": null},
                {"name": "left", "phase": "running", "job": null},
            ]),
        ),
    );
    pass(&mut w, &mut Slot::default()).unwrap();
    assert_eq!(w.calls, ["pins", "stop m1 left"]);

    let mut w = queued();
    w.reports.insert(
        "m1".into(),
        report(
            1,
            json!([{"name": "busy", "phase": "running", "job": "Check"}]),
        ),
    );
    pass(&mut w, &mut Slot::default()).unwrap();
    assert_eq!(w.calls, ["pins"], "it finishes the job it has");
}

/// 2026-12-24: the account was renamed while the Mac waited for its jobs.
#[test]
fn a_renamed_account_keeps_its_runners_and_a_stranger_gets_none() {
    let mut w = world();
    w.jobs
        .insert(1, job(1, "new/a", 10, "queued", NOW, Some(true)));
    w.runners.insert(
        "idle".into(),
        runner("idle", "m1", "old/a", "up", NOW - 1000.0, None),
    );
    pass(&mut w, &mut Slot::default()).unwrap();
    assert_eq!(w.calls, ["pins"], "the runner under the old name takes it");

    // The old name, held by another account: not its repository.
    let stranger = place(OWNER + 1, "old/a");
    assert_ne!(stranger, place(OWNER, "old/a"));
    assert_eq!(place(OWNER, "new/A"), place(OWNER, "old/a"));

    // The next delivery of the job brings the current name.
    let held = job(1, "old/a", 10, "queued", NOW, Some(true));
    let sent = json!({
        "id": 1, "owner_id": OWNER, "repo": "new/a", "run_id": 10, "name": "job 1",
        "labels": ["self-hosted"], "status": "in_progress", "queued_at": "2026-12-17T10:00:00Z",
    });
    let puts = job_update(&sent, |t| {
        Ok(match t {
            Table::RunnerJobs => vec![held.clone()],
            _ => vec![],
        })
    })
    .unwrap();
    assert!(matches!(&puts[..], [Put::Row(_, r)] if r["repo"] == "new/a"));
}

/// Rows from before the number was kept: history, and never a call to GitHub.
#[test]
fn a_row_without_a_number_is_only_history() {
    let mut w = world();
    let mut old = job(1, "o/a", 10, "queued", NOW, None);
    old.remove("owner_id");
    w.jobs.insert(1, old);
    let mut left = runner("left", "gone", "o/a", "up", NOW, None);
    left.remove("owner_id");
    w.runners.insert("left".into(), left);
    let mut slot = Slot::default();
    pass(&mut w, &mut slot).unwrap();
    assert_eq!(w.calls, ["pins"]);
    assert!(slot.notes.is_empty(), "{:?}", slot.notes);
    assert_eq!(w.runners["left"]["state"], json!("ended"));
}
