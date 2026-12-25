//! The collector against a GitHub that answers by path, counted.
use super::super::Net;
use super::*;
use serde_json::json;
use std::sync::{
    atomic::{AtomicU64, Ordering::SeqCst},
    Arc,
};

const NOW: u64 = 1_797_508_800; // 2026-12-17T12:00:00Z

/// A recorded reply: status, body, and the pause it asks for.
type Reply = (u16, String, Option<u64>);

#[derive(Default)]
struct GitHub {
    /// path → (status, body, pause)
    replies: Mutex<HashMap<String, Reply>>,
    asked: Mutex<Vec<(String, String)>>,
    /// What an anonymous read of a runners list is told; `Unavailable` unset.
    anyone: Mutex<HashMap<String, Result<String, Failure>>>,
    anyone_asked: Mutex<Vec<String>>,
}
impl GitHub {
    fn reply(&self, path: &str, status: u16, body: Value) {
        self.replies
            .lock()
            .unwrap()
            .insert(path.into(), (status, body.to_string(), None));
    }
    fn count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}
impl Net for Arc<GitHub> {
    fn fetch(&self, url: &str, _: Duration) -> Result<super::super::Fetched, Failure> {
        let path = url.strip_prefix(API).unwrap().to_owned();
        assert!(
            path.ends_with("/actions/runners?per_page=100"),
            "only the runners list is read anonymously, not {path}"
        );
        self.anyone_asked.lock().unwrap().push(path.clone());
        let said = self.anyone.lock().unwrap().get(&path).cloned();
        said.unwrap_or(Err(Failure::Unavailable))
            .map(|body| super::super::Fetched {
                body: body.into_bytes(),
                more: false,
                backoff: None,
                moved: false,
            })
    }
    fn actions(&self, url: &str, _: Duration, token: &str) -> Result<Answered, Failure> {
        let path = url.strip_prefix(API).unwrap().to_owned();
        self.asked
            .lock()
            .unwrap()
            .push((path.clone(), token.into()));
        let replies = self.replies.lock().unwrap();
        let (status, body, pause) = replies
            .get(&path)
            .cloned()
            .unwrap_or((404, "{}".into(), None));
        Ok(Answered {
            status,
            body: body.into_bytes(),
            pause,
        })
    }
}

fn file(edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut v = json!({
        "version": 1, "generation": 5, "mintedAt": "x",
        "watched": [
            {"fullName": "org/app", "kind": "app"},
            {"fullName": "org/denied", "kind": "app"},
            {"fullName": "org2/site", "kind": "project"},
            {"fullName": "other/none", "kind": "project"}
        ],
        "grants": [
            {"account": "org", "accountId": 1, "installation": 11,
             "repositories": [{"id": 1, "fullName": "org/app"}, {"id": 2, "fullName": "org/denied"}],
             "permissions": {"actions": "read", "metadata": "read"},
             "token": "ghs_org", "expiresAt": NOW + 3600},
            {"account": "org2", "accountId": 2, "installation": 22,
             "repositories": [{"id": 3, "fullName": "org2/site"}],
             "permissions": {"actions": "read", "metadata": "read"},
             "token": "ghs_org2", "expiresAt": NOW + 3600}
        ],
        "refused": []
    });
    edit(&mut v);
    serde_json::to_vec(&v).unwrap()
}

fn run(repo: &str, id: u64, status: &str, conclusion: Option<&str>, created: &str) -> Value {
    json!({"id": id, "name": "CI", "workflow_id": 9, "head_branch": "main", "event": "push",
        "status": status, "conclusion": conclusion, "run_attempt": 1, "head_sha": "abc",
        "created_at": created, "run_started_at": created, "updated_at": created,
        "html_url": format!("https://github.com/{repo}/actions/runs/{id}"),
        "actor": {"login": "me"}, "repository": {"full_name": repo}})
}
fn jobs(repo: &str, run: u64) -> Value {
    json!({"total_count": 1, "jobs": [{"id": run * 10, "run_id": run, "run_attempt": 1,
        "name": "build", "status": "completed", "conclusion": "success",
        "started_at": "2026-12-17T10:00:00Z", "completed_at": "2026-12-17T10:02:00Z",
        "labels": ["ubuntu-latest"], "runner_name": "GitHub Actions 1",
        "runner_group_name": "GitHub Actions",
        "html_url": format!("https://github.com/{repo}/actions/runs/{run}/job/{}", run * 10),
        "steps": []}]})
}
const RUNS: &str = "/repos/org/app/actions/runs?per_page=100&created=%3E%3D2026-11-17";
const SITE_RUNS: &str = "/repos/org2/site/actions/runs?per_page=100&created=%3E%3D2026-11-17";

struct Rig {
    live: Live,
    github: Arc<GitHub>,
    slot: Arc<Mutex<Vec<u8>>>,
    files: Arc<Mutex<Option<Vec<u8>>>>,
    clock: Arc<AtomicU64>,
}

fn rig() -> Rig {
    let github = Arc::new(GitHub::default());
    let clock = Arc::new(AtomicU64::new(NOW));
    let slot = Arc::new(Mutex::new(file(|_| {})));
    let now = clock.clone();
    let wall = clock.clone();
    let mut live = Live::new(
        Box::new(github.clone()),
        Box::new(move || now.load(SeqCst)),
        Box::new(move || {
            chrono::DateTime::from_timestamp(i64::try_from(wall.load(SeqCst)).unwrap(), 0).unwrap()
        }),
    )
    .unwrap();
    let bytes = slot.clone();
    let files = Arc::new(Mutex::new(None::<Vec<u8>>));
    let published = files.clone();
    live.actions = State::new(
        Box::new(move |_| Some(bytes.lock().unwrap().clone())),
        Box::new(move |_| published.lock().unwrap().clone()),
    );
    // org/app: twenty runs, the newest live, two failed; org2/site: one.
    let mut runs = vec![run(
        "org/app",
        100,
        "in_progress",
        None,
        "2026-12-17T11:00:00Z",
    )];
    for n in 1..20u64 {
        let failed = n == 7 || n == 15;
        runs.push(run(
            "org/app",
            100 + n,
            "completed",
            Some(if failed { "failure" } else { "success" }),
            &format!("2026-12-{:02}T09:00:00Z", 17 - (n / 2)),
        ));
    }
    github.reply(RUNS, 200, json!({"total_count": 20, "workflow_runs": runs}));
    github.reply(
        "/repos/org/app/actions/workflows?per_page=100",
        200,
        json!({"total_count": 1, "workflows": [{"id": 9, "name": "CI", "path": ".github/workflows/ci.yml",
            "state": "active", "html_url": "https://github.com/org/app/blob/main/.github/workflows/ci.yml"}]}),
    );
    for n in 0..20u64 {
        github.reply(
            &format!(
                "/repos/org/app/actions/runs/{}/attempts/1/jobs?per_page=100",
                100 + n
            ),
            200,
            jobs("org/app", 100 + n),
        );
    }
    github.reply(
        "/repos/org/denied/actions/runs?per_page=100&created=%3E%3D2026-11-17",
        403,
        json!({"message": "Resource not accessible by integration"}),
    );
    github.reply(
        SITE_RUNS,
        200,
        json!({"total_count": 1, "workflow_runs": [run("org2/site", 900, "completed", Some("cancelled"), "2026-12-01T00:00:00Z")]}),
    );
    github.reply(
        "/repos/org2/site/actions/workflows?per_page=100",
        200,
        json!({"total_count": 0, "workflows": []}),
    );
    github.reply(
        "/repos/org2/site/actions/runs/900/attempts/1/jobs?per_page=100",
        200,
        jobs("org2/site", 900),
    );
    Rig {
        live,
        github,
        slot,
        files,
        clock,
    }
}

#[test]
fn only_read_grants_on_the_accounts_own_repositories_are_kept() {
    let kept = |edit: fn(&mut Value)| parse(&file(edit), NOW).unwrap().grants.len();
    assert_eq!(kept(|_| {}), 2);
    // More than actions and metadata, any write, or no actions at all.
    assert_eq!(
        kept(|v| v["grants"][0]["permissions"]["contents"] = "read".into()),
        1
    );
    assert_eq!(
        kept(|v| v["grants"][0]["permissions"]["actions"] = "write".into()),
        1
    );
    assert_eq!(
        kept(|v| v["grants"][0]["permissions"] = json!({"metadata": "read"})),
        1
    );
    // Expired or about to, a token this reader will not put in a header.
    assert_eq!(kept(|v| v["grants"][0]["expiresAt"] = (NOW + 30).into()), 1);
    assert_eq!(kept(|v| v["grants"][0]["token"] = "a\r\nb".into()), 1);
    // A repository of another account, or none.
    assert_eq!(
        kept(|v| v["grants"][0]["repositories"][0]["fullName"] = "org2/site".into()),
        1
    );
    assert_eq!(kept(|v| v["grants"][1]["repositories"] = json!([])), 1);
    // A watched name that is not a repository is no list at all.
    assert!(parse(&file(|v| v["watched"][0]["fullName"] = "../x".into()), NOW).is_none());
    assert!(parse(&file(|v| v["version"] = 2.into()), NOW).is_none());
    assert!(parse(b"{", NOW).is_none());
}

#[test]
fn a_collection_reads_each_repository_with_its_own_accounts_grant() {
    let r = rig();
    let c = r.live.actions().unwrap();
    let by = |name: &str| c.repos.iter().find(|x| x.full_name == name).unwrap();
    assert_eq!(
        c.repos
            .iter()
            .map(|x| x.full_name.as_str())
            .collect::<Vec<_>>(),
        ["org/app", "org/denied", "org2/site", "other/none"]
    );
    assert_eq!(by("org/app").access.runs, "app");
    assert_eq!(by("org/app").access.workflows, "app");
    assert_eq!(by("org/denied").access.runs, "needs-actions");
    // No workflows reply recorded: GitHub's 404.
    assert_eq!(by("org/denied").access.workflows, "denied");
    assert_eq!(by("org2/site").access.runs, "app");
    assert_eq!(by("other/none").access.runs, "needs-actions");
    assert!(by("other/none").runs.is_none());
    // Every request went with the grant of the repository's own account,
    // and none for the repository no grant covers.
    for (path, token) in r.github.asked.lock().unwrap().iter() {
        let want = if path.starts_with("/repos/org2/") {
            "ghs_org2"
        } else {
            "ghs_org"
        };
        assert_eq!(token, want, "{path}");
        assert!(!path.starts_with("/repos/other/"), "{path}");
    }
    // Sixteen fresh job reads, the live run first, then the failed ones,
    // then the newest; org2's run competes in the same sixteen.
    let app = &by("org/app").jobs;
    let site = &by("org2/site").jobs;
    assert_eq!(app.len() + site.len(), 16);
    let read: Vec<u64> = app.iter().map(|j| j.run).collect();
    for must in [100, 107, 115] {
        assert!(read.contains(&must), "{must} in {read:?}");
    }
    assert_eq!(app[0].page["jobs"][0]["runId"], 100);
}

#[test]
fn remembered_answers_are_free_and_bound_to_the_grant() {
    let r = rig();
    r.live.actions().unwrap();
    let first = r.github.count();
    // Within the lists' three minutes: nothing but the five jobs the first
    // left unread; the live run's, kept a minute, is still remembered.
    r.clock.store(NOW + 30, SeqCst);
    let c = r.live.actions().unwrap();
    let second = r.github.count() - first;
    assert_eq!(second, 5);
    let total: usize = c.repos.iter().map(|x| x.jobs.len()).sum();
    assert_eq!(total, 21);
    // The org grant re-pointed (a repository dropped): its answers are not
    // served again, org2's still are.
    *r.slot.lock().unwrap() = file(|v| {
        v["grants"][0]["repositories"] = json!([{"id": 1, "fullName": "org/app"}]);
    });
    let before = r.github.count();
    let c = r.live.actions().unwrap();
    let asked: Vec<String> = r.github.asked.lock().unwrap()[before..]
        .iter()
        .map(|(p, _)| p.clone())
        .collect();
    assert!(asked.iter().any(|p| p == RUNS), "{asked:?}");
    assert!(
        !asked.iter().any(|p| p.starts_with("/repos/org2/")),
        "{asked:?}"
    );
    let denied = c
        .repos
        .iter()
        .find(|x| x.full_name == "org/denied")
        .unwrap();
    assert_eq!(denied.access.runs, "needs-actions");
}

#[test]
fn a_quota_reply_pauses_that_installation_alone() {
    let r = rig();
    r.github
        .replies
        .lock()
        .unwrap()
        .insert(RUNS.into(), (403, "{}".into(), Some(600)));
    let c = r.live.actions().unwrap();
    let app = c.repos.iter().find(|x| x.full_name == "org/app").unwrap();
    assert_eq!(app.access.runs, "budget");
    let site = c.repos.iter().find(|x| x.full_name == "org2/site").unwrap();
    assert_eq!(site.access.runs, "app");
    // Paused: the next collection asks org's installation nothing.
    r.clock.store(NOW + 60, SeqCst);
    let before = r.github.count();
    r.live.actions().unwrap();
    assert!(r.github.asked.lock().unwrap()[before..]
        .iter()
        .all(|(p, _)| !p.starts_with("/repos/org/")));
}

#[test]
fn the_allowance_is_one_for_every_account() {
    let r = rig();
    if let Ok(mut a) = r.live.actions.allowance.lock() {
        a.window = NOW;
        a.used = HOURLY - 1;
    }
    let c = r.live.actions().unwrap();
    let budget = c
        .repos
        .iter()
        .flat_map(|x| [&x.access.runs, &x.access.workflows])
        .filter(|a| *a == "budget")
        .count();
    // One request left for six lists; the uncovered repository asks nothing.
    assert_eq!(r.github.count(), 1);
    assert_eq!(budget, 5);
}

#[test]
fn no_list_is_no_answer() {
    let r = rig();
    *r.slot.lock().unwrap() = b"not json".to_vec();
    assert!(r.live.actions().is_err());
    assert_eq!(r.github.count(), 0);
}

#[test]
fn the_published_workflow_files_are_scanned_and_cost_no_request() {
    let r = rig();
    // Not published: no repository has files, and the tab is not assembled.
    let c = r.live.actions().unwrap();
    assert!(c.repos.iter().all(|x| x.files.is_none()));
    assert_eq!(tabs::workflows(&c.repos), None);
    let asked = r.github.count();

    let doc = json!({"version": 1, "repos": [
        {"fullName": "org/app", "access": "app", "files": [
            {"path": ".github/workflows/ci.yml", "sha": "s1",
             "text": "name: CI\non: [push]\njobs:\n  a:\n    runs-on: ubuntu-latest\n"}]},
        {"fullName": "ORG/denied", "access": "needs-actions", "files": []},
        {"fullName": "org2/site", "access": "app", "files": [
            {"path": ".github/workflows/pages.yml", "sha": "s2", "text": "on: push\n"}]},
        {"fullName": "other/none", "access": "unreachable", "files": []}
    ]});
    *r.files.lock().unwrap() = Some(serde_json::to_vec(&doc).unwrap());
    let c = r.live.actions().unwrap();
    // The files cost the reader no request: it never asks for `contents`.
    let asked: Vec<String> = r.github.asked.lock().unwrap()[asked..]
        .iter()
        .map(|(p, _)| p.clone())
        .collect();
    assert!(asked.iter().all(|p| p.contains("/actions/")), "{asked:?}");
    let app = c.repos.iter().find(|x| x.full_name == "org/app").unwrap();
    assert_eq!(app.access.files.as_deref(), Some("app"));
    let files = app.files.as_ref().unwrap();
    assert_eq!(files[0].file["triggers"], json!(["push"]));
    assert_eq!(files[0].file["runsOn"], json!(["ubuntu-latest"]));
    assert_eq!(c.repos[1].access.files.as_deref(), Some("needs-actions"));
    let tab = tabs::workflows(&c.repos).unwrap();
    assert_eq!(tab["totals"]["onPush"], 2);
    let row = &tab["repos"][0]["workflows"][0];
    assert_eq!(
        (row["id"].clone(), row["triggers"].clone()),
        (json!("9"), json!(["push"]))
    );
    // org2/site's API lists none: its rows are its files.
    let row = &tab["repos"][2]["workflows"][0];
    assert_eq!(row["id"], ".github/workflows/pages.yml");
    assert_eq!(row["name"], "pages.yml");
    assert_eq!(row["state"], "unknown");

    // Too many bytes, or another version, is no document.
    assert!(parse_files(&vec![b' '; MAX_FILES + 1]).is_none());
    assert!(parse_files(br#"{"version": 2, "repos": []}"#).is_none());
    assert!(parse_files(br#"{"version": 1, "repos": [], "x": 1}"#).is_none());
}

#[test]
fn stable_scope_survives_rotation_but_new_repo_account_or_permissions_force_reads() {
    let r = rig();
    r.live.actions().unwrap();
    let warmed = r.live.actions().unwrap();
    let before = r.github.count();
    *r.slot.lock().unwrap() = file(|v| {
        v["generation"] = 6.into();
        let grant = &mut v["grants"][0];
        grant["token"] = "rotated-fixture".into();
        grant["expiresAt"] = (NOW + 7200).into();
        grant["repositories"].as_array_mut().unwrap().reverse();
    });
    let rotated = r.live.actions().unwrap();
    assert_eq!(r.github.count(), before);
    assert_eq!(rotated.repos, warmed.repos);

    fn changed_scope(edit: fn(&mut Value)) {
        let r = rig();
        r.live.actions().unwrap();
        r.live.actions().unwrap();
        let before = r.github.count();
        *r.slot.lock().unwrap() = file(edit);
        r.live.actions().unwrap();
        let requests = r.github.asked.lock().unwrap();
        let paths = &requests[before..];
        assert!(paths.iter().any(|(p, _)| p == RUNS));
        assert!(paths.iter().any(|(p, _)| p.contains("/jobs?")));
        assert!(paths.iter().all(|(p, _)| p.starts_with("/repos/org/")));
    }
    changed_scope(|v| v["grants"][0]["repositories"][0]["id"] = 44.into());
    changed_scope(|v| v["grants"][0]["accountId"] = 55.into());
    changed_scope(|v| v["grants"][0]["installation"] = 66.into());
    changed_scope(|v| v["grants"][0]["permissions"] = json!({"actions":"read"}));
}

#[test]
fn incomplete_or_ambiguous_repository_identity_never_authorizes_a_cached_read() {
    let kept = |edit: fn(&mut Value)| parse(&file(edit), NOW).unwrap().grants.len();
    assert_eq!(
        kept(|v| {
            v["grants"][0].as_object_mut().unwrap().remove("accountId");
        }),
        1
    );
    assert_eq!(
        kept(|v| v["grants"][0]["repositories"][1]["id"] = 1.into()),
        1
    );
    assert_eq!(
        kept(|v| v["grants"][0]["repositories"][1]["fullName"] = "ORG/app".into()),
        1
    );
}

#[test]
fn recheck_the_complete_grant_after_the_last_input_including_expiry() {
    fn changed(edit: fn(&mut Value)) {
        let mut r = rig();
        let slot = r.slot.clone();
        r.live.actions.files = Box::new(move |_| {
            *slot.lock().unwrap() = file(edit);
            None
        });
        assert!(r.live.actions().is_err());
    }
    changed(|v| v["generation"] = 6.into());
    changed(|v| v["grants"][0]["token"] = "rotated-fixture".into());
    changed(|v| v["grants"][0]["expiresAt"] = (NOW + 7200).into());
    changed(|v| v["grants"][0]["repositories"][0]["id"] = 99.into());
    changed(|v| v["grants"][0]["permissions"] = json!({"actions":"read"}));
    changed(|v| v["grants"] = json!([]));
    let mut r = rig();
    let clock = r.clock.clone();
    r.live.actions.files = Box::new(move |_| {
        clock.store(NOW + 3600 - MARGIN, SeqCst);
        None
    });
    assert!(r.live.actions().is_err());
}

#[test]
fn runners_are_read_per_repository_through_its_grant_and_remembered() {
    let r = rig();
    r.github.reply(
        "/repos/org/app/actions/runners?per_page=100",
        200,
        json!({"total_count": 1, "runners": [{"id": 4, "name": "dae-mac-1", "os": "macOS",
            "status": "online", "busy": true, "labels": [{"id": 1, "name": "self-hosted"}]}]}),
    );
    r.github.reply(
        "/repos/org/denied/actions/runners?per_page=100",
        403,
        json!({"message": "Resource not accessible by integration"}),
    );
    let anyone = |path: &str, said: Result<Value, Failure>| {
        r.github
            .anyone
            .lock()
            .unwrap()
            .insert(path.into(), said.map(|v| v.to_string()));
    };
    anyone(
        "/repos/org/denied/actions/runners?per_page=100",
        Err(Failure::Revoked),
    );
    anyone(
        "/repos/other/none/actions/runners?per_page=100",
        Ok(json!({"total_count": 0, "runners": []})),
    );
    let c = r.live.runners().unwrap();
    let got: Vec<(&str, &str)> = c
        .repos
        .iter()
        .map(|x| (x.full_name.as_str(), x.access.as_str()))
        .collect();
    // In the host's order; org2/site has no runners endpoint (404). The one
    // GitHub refused and the one with no grant are asked with no token.
    assert_eq!(
        got,
        [
            ("org/app", "app"),
            ("org/denied", "needs-actions"),
            ("org2/site", "denied"),
            ("other/none", "public")
        ]
    );
    assert_eq!(
        c.repos[0].runners,
        Some(
            json!({"total_count": 1, "runners": [{"name": "dae-mac-1", "os": "macOS",
            "status": "online", "busy": true, "labels": [{"name": "self-hosted"}]}]})
        )
    );
    assert_eq!(r.github.count(), 3);
    let asked = r.github.asked.lock().unwrap().clone();
    assert!(asked.iter().all(|(p, t)| {
        (p.starts_with("/repos/org/") && t == "ghs_org")
            || (p.starts_with("/repos/org2/") && t == "ghs_org2")
    }));
    assert_eq!(r.github.anyone_asked.lock().unwrap().len(), 2);
    assert_eq!(c.repos[3].runners.as_ref().unwrap()["total_count"], 0);
    // Remembered: a second read sends nothing, with a token or without.
    r.live.runners().unwrap();
    assert_eq!(r.github.count(), 3);
    assert_eq!(r.github.anyone_asked.lock().unwrap().len(), 2);

    // GitHub silent or the hour spent: said per repository, and not kept.
    let r = rig();
    let access = |r: &Rig| r.live.runners().unwrap().repos[3].access.clone();
    assert_eq!(access(&r), "unreachable");
    let none = "/repos/other/none/actions/runners?per_page=100";
    let say = |v| r.github.anyone.lock().unwrap().insert(none.into(), Err(v));
    say(Failure::Quota(600));
    assert_eq!(access(&r), "budget");
    let sent = r.github.anyone_asked.lock().unwrap().len();
    assert_eq!(access(&r), "budget");
    assert_eq!(r.github.anyone_asked.lock().unwrap().len(), sent, "paused");
}
