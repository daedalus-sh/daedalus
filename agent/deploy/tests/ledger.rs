//! The queue's durability: what the card asks of the ledger and the
//! scheduler that a replayed exchange cannot show — a repeated delivery, a
//! failure between the record and the enqueue, two writers at once, a claim
//! made twice, a force-push and a delayed older event, a restart mid-build,
//! and the durable request keys behind Build now.
use daedalus_deploy::actions::{
    build_now, cancel_build, deploy_request, ActionApp, CancelAnswer, Github,
};
use daedalus_deploy::builds::{
    BuildRequest, BuildState, BuildStatus, Lane, Publish, Requester, Strategy,
};
use daedalus_deploy::dispatch::AppBuildFacts;
use daedalus_deploy::ledger::{DeliveryRecord, Ledger, NewBuild, Recorded, RequestKey};
use daedalus_deploy::queue::{BuildRow, EnqueueIntent};
use daedalus_deploy::scheduler::{run_tick, BuildHost, Follow, HostStatus, SchedulerState, Start};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

const T0: i64 = 1_780_000_000_000;

fn sha(c: char) -> String {
    c.to_string().repeat(40)
}
fn id(n: u32) -> String {
    format!("b0000000-0000-4000-8000-{n:012}")
}
fn intent(s: &str) -> EnqueueIntent {
    EnqueueIntent {
        app_id: "a1".into(),
        app: "widget".into(),
        lane: Lane::Main,
        pr_number: None,
        sha: s.into(),
        strategy: Strategy::Auto,
        publish: Publish::Live,
        requested_by: Requester::Webhook,
        actor: None,
        delivery_id: None,
    }
}
fn new(n: u32, s: &str) -> NewBuild {
    NewBuild {
        id: id(n),
        intent: intent(s),
    }
}
fn delivery(n: u32) -> DeliveryRecord {
    DeliveryRecord {
        id: format!("0b7e5c3a-1d2f-4e6a-9b8c-{n:012}"),
        event: "push".into(),
        action: None,
        outcome: "queueing".into(),
    }
}
fn queued(l: &Ledger) -> Vec<BuildRow> {
    l.queued_builds().unwrap()
}

#[test]
fn a_repeated_delivery_returns_the_first_decision_and_does_nothing() {
    let mut l = Ledger::in_memory().unwrap();
    let first = l
        .record_delivery(&delivery(1), Some(&new(1, &sha('a'))), T0)
        .unwrap();
    let Recorded::Fresh { outcome, .. } = first else {
        panic!()
    };
    assert_eq!(outcome, format!("queued:{}", id(1)));
    // The same id again, even asking for another sha: nothing moves.
    let again = l
        .record_delivery(&delivery(1), Some(&new(2, &sha('b'))), T0 + 1)
        .unwrap();
    assert_eq!(again, Recorded::Duplicate { outcome });
    assert_eq!(queued(&l).len(), 1);
    assert_eq!(queued(&l)[0].sha, sha('a'));
}

#[test]
fn a_failure_after_the_record_rolls_the_record_back() {
    let mut l = Ledger::in_memory().unwrap();
    l.insert_or_supersede_queued(&new(1, &sha('a')), T0)
        .unwrap();
    // A build id that collides fails the insert inside the transaction.
    let crash = l.record_delivery(&delivery(7), Some(&new(1, &sha('b'))), T0 + 1);
    assert!(crash.is_err());
    assert_eq!(
        l.delivery_outcome(&delivery(7).id).unwrap(),
        None,
        "the record went with it"
    );
    assert_eq!(queued(&l)[0].sha, sha('a'), "nothing superseded");
    // The redelivery that recovers it is fresh, not a duplicate.
    let retry = l
        .record_delivery(&delivery(7), Some(&new(2, &sha('b'))), T0 + 2)
        .unwrap();
    assert!(matches!(retry, Recorded::Fresh { .. }));
}

#[test]
fn a_newer_push_supersedes_and_a_delayed_older_one_does_too() {
    let mut l = Ledger::in_memory().unwrap();
    l.insert_or_supersede_queued(&new(1, &sha('a')), T0)
        .unwrap();
    let q = l
        .insert_or_supersede_queued(&new(2, &sha('b')), T0 + 1)
        .unwrap();
    assert_eq!(q.superseded.len(), 1);
    assert_eq!(
        l.get_build(&id(1)).unwrap().unwrap().phase,
        "superseded by aaaaaaa".replace('a', "b")
    );
    // Node's rule, kept: the queue does not know commit order, so a late
    // delivery of an older sha replaces the newer one (the host refuses a
    // sha that is not the tip). Pinned here so a change is deliberate.
    let late = l
        .insert_or_supersede_queued(&new(3, &sha('a')), T0 + 2)
        .unwrap();
    assert_eq!(late.superseded[0].id, id(2));
    assert_eq!(queued(&l)[0].id, id(3));
    // The same sha again is the waiting row, untouched.
    let same = l
        .insert_or_supersede_queued(&new(4, &sha('a')), T0 + 3)
        .unwrap();
    assert!(same.already_queued);
    assert_eq!(same.row.id, id(3));
}

#[test]
fn two_writers_leave_one_queued_row_per_lane() {
    let path = std::env::temp_dir().join(format!("deploy-ledger-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let open = || {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
        Ledger::open(c).unwrap()
    };
    drop(open());
    let workers: Vec<_> = (0..8u32)
        .map(|n| {
            let mut l = open();
            std::thread::spawn(move || {
                for k in 0..20u32 {
                    let s = format!("{:040x}", n * 100 + k);
                    l.insert_or_supersede_queued(&new(n * 100 + k + 1, &s), T0 + k as i64)
                        .unwrap();
                }
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
    let l = open();
    assert_eq!(queued(&l).len(), 1);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_claim_is_made_once() {
    let mut l = Ledger::in_memory().unwrap();
    l.insert_or_supersede_queued(&new(1, &sha('a')), T0)
        .unwrap();
    assert!(l.claim_queued(&id(1), T0 + 1).unwrap().is_some());
    assert!(l.claim_queued(&id(1), T0 + 2).unwrap().is_none());
    // A row superseded between read and claim is not started either.
    l.insert_or_supersede_queued(&new(2, &sha('b')), T0 + 3)
        .unwrap();
    l.insert_or_supersede_queued(&new(3, &sha('c')), T0 + 4)
        .unwrap();
    assert!(l.claim_queued(&id(2), T0 + 5).unwrap().is_none());
}

// ── the scheduler across a restart ──────────────────────────────────────────

#[derive(Default)]
struct Host {
    status: Option<BuildStatus>,
    follow: Option<Follow>,
    started: Vec<BuildRequest>,
    reported: Vec<(String, BuildState)>,
}

impl BuildHost for Host {
    fn read_status(&mut self) -> HostStatus {
        HostStatus {
            status: self.status.clone(),
            stale: false,
            error: None,
        }
    }
    fn follow(&mut self, _run: &str) -> Follow {
        self.follow.clone().unwrap_or(Follow::Running)
    }
    fn start_build(&mut self, request: &BuildRequest) -> Start {
        self.started.push(request.clone());
        Start::Started {
            run: format!("daedalus-build@{}", self.started.len()),
        }
    }
    fn installed(&mut self) -> bool {
        true
    }
    fn apps(&mut self) -> BTreeMap<String, AppBuildFacts> {
        BTreeMap::from([(
            "widget".to_owned(),
            AppBuildFacts {
                id: "a1".into(),
                name: "widget".into(),
                build_on_box: true,
                github_repo_id: Some(4242),
                build_strategy: "auto".into(),
                build_publish: "live".into(),
                railpack_env: Map::new(),
            },
        )])
    }
    fn buildable_names(&mut self) -> Vec<String> {
        vec!["widget".into()]
    }
    fn warnings(&mut self, _app: &str, _status: &BuildStatus) -> Option<Value> {
        None
    }
    fn report(&mut self, row: &BuildRow) {
        self.reported.push((row.id.clone(), row.state));
    }
    fn forget_icon(&mut self, _app: &str) {}
    fn log(&mut self, _key: &str, _message: &str) {}
}

fn status(build: &str, state: &str, at: i64) -> BuildStatus {
    daedalus_deploy::builds::decode_build_status(&json!({
        "version": 1, "id": build, "app": "widget", "sha": sha('a'), "state": state,
        "updatedAt": daedalus_deploy::builds::iso(at),
    }))
    .unwrap()
}

#[test]
fn a_running_build_is_settled_after_a_restart() {
    let mut l = Ledger::in_memory().unwrap();
    let mut host = Host::default();
    let mut mint = || "unused".to_owned();
    l.insert_or_supersede_queued(&new(1, &sha('a')), T0)
        .unwrap();
    let mut state = SchedulerState::fresh(T0);
    assert!(run_tick(&mut host, &mut l, &mut state, T0 + 1_000, &mut mint).unwrap());
    assert_eq!(host.started.len(), 1, "started once");
    assert!(l.get_build(&id(1)).unwrap().unwrap().state.is_active());

    // The controller restarts: its memory is gone, the run with it.
    let mut state = SchedulerState::fresh(T0 + 5_000);
    host.follow = Some(Follow::Forgotten);
    run_tick(&mut host, &mut l, &mut state, T0 + 6_000, &mut mint).unwrap();
    assert_eq!(
        host.started.len(),
        1,
        "a running row is never started again"
    );

    // The host's status file still speaks for it: the row follows it.
    host.status = Some(status(&id(1), "succeeded", T0 + 7_000));
    run_tick(&mut host, &mut l, &mut state, T0 + 8_000, &mut mint).unwrap();
    assert_eq!(
        l.get_build(&id(1)).unwrap().unwrap().state,
        BuildState::Succeeded
    );
    assert!(host
        .reported
        .iter()
        .any(|(i, s)| *i == id(1) && *s == BuildState::Succeeded));
}

#[test]
fn a_build_nobody_speaks_for_times_out() {
    let mut l = Ledger::in_memory().unwrap();
    let mut host = Host::default();
    let mut mint = || "unused".to_owned();
    l.insert_or_supersede_queued(&new(1, &sha('a')), T0)
        .unwrap();
    let mut state = SchedulerState::fresh(T0);
    run_tick(&mut host, &mut l, &mut state, T0 + 1_000, &mut mint).unwrap();
    let mut state = SchedulerState::fresh(T0 + 2_000);
    host.follow = Some(Follow::Forgotten);
    run_tick(&mut host, &mut l, &mut state, T0 + 101 * 60_000, &mut mint).unwrap();
    let row = l.get_build(&id(1)).unwrap().unwrap();
    assert_eq!(
        (row.state, row.error.as_deref()),
        (BuildState::Failed, Some("timed out"))
    );
}

// ── the actions' doors ──────────────────────────────────────────────────────

struct Gh {
    tip: String,
    calls: u32,
}
impl Github for Gh {
    fn link(&mut self, _app: &ActionApp) -> Result<i64, String> {
        self.calls += 1;
        Ok(4242)
    }
    fn repo_by_id(&mut self, _id: i64) -> Result<(String, String), String> {
        Ok(("acme/widget".into(), "main".into()))
    }
    fn tip(&mut self, _full_name: &str, _branch: &str) -> Result<Option<String>, String> {
        Ok(Some(self.tip.clone()))
    }
}

fn action_app() -> ActionApp {
    ActionApp {
        id: "a1".into(),
        name: "widget".into(),
        managed_in_nix: false,
        source_mode: "registry".into(),
        build_on_box: true,
        build_strategy: "auto".into(),
        build_publish: "live".into(),
    }
}

#[test]
fn build_now_under_one_key_answers_once() {
    let mut l = Ledger::in_memory().unwrap();
    let mut gh = Gh {
        tip: sha('a'),
        calls: 0,
    };
    let key = RequestKey {
        principal: "operator".into(),
        operation: "build.now".into(),
        target: "widget".into(),
        key: "k1".into(),
    };
    let mut n = 0;
    let mut mint = || {
        n += 1;
        id(n)
    };
    let app = action_app();
    let first = build_now(
        &mut l,
        &mut gh,
        Some(&app),
        "widget",
        "operator",
        Some(&key),
        T0,
        &mut mint,
    )
    .unwrap()
    .unwrap();
    assert!(!first.existing);
    // The tip moves; the same key still answers with the first build.
    gh.tip = sha('b');
    let again = build_now(
        &mut l,
        &mut gh,
        Some(&app),
        "widget",
        "operator",
        Some(&key),
        T0 + 1,
        &mut mint,
    )
    .unwrap()
    .unwrap();
    assert_eq!(again, first);
    assert_eq!(gh.calls, 1, "a replay asks GitHub nothing");
    assert_eq!(queued(&l).len(), 1);
    // The key under another target is another request.
    let other = RequestKey {
        target: "gadget".into(),
        ..key.clone()
    };
    let refused = build_now(
        &mut l,
        &mut gh,
        None,
        "gadget",
        "operator",
        Some(&other),
        T0 + 2,
        &mut mint,
    )
    .unwrap();
    assert_eq!(refused, Err("No app named gadget.".into()));
}

#[test]
fn cancel_asks_the_host_first_and_is_idempotent() {
    let mut l = Ledger::in_memory().unwrap();
    l.insert_or_supersede_queued(&new(1, &sha('a')), T0)
        .unwrap();
    let mut stop = |_: &str| CancelAnswer {
        outcome: "done".into(),
        detail: String::new(),
    };
    assert_eq!(
        cancel_build(&mut l, "widget", &id(1), &mut stop, T0).unwrap(),
        Err("This build is still queued — nothing is running to stop.".into())
    );
    l.claim_queued(&id(1), T0 + 1).unwrap();
    let mut refused = |_: &str| CancelAnswer {
        outcome: "failed".into(),
        detail: "unit busy".into(),
    };
    assert!(cancel_build(&mut l, "widget", &id(1), &mut refused, T0 + 2)
        .unwrap()
        .is_err());
    assert!(
        l.get_build(&id(1)).unwrap().unwrap().state.is_active(),
        "nothing written on a refusal"
    );
    assert_eq!(
        cancel_build(&mut l, "widget", &id(1), &mut stop, T0 + 3).unwrap(),
        Ok(())
    );
    assert_eq!(
        l.get_build(&id(1)).unwrap().unwrap().state,
        BuildState::Cancelled
    );
    assert_eq!(
        cancel_build(&mut l, "widget", &id(1), &mut stop, T0 + 4).unwrap(),
        Ok(())
    );
    assert_eq!(
        cancel_build(&mut l, "gadget", &id(1), &mut stop, T0).unwrap(),
        Err("No such build.".into())
    );
}

#[test]
fn a_manual_deploy_needs_an_image() {
    assert_eq!(
        deploy_request("widget", None, "op"),
        Err("no app named widget".into())
    );
    assert!(deploy_request("widget", Some("local"), "op")
        .unwrap_err()
        .contains("no image to pull"));
    let ok = deploy_request("widget", Some("registry"), "op").unwrap();
    assert_eq!(
        serde_json::to_value(ok).unwrap(),
        json!({ "app": "widget", "reason": "manual redeploy", "actor": "op" })
    );
}
