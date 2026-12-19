//! The sweep's GitHub pass (core/builds/sweep.ts `sweepGithub`), transcribed
//! from Node's branches: what it pins, what it queues, what it logs once and
//! when it stops.

use std::collections::HashMap;

use daedalus_deploy::apps::App;
use daedalus_deploy::create::InstallationRepo;
use daedalus_deploy::ledger::Ledger;
use daedalus_deploy::queue::BuildRow;
use daedalus_deploy::scheduler::SchedulerState;
use daedalus_deploy::sweep::{self, GhAnswer, Listed, SweepHost};
use serde_json::{json, Value};

const NOW: i64 = 1_780_000_000_000;
const HEAD: &str = "1111111111111111111111111111111111111111";

#[derive(Default)]
struct Gh {
    usable: bool,
    repos: Option<Listed>,
    apps: Vec<App>,
    heads: HashMap<String, GhAnswer>,
    raced: Vec<String>,
    pinned: Vec<(String, i64)>,
    asked: Vec<String>,
    once: Vec<(String, String)>,
    lines: Vec<String>,
    minted: u32,
    during_fetch: Option<Box<dyn FnOnce()>>,
}

impl SweepHost for Gh {
    fn token_usable(&mut self, _: i64) -> bool {
        self.usable
    }
    fn list_repos(&mut self) -> Listed {
        self.repos.clone().unwrap()
    }
    fn apps(&mut self) -> Vec<App> {
        self.apps.clone()
    }
    fn pin_repo(&mut self, app_id: &str, repo_id: i64) -> bool {
        if self.raced.iter().any(|a| a == app_id) {
            return false;
        }
        self.pinned.push((app_id.into(), repo_id));
        true
    }
    fn github(&mut self, path: &str) -> GhAnswer {
        self.asked.push(path.into());
        if let Some(deliver) = self.during_fetch.take() {
            deliver();
        }
        self.heads.get(path).cloned().unwrap_or(GhAnswer {
            status: 404,
            body: None,
            error: None,
            retry_after_ms: None,
        })
    }
    fn log_once(&mut self, key: &str, message: &str) {
        self.once.push((key.into(), message.into()));
    }
    fn log(&mut self, line: &str) {
        self.lines.push(line.into());
    }
    fn mint_id(&mut self) -> String {
        self.minted += 1;
        format!("s-{}", self.minted)
    }
}

fn app(name: &str, over: Value) -> App {
    let mut a = json!({
        "id": format!("id-{name}"), "name": name, "stage": "live", "awaitingImage": false, "managedInNix": false,
        "sourceMode": "registry", "deployEnable": true, "image": null, "hostname": null, "postgres": false,
        "objectStorage": false, "litellm": false, "prometheus": false, "mail": false, "authMode": "none",
        "authHealthPath": null, "authIsolated": false, "authAllowedGroups": null, "authBypassRule": null,
        "egressContainer": null, "egressHostPort": null, "limitCpus": null, "limitMemoryMb": null,
        "limitPids": null, "description": "", "notes": {}, "githubRepoId": null, "buildStrategy": "railpack",
        "buildPublish": "live", "railpackEnv": {}, "buildOnBox": true, "updatedAt": "2026-12-01T10:00:00.000Z",
        "envVars": [], "tasks": []
    });
    for (k, v) in over.as_object().unwrap() {
        a[k] = v.clone();
    }
    serde_json::from_value(a).unwrap()
}

fn repo(id: i64, full: &str, branch: &str) -> InstallationRepo {
    InstallationRepo {
        id,
        name: full.split('/').nth(1).unwrap().into(),
        full_name: full.into(),
        default_branch: branch.into(),
    }
}

fn head(sha: &str) -> GhAnswer {
    GhAnswer {
        status: 200,
        body: Some(json!({ "sha": sha })),
        error: None,
        retry_after_ms: None,
    }
}

#[test]
fn it_skips_github_while_backed_off_or_without_a_token() {
    let mut l = Ledger::in_memory().unwrap();
    let mut state = SchedulerState::fresh(NOW);
    let mut rec = sweep::SweepRecord::default();
    let mut gh = Gh::default();
    state.github_backoff_until = NOW + 1;
    assert_eq!(
        sweep::sweep_github(&mut l, &mut gh, &mut state, &mut rec, NOW)
            .unwrap()
            .as_deref(),
        Some("rate limited")
    );
    state.github_backoff_until = 0;
    assert_eq!(
        sweep::sweep_github(&mut l, &mut gh, &mut state, &mut rec, NOW)
            .unwrap()
            .as_deref(),
        Some("no usable installation token")
    );
    assert_eq!(gh.once[0].0, "github:no-token");

    gh.usable = true;
    gh.repos = Some(Err(("GitHub answered 403.".into(), Some(60_000))));
    assert_eq!(
        sweep::sweep_github(&mut l, &mut gh, &mut state, &mut rec, NOW)
            .unwrap()
            .as_deref(),
        Some("GitHub answered 403.")
    );
    assert_eq!(state.github_backoff_until, NOW + 60_000);
    assert_eq!(
        gh.once[1],
        (
            "github:list-repos".into(),
            "sweep: listing repositories failed: GitHub answered 403.".into()
        )
    );
}

#[test]
fn it_pins_and_queues_each_unbuilt_head() {
    let mut l = Ledger::in_memory().unwrap();
    let mut state = SchedulerState::fresh(NOW);
    let mut rec = sweep::SweepRecord::default();
    let built: BuildRow = serde_json::from_value(json!({
        "id": "b-1", "appId": "id-built", "app": "built", "lane": "main", "prNumber": null, "sha": HEAD,
        "strategy": "auto", "resolvedStrategy": null, "publish": "live", "requestedBy": "webhook", "actor": null,
        "deliveryId": null, "state": "succeeded", "phase": "", "error": null, "detected": null, "warnings": null,
        "facts": null, "checks": null, "digest": "sha256:a", "imageRef": null, "sizeBytes": null, "timings": {},
        "checkRunId": null, "deploymentId": null, "reported": false, "createdAt": NOW - 10, "startedAt": null,
        "updatedAt": NOW - 10
    }))
    .unwrap();
    l.import_row(&built).unwrap();

    let mut gh = Gh {
        usable: true,
        repos: Some(Ok(vec![
            repo(1, "octo/Iris", "main"),
            repo(2, "octo/hermes", "feat/x y"),
            repo(3, "octo/built", "main"),
            repo(4, "octo/raced", "main"),
            repo(5, "octo/pinned", "main"),
            repo(6, "octo/later", "main"),
        ])),
        apps: vec![
            app("iris", json!({})),
            app(
                "hermes",
                json!({ "githubRepoId": 2, "buildPublish": "candidate", "buildStrategy": "nonsense" }),
            ),
            app("built", json!({ "githubRepoId": 3 })),
            app("raced", json!({})),
            app("pinned", json!({ "githubRepoId": 9 })),
            app("nix", json!({ "managedInNix": true })),
            app("local", json!({ "sourceMode": "local" })),
            app("off", json!({ "buildOnBox": false })),
            app("later", json!({ "githubRepoId": 6 })),
        ],
        raced: vec!["id-raced".into()],
        ..Gh::default()
    };
    gh.heads
        .insert("/repos/octo/Iris/commits/main".into(), head(HEAD));
    gh.heads.insert(
        "/repos/octo/hermes/commits/feat/x%20y".into(),
        head("2222222222222222222222222222222222222222"),
    );
    gh.heads
        .insert("/repos/octo/built/commits/main".into(), head(HEAD));
    gh.heads.insert(
        "/repos/octo/later/commits/main".into(),
        GhAnswer {
            status: 403,
            body: None,
            error: None,
            retry_after_ms: Some(90_000),
        },
    );

    let skipped = sweep::sweep_github(&mut l, &mut gh, &mut state, &mut rec, NOW).unwrap();
    // The rate limit on `later`'s head stops the pass and backs off.
    assert_eq!(skipped.as_deref(), Some("rate limited"));
    assert_eq!(state.github_backoff_until, NOW + 90_000);
    assert_eq!(rec.pinned, ["iris"]);
    assert_eq!(gh.pinned, [("id-iris".to_owned(), 1)]);
    assert_eq!(rec.enqueued, ["iris", "hermes"]);
    let queued = l.queued_builds().unwrap();
    let hermes = queued.iter().find(|b| b.app == "hermes").unwrap();
    assert_eq!(
        (
            hermes.publish.word(),
            hermes.strategy.word(),
            hermes.requested_by.word()
        ),
        ("candidate", "auto", "sweep")
    );
    assert_eq!(queued.len(), 2);
    assert_eq!(
        gh.asked,
        [
            "/repos/octo/Iris/commits/main",
            "/repos/octo/hermes/commits/feat/x%20y",
            "/repos/octo/built/commits/main",
            "/repos/octo/later/commits/main",
        ]
    );
    assert!(gh
        .lines
        .contains(&"[builds] pinned iris to octo/Iris (repository id 1)".to_owned()));
    assert!(gh
        .lines
        .contains(&"[builds] sweep: enqueued iris 1111111 (main HEAD, not built)".to_owned()));
    let once: Vec<&str> = gh.once.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        once,
        [
            "pin-mismatch:pinned",
            "repo-missing:pinned",
            "github:head:403"
        ]
    );
    assert_eq!(
        gh.once[0].1,
        "pinned is pinned to repository id 9, but octo/pinned is 5; the pin is kept"
    );
    assert_eq!(
        gh.once[2].1,
        "sweep: reading octo/later's main failed: GitHub's rate limit is spent; try again in 2 min."
    );
}

#[test]
fn the_failures_read_as_node_words_them() {
    let a = |status, error: Option<&str>, retry| GhAnswer {
        status,
        body: None,
        error: error.map(Into::into),
        retry_after_ms: retry,
    };
    assert_eq!(
        sweep::describe_gh_failure(&a(0, Some("timeout"), None)),
        "GitHub did not answer within 10 seconds."
    );
    assert_eq!(
        sweep::describe_gh_failure(&a(401, None, Some(1))),
        "GitHub refused the installation token; a new one has been requested."
    );
    assert_eq!(
        sweep::describe_gh_failure(&a(500, None, None)),
        "GitHub answered 500."
    );
}

#[test]
fn a_delayed_sweep_cannot_supersede_a_concurrent_delivery() {
    use daedalus_deploy::ledger::{DeliveryRecord, NewBuild};
    let path = std::env::temp_dir().join(format!("deploy-sweep-{}.db", std::process::id()));
    let open = || Ledger::open(rusqlite::Connection::open(&path).unwrap()).unwrap();
    let mut sweep = open();
    let mut webhook = open();
    let mut gh = Gh {
        usable: true,
        repos: Some(Ok(vec![repo(1, "octo/iris", "main")])),
        apps: vec![app("iris", json!({"githubRepoId":1}))],
        heads: HashMap::from([("/repos/octo/iris/commits/main".into(), head(HEAD))]),
        during_fetch: Some(Box::new(move || {
            let push: NewBuild = serde_json::from_value(json!({
                "id":"newer", "appId":"id-iris", "app":"iris", "lane":"main",
                "sha":"2".repeat(40), "strategy":"railpack", "publish":"live",
                "requestedBy":"webhook", "deliveryId":"delivery"
            }))
            .unwrap();
            let event = DeliveryRecord {
                id: "delivery".into(),
                event: "push".into(),
                action: None,
                outcome: "queueing".into(),
                edge: None,
            };
            webhook.record_delivery(&event, Some(&push), NOW).unwrap();
        })),
        ..Default::default()
    };
    let mut state = SchedulerState::fresh(NOW);
    let mut rec = sweep::SweepRecord::default();
    sweep::sweep_github(&mut sweep, &mut gh, &mut state, &mut rec, NOW).unwrap();
    assert_eq!(sweep.queued_builds().unwrap()[0].id, "newer");
    assert!(rec.enqueued.is_empty());
    assert_eq!(
        sweep.delivery_outcome("delivery").unwrap().as_deref(),
        Some("queued:newer")
    );

    // A later, fresh lookup is still allowed to supersede a waiting build.
    gh.heads.insert(
        "/repos/octo/iris/commits/main".into(),
        head(&"3".repeat(40)),
    );
    sweep::sweep_github(&mut sweep, &mut gh, &mut state, &mut rec, NOW + 1).unwrap();
    assert_eq!(sweep.queued_builds().unwrap()[0].sha, "3".repeat(40));
    assert_eq!(rec.enqueued, ["iris"]);
    drop(sweep);
    std::fs::remove_file(path).unwrap();
}
