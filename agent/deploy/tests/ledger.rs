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
use daedalus_deploy::webhook::{handle, VerifiedDelivery};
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
        edge: None,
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
    // The queue itself does not know commit order: a later write of an older
    // sha replaces the newer one, as in Node. The webhook keeps a late
    // delivery out before it gets here (Ledger::older_than_live, below).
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
    assert!(l.claim_dispatch(&id(1), T0 + 1).unwrap().is_some());
    assert!(l.claim_dispatch(&id(1), T0 + 2).unwrap().is_none());
    // A row superseded between read and claim is not started either.
    l.insert_or_supersede_queued(&new(2, &sha('b')), T0 + 3)
        .unwrap();
    l.insert_or_supersede_queued(&new(3, &sha('c')), T0 + 4)
        .unwrap();
    assert!(l.claim_dispatch(&id(2), T0 + 5).unwrap().is_none());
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
    fn setup_host(
        &mut self,
    ) -> Result<
        &mut dyn daedalus_deploy::apps::SettleHost,
        daedalus_deploy::scheduler::SetupUnavailable,
    > {
        // Exercise the unavailable-input path on every queue shape. The
        // complete setup adapter runs all recorded worlds in tests/apps.rs.
        Err(daedalus_deploy::scheduler::SetupUnavailable)
    }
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
    l.claim_dispatch(&id(1), T0 + 1).unwrap();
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

// ── a late delivery of an older push (an explained difference from Node) ───

struct OneApp;
impl daedalus_deploy::webhook::PushReads for OneApp {
    fn owner_id(&mut self) -> Option<i64> {
        Some(77)
    }
    fn installation_id(&mut self) -> Option<i64> {
        Some(9001)
    }
    fn app_for_repository(
        &mut self,
        _id: i64,
        _name: &str,
    ) -> Option<(String, daedalus_deploy::push::PushApp)> {
        Some((
            "widget".into(),
            serde_json::from_value(json!({
                "id": "a1", "githubRepoId": 4242, "buildOnBox": true, "managedInNix": false,
                "sourceMode": "registry", "buildStrategy": "auto", "buildPublish": "live",
            }))
            .unwrap(),
        ))
    }
    fn link_app_repo(&mut self, _app: &str) -> Option<i64> {
        None
    }
}

/// One push delivery, moving main from `before` to `after`.
fn push_delivery(n: u32, before: char, after: char, forced: bool) -> VerifiedDelivery {
    serde_json::from_value(json!({
        "version": 1,
        "id": format!("0b7e5c3a-1d2f-4e6a-9b8c-{n:012}"),
        "event": "push", "action": null, "repositoryId": 4242,
        "push": {
            "ref": "refs/heads/main", "before": sha(before), "after": sha(after),
            "deleted": false, "forced": forced,
            "repository": { "id": 4242, "name": "widget", "full_name": "acme/widget",
              "default_branch": "main", "fork": false, "owner": { "id": 77, "login": "acme" } },
            "installation": { "id": 9001 },
            "head_commit": null, "sender": { "login": "someone" },
        },
    }))
    .unwrap()
}

/// Deliver each push in turn; the reason each was ignored, or "queued".
/// A delivery queues one build at most, so its build id is its own number.
fn deliver(l: &mut Ledger, pushes: &[VerifiedDelivery]) -> Vec<String> {
    pushes
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let n: u32 = d.id[24..].parse().unwrap();
            let mut mint = || id(n);
            let a = handle(d, &mut OneApp, l, &mut mint, T0 + i as i64).unwrap();
            a.body["reason"]
                .as_str()
                .unwrap_or(a.body["status"].as_str().unwrap())
                .to_owned()
        })
        .collect()
}

fn live_sha(l: &Ledger) -> String {
    queued(l)[0].sha.clone()
}

#[test]
fn a_late_older_push_never_replaces_a_newer_queued_build() {
    // main moved 1 → 2 → 3; the second push is delivered first.
    let mut l = Ledger::in_memory().unwrap();
    let got = deliver(
        &mut l,
        &[
            push_delivery(2, '2', '3', false),
            push_delivery(1, '1', '2', false),
        ],
    );
    // Node queues the late 2 over 3 (fixtures: "delayed older push in a chain").
    // With only 2 → 3 recorded, 2 is proved to lie behind 3.
    assert_eq!(got, ["queued", "older-commit"]);
    assert_eq!(live_sha(&l), sha('3'));
    // Its delivery is recorded, ignored, and answers so when repeated.
    assert_eq!(
        l.delivery_outcome("0b7e5c3a-1d2f-4e6a-9b8c-000000000001")
            .unwrap()
            .as_deref(),
        Some("ignored:older-commit")
    );
}

#[test]
fn a_late_older_push_never_replaces_a_running_build() {
    let mut l = Ledger::in_memory().unwrap();
    deliver(&mut l, &[push_delivery(2, '2', '3', false)]);
    l.claim_dispatch(&id(2), T0 + 10).unwrap().unwrap();
    // Later moves 1 → 2 arrive; the running 3 is newer than both.
    let got = deliver(&mut l, &[push_delivery(1, '1', '2', false)]);
    assert_eq!(got, ["older-commit"]);
    assert!(
        queued(&l).is_empty(),
        "nothing queued behind the running build"
    );
}

#[test]
fn order_is_proved_across_a_gap_once_the_missing_push_arrives() {
    // main moved 1 → 2 → 3 → 4; delivered as 3 → 4, then 1 → 2, then 2 → 3.
    let mut l = Ledger::in_memory().unwrap();
    let got = deliver(
        &mut l,
        &[
            push_delivery(3, '3', '4', false),
            push_delivery(1, '1', '2', false),
            push_delivery(2, '2', '3', false),
        ],
    );
    // 1 → 2 cannot be placed yet (the move from 2 is missing): decided as
    // Node decides it, so 2 replaces 4. Once 2 → 3 arrives, 3 is behind
    // nothing queued (2 is), so it queues; the branch's head 4 is what the
    // host's tip check and a later push restore (the card's "compare
    // intended branch heads after outages").
    assert_eq!(got, ["queued", "queued", "queued"]);
    // With 2 → 3 delivered before 1 → 2, the late 1 → 2 is placed.
    let mut l = Ledger::in_memory().unwrap();
    let got = deliver(
        &mut l,
        &[
            push_delivery(3, '3', '4', false),
            push_delivery(2, '2', '3', false),
            push_delivery(1, '1', '2', false),
        ],
    );
    assert_eq!(got, ["queued", "older-commit", "older-commit"]);
    assert_eq!(live_sha(&l), sha('4'));
}

#[test]
fn a_force_push_back_to_an_older_commit_is_newer() {
    // 1 → 2 → 3, then force pushed back 3 → 2: the rollback is the newest
    // push even though its commit is older.
    let mut l = Ledger::in_memory().unwrap();
    let got = deliver(
        &mut l,
        &[
            push_delivery(1, '1', '2', false),
            push_delivery(2, '2', '3', false),
            push_delivery(3, '3', '2', true),
        ],
    );
    assert_eq!(got, ["queued", "queued", "queued"]);
    assert_eq!(live_sha(&l), sha('2'));
    // Forward again 2 → 3: the cycle proves no order, so it is newer, as in Node.
    let got = deliver(&mut l, &[push_delivery(4, '2', '3', false)]);
    assert_eq!(got, ["queued"]);
    assert_eq!(live_sha(&l), sha('3'));
}

#[test]
fn a_late_delivery_of_the_force_push_itself_is_placed() {
    // 1 → 2 → 3, 3 → 2 forced, then 2 → 5; the forced push arrives last.
    let mut l = Ledger::in_memory().unwrap();
    let got = deliver(
        &mut l,
        &[
            push_delivery(1, '1', '2', false),
            push_delivery(2, '2', '3', false),
            push_delivery(4, '2', '5', false),
            push_delivery(3, '3', '2', true),
        ],
    );
    assert_eq!(got, ["queued", "queued", "queued", "older-commit"]);
    assert_eq!(live_sha(&l), sha('5'));
}

#[test]
fn ordering_is_per_repository_and_branch() {
    use daedalus_deploy::ledger::{older_than, PushEdge};
    let edges = vec![(sha('2'), sha('3'))];
    let late = PushEdge {
        repo_id: 4242,
        git_ref: "refs/heads/main".into(),
        before: sha('1'),
        after: sha('2'),
    };
    assert!(older_than(&late, &sha('3'), &edges));
    assert!(
        !older_than(&late, &sha('3'), &[]),
        "nothing recorded proves nothing"
    );
    // Only this repository's branch is read: another repository's moves are
    // not in the edges older_than_live passes.
    let mut l = Ledger::in_memory().unwrap();
    let mut other = push_delivery(9, '2', '3', false);
    other.push.as_mut().unwrap().repository.id = 5;
    l.record_delivery(
        &DeliveryRecord {
            id: other.id.clone(),
            event: "push".into(),
            action: None,
            outcome: "ignored:no-app".into(),
            edge: Some(PushEdge {
                repo_id: 5,
                git_ref: "refs/heads/main".into(),
                before: sha('2'),
                after: sha('3'),
            }),
        },
        None,
        T0,
    )
    .unwrap();
    l.insert_or_supersede_queued(&new(1, &sha('3')), T0)
        .unwrap();
    assert!(!l.older_than_live("a1", Lane::Main, &late).unwrap());
}

/// The builds pages' two lists: the Now board (queued and running, oldest
/// asked first) and an app's newest builds.
#[test]
fn the_builder_lists_read_the_live_and_the_newest() {
    let mut l = Ledger::in_memory().unwrap();
    l.insert_or_supersede_queued(&new(1, &sha('a')), T0)
        .unwrap();
    l.claim_dispatch(&id(1), T0 + 1).unwrap().unwrap();
    l.insert_or_supersede_queued(&new(2, &sha('b')), T0 + 2)
        .unwrap();
    let mut pr = new(3, &sha('c'));
    pr.intent.lane = Lane::Pr;
    pr.intent.pr_number = Some(4);
    l.insert_or_supersede_queued(&pr, T0 + 3).unwrap();
    let live: Vec<String> = l.live_builds().unwrap().into_iter().map(|b| b.id).collect();
    assert_eq!(live, [id(1), id(2), id(3)]);
    let recent: Vec<String> = l
        .recent_builds("a1", 2)
        .unwrap()
        .into_iter()
        .map(|b| b.id)
        .collect();
    assert_eq!(recent, [id(3), id(2)]);
    assert!(l.recent_builds("other", 10).unwrap().is_empty());
}

mod webhook_acceptance {
    use super::*;
    use daedalus_deploy::webhook::{
        accept::{accept, Envelope, Reads, RunnerJob},
        PushReads,
    };
    use rusqlite::Result;

    #[derive(Default)]
    struct Source {
        owner: Option<i64>,
        jobs: Vec<Value>,
        effects: Vec<&'static str>,
        fail: bool,
    }
    impl PushReads for Source {
        fn owner_id(&mut self) -> Option<i64> {
            self.owner
        }
        fn installation_id(&mut self) -> Option<i64> {
            OneApp.installation_id()
        }
        fn app_for_repository(
            &mut self,
            id: i64,
            name: &str,
        ) -> Option<(String, daedalus_deploy::push::PushApp)> {
            OneApp.app_for_repository(id, name)
        }
        fn link_app_repo(&mut self, _: &str) -> Option<i64> {
            panic!("unexpected relink")
        }
    }
    impl Reads for Source {
        fn runner_account(&mut self, id: i64) -> bool {
            matches!(id, 77 | 88)
        }
        fn record_runner_job(&mut self, job: &RunnerJob) -> Result<()> {
            if self.fail {
                return Err(rusqlite::Error::InvalidQuery);
            }
            self.jobs.push(serde_json::to_value(job).unwrap());
            Ok(())
        }
    }
    fn source() -> Source {
        Source {
            owner: Some(77),
            ..Default::default()
        }
    }
    fn push() -> Envelope {
        Envelope {
            delivery: push_delivery(1, 'a', 'b', false),
            body_sha256: [42; 32],
            job: None,
        }
    }
    fn never() -> String {
        panic!("unexpected enqueue")
    }
    #[test]
    fn lost_reply_replays_first_answer_and_refuses_new_intent() {
        let mut ledger = Ledger::in_memory().unwrap();
        let mut e = push();
        let first = accept(&e, &mut source(), &mut ledger, &mut || id(1), T0).unwrap();
        assert!(first.wake);
        let again = accept(&e, &mut Source::default(), &mut ledger, &mut never, T0 + 1).unwrap();
        assert!(!again.wake);
        assert_eq!(first.body, again.body);
        e.body_sha256[0] += 1;
        assert_eq!(
            accept(&e, &mut source(), &mut ledger, &mut never, T0 + 2)
                .unwrap()
                .status,
            409
        );
        e.body_sha256[0] -= 1;
        e.delivery.action = Some("changed".into());
        assert_eq!(
            accept(&e, &mut source(), &mut ledger, &mut never, T0 + 3)
                .unwrap()
                .status,
            409
        );
        assert_eq!(ledger.queued_builds().unwrap().len(), 1);
        assert_eq!(ledger.prune_deliveries(T0 + 1).unwrap(), 1);
        assert!(accept(&e, &mut source(), &mut ledger, &mut || id(2), T0 + 4).is_ok());
    }

    #[test]
    fn a_failed_receipt_rolls_back_both_delivery_and_enqueue() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE deploy_delivery_receipts (id TEXT PRIMARY KEY, intent BLOB, answer TEXT);
            CREATE TRIGGER interrupt BEFORE INSERT ON deploy_delivery_receipts BEGIN SELECT RAISE(ABORT,'lost'); END;").unwrap();
        let mut ledger = Ledger::open(db).unwrap();
        let e = push();
        assert!(accept(&e, &mut source(), &mut ledger, &mut || id(1), T0).is_err());
        assert!(ledger.delivery_outcome(&e.delivery.id).unwrap().is_none());
        assert!(ledger.queued_builds().unwrap().is_empty());
    }

    #[test]
    fn pre_transfer_rows_are_never_requeued() {
        let mut ledger = Ledger::in_memory().unwrap();
        let e = push();
        handle(&e.delivery, &mut OneApp, &mut ledger, &mut || id(1), T0).unwrap();
        let answer = accept(&e, &mut source(), &mut ledger, &mut never, T0 + 1).unwrap();
        assert_eq!(answer.body["reason"], "duplicate");
        assert!(!answer.wake)
    }

    fn event(name: &str) -> Envelope {
        let mut e = push();
        e.delivery.event = name.into();
        e.delivery.push = None;
        e
    }
    #[test]
    fn installation_notifications_are_fresh_only() {
        for (kind, changed) in [
            ("installation", true),
            ("installation_repositories", true),
            ("installation_target", true),
            ("repository", true),
            ("ping", false),
            ("other", false),
        ] {
            let mut ledger = Ledger::in_memory().unwrap();
            let e = event(kind);
            let a = accept(&e, &mut source(), &mut ledger, &mut never, T0).unwrap();
            let b = accept(&e, &mut source(), &mut ledger, &mut never, T0 + 1).unwrap();
            assert_eq!(a.installation_changed, changed);
            assert!(!b.installation_changed);
            assert_eq!(a.body, b.body);
        }
    }

    fn job() -> Envelope {
        let mut e = event("workflow_job");
        e.delivery.action = Some("queued".into());
        e.job=Some(serde_json::from_value(json!({"ownerId":88,"owner":"trusted","repository":"widget","name":"x".repeat(220),"id":34,"run_id":80,"status":"queued",
        "created_at":"2026-11-19T11:00:00-03:00","started_at":"invalid","html_url":"https://example.org/","runner_name":"x".repeat(68),"labels":["Self-Hosted"]})).unwrap());
        e
    }

    #[test]
    fn runner_policy_drops_unauthorised_or_unready_jobs() {
        for (reason, case) in [
            ("no-app-identity", 0),
            ("bad-payload", 1),
            ("owner-mismatch", 2),
            ("bad-payload", 6),
            ("not-self-hosted", 3),
            ("waiting", 4),
            ("waiting", 5),
        ] {
            let mut ledger = Ledger::in_memory().unwrap();
            let mut e = job();
            let mut s = source();
            let j = e.job.as_mut().unwrap();
            match case {
                0 => s.owner = None,
                1 => e.job = None,
                2 => j.owner_id = 99,
                3 => j.labels.clear(),
                4 => j.status = "waiting".into(),
                6 => j.owner = "a/..".into(),
                _ => j.created_at.clear(),
            }
            let a = accept(&e, &mut s, &mut ledger, &mut never, T0).unwrap();
            assert_eq!(a.body["reason"], reason);
            assert!(s.jobs.is_empty())
        }
    }
    #[test]
    fn runner_failure_retries_and_receipt_prevents_rewrite() {
        for status in ["queued", "in_progress", "completed"] {
            let mut ledger = Ledger::in_memory().unwrap();
            let mut e = job();
            let j = e.job.as_mut().unwrap();
            j.status = status.into();
            j.labels.splice(..0, vec!["x".repeat(67); 16]);
            let mut s = source();
            s.fail = true;
            assert!(accept(&e, &mut s, &mut ledger, &mut never, T0).is_err());
            assert!(ledger.delivery_outcome(&e.delivery.id).unwrap().is_none());
            s.fail = false;
            let a = accept(&e, &mut s, &mut ledger, &mut never, T0).unwrap();
            assert_eq!(a.outcome, format!("job:{status}"));
            accept(&e, &mut s, &mut ledger, &mut never, T0 + 1).unwrap();
            assert_eq!(s.jobs.len(), 1);
            let job = &s.jobs[0];
            assert_eq!(job["repo"], "trusted/widget");
            assert_eq!(job["queued_at"], "2026-11-19T14:00:00.000Z");
            assert!(job["started_at"].is_null() && job["html_url"].is_null());
            assert_eq!(job["labels"].as_array().unwrap().len(), 16);
            assert_eq!(job["labels"][0].as_str().unwrap().len(), 64);
            assert_eq!(job["name"].as_str().unwrap().len(), 200);
            assert_eq!(job["runner_name"].as_str().unwrap().len(), 64);
        }
    }

    impl daedalus_deploy::webhook::accept::Notifications for Source {
        fn wake_scheduler(&mut self) {
            self.effects.push("wake")
        }
        fn request_token_refresh(&mut self) -> Result<()> {
            self.effects.push("refresh");
            if self.fail {
                return Err(rusqlite::Error::InvalidQuery);
            }
            Ok(())
        }
        fn pinned_apps(&mut self) -> Result<Vec<daedalus_deploy::push::PinnedApp>> {
            Ok(vec![daedalus_deploy::push::PinnedApp {
                name: "widget".into(),
                github_repo_id: Some(4242),
            }])
        }
        fn warn_repository_move(&mut self, _: &str, note: &str) {
            assert!(note.contains("widget"));
            self.effects.push("warn");
        }
        fn after_commit_error(&mut self, _: &str) {
            self.effects.push("error")
        }
    }
    #[test]
    fn fresh_updates_notify_after_commit_only() {
        use daedalus_deploy::webhook::accept::accept_and_notify;
        for fail in [true, false] {
            let mut ledger = Ledger::in_memory().unwrap();
            let mut e = event("repository");
            e.delivery.action = Some("renamed".into());
            let mut s = source();
            s.fail = fail;
            for _ in 0..2 {
                let a = accept_and_notify(&e, &mut s, &mut ledger, &mut never, T0).unwrap();
                assert_eq!(a.status, 200);
            }
            assert_eq!(s.effects, ["refresh", if fail { "error" } else { "warn" }]);
            let mut e = push();
            e.delivery.id = id(91);
            for _ in 0..2 {
                accept_and_notify(&e, &mut s, &mut ledger, &mut || id(92), T0 + 1).unwrap();
            }
            assert_eq!(s.effects[2..], ["wake"]);
        }
    }
}

#[test]
fn missing_ack_survives_reopen_and_blocks_replacement_until_exact_terminal_status() {
    let file = std::env::temp_dir().join(format!("dispatch-{}.db", std::process::id()));
    let open = || Ledger::open(rusqlite::Connection::open(&file).unwrap()).unwrap();
    let mut l = open();
    l.insert_or_supersede_queued(&new(1, &sha('a')), T0)
        .unwrap();
    l.claim_dispatch(&id(1), T0 + 1).unwrap().unwrap();
    drop(l);
    let mut l = open();
    l.insert_or_supersede_queued(&new(2, &sha('b')), T0 + 2)
        .unwrap();
    let mut host = Host::default();
    let now = T0 + 101 * 60_000;
    let mut state = SchedulerState::fresh(now);
    let mut mint = || "unused".to_owned();
    run_tick(&mut host, &mut l, &mut state, now, &mut mint).unwrap();
    assert_eq!(
        l.get_build(&id(1)).unwrap().unwrap().state,
        BuildState::Failed
    );
    assert!(host.started.is_empty());
    assert!(open().claim_dispatch(&id(2), now).unwrap().is_none());
    let mut wrong = status(&id(1), "succeeded", now + 1);
    wrong.sha = sha('b');
    host.status = Some(wrong);
    run_tick(&mut host, &mut l, &mut state, now + 2, &mut mint).unwrap();
    assert!(host.started.is_empty());
    host.status = Some(status(&id(1), "succeeded", now + 3));
    run_tick(&mut host, &mut l, &mut state, now + 4, &mut mint).unwrap();
    assert_eq!(host.started.len(), 1);
    assert_eq!(host.started[0].id, id(2));
    assert_eq!(open().pending_dispatch().unwrap().unwrap().0, id(2));
    drop(l);
    std::fs::remove_file(file).unwrap();
}
