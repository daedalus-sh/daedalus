//! Synthetic controller store, both ownership families and the same
//! triggers as the transferred writer. No reader, host verb or network.
use super::*;
use crate::{
    create::InstallationRepo,
    github_app::{SiteGithub, SiteGithubApp, TrustedAccount},
    webhook::{
        accept::{Envelope, RunnerJob},
        owned::{deliver, Host},
    },
};
use daedalus_store::{
    history::{Checkpoint as GameAt, Table as GameTable},
    Store,
};
use serde_json::json;
use std::path::PathBuf;

#[derive(Default)]
struct Fake {
    listed: i64,
    reads: u32,
    wakes: u32,
    runners: u32,
    broken: bool,
    unpublished: bool,
    race: Option<PathBuf>,
}
impl Host for Fake {
    fn site(&self) -> Option<SiteGithub> {
        Some(SiteGithub {
            app: Some(SiteGithubApp {
                id: 1,
                slug: "fixture".into(),
                client_id: String::new(),
                html_url: String::new(),
                owner: "owner".into(),
                owner_id: 77,
            }),
            trusted_accounts: vec![
                TrustedAccount {
                    id: 77,
                    login: "shadowed".into(),
                },
                TrustedAccount {
                    id: 88,
                    login: "trusted".into(),
                },
            ],
            ..Default::default()
        })
    }
    fn installation(&mut self) -> Result<Option<i64>> {
        ensure!(!self.broken, "offline");
        Ok((!self.unpublished).then_some(9001))
    }
    fn listing(&mut self) -> Result<Vec<InstallationRepo>> {
        self.reads += 1;
        if let Some(path) = self.race.take() {
            Ledger::open_owned(&path, rust("deploy"))?.pin_repository("a1", 99)?;
        }
        Ok(vec![InstallationRepo {
            id: self.listed,
            name: "WIDGET".into(),
            full_name: "owner/widget".into(),
            default_branch: "main".into(),
        }])
    }
    fn job_rows(
        &self,
        j: &RunnerJob,
        _: Vec<String>,
        _: Vec<String>,
    ) -> Result<Vec<(GameTable, String)>> {
        Ok(vec![(GameTable::RunnerJobs, serde_json::to_string(j)?)])
    }
    fn wake_runners(&mut self) {
        self.runners += 1
    }
    fn wake_scheduler(&mut self) {
        self.wakes += 1
    }
    fn refresh(&mut self) -> Result<()> {
        Ok(())
    }
    fn warn(&self, _: &str, _: &str) {}
    fn failed(&self, _: &str) {}
}
fn rust(family: &str) -> Fence<'_> {
    Fence {
        family,
        epoch: "synthetic",
        generation: 2,
        executor: Executor::Rust,
    }
}
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn setup(name: &str) -> Result<(Fixture, PathBuf, Store)> {
    let dir = std::env::temp_dir().join(format!("hook-{name}-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let path = dir.join("core.sqlite");
    let mut store = Store::open(&path)?;
    store.seed_history(
        GameAt {
            epoch: [5; 16],
            position: 1,
        },
        &[],
    )?;
    for family in ["deploy", "machines"] {
        let f = Fence {
            executor: Executor::Legacy,
            generation: 1,
            ..rust(family)
        };
        store.enroll_family(f)?;
        store.pause(f)?;
        let owner = store.transfer(f, Executor::Rust, &[1; 32], &[1; 32])?;
        store.resume(owner, &[1; 32])?;
    }
    let db = open(&path)?;
    db.execute_batch(SCHEMA)?;
    db.execute_batch(TABLES)?;
    db.execute_batch("INSERT INTO deploy_origin VALUES(1,zeroblob(16),1,zeroblob(32))")?;
    let row = json!({"id":"a1","name":"widget","stage":"live","awaiting_image":false,"managed_in_nix":false,"source_mode":"registry","deploy_enable":true,
        "postgres":false,"object_storage":false,"litellm":false,"prometheus":false,"mail":false,"auth_mode":"none","auth_isolated":false,
        "hostname":null,"image":null,"auth_health_path":null,"auth_allowed_groups":null,"auth_bypass_rule":null,"egress_container":null,"egress_host_port":null,"limit_cpus":null,"limit_memory_mb":null,"limit_pids":null,"description":"","notes":{},"railpack_env":{},"github_repo_id":null,"build_strategy":"auto","build_publish":"live","build_on_box":true,"updated_at":"2026-11-19T14:00:00.000Z"});
    db.execute(
        "INSERT INTO deploy_source(name,id,image) VALUES('apps','a1',?)",
        [row.to_string()],
    )?;
    Ok((Fixture(dir), path, store))
}
fn push() -> Envelope {
    let delivery=serde_json::from_value(json!({"version":1,"id":"0b7e5c3a-1d2f-4e6a-9b8c-000000000001",
        "event":"push","repositoryId":4242,"push":{"ref":"refs/heads/main","before":"a".repeat(40),"after":"b".repeat(40),"deleted":false,"forced":false,
        "repository":{"id":4242,"name":"widget","full_name":"owner/widget","default_branch":"main","fork":false,"owner":{"id":77,"login":"owner"}},
        "installation":{"id":9001},"sender":{"login":"someone"}}})).unwrap();
    Envelope {
        delivery,
        job: None,
        body_sha256: [4; 32],
    }
}
fn job(id: i64) -> Envelope {
    let mut e = push();
    e.delivery.push = None;
    e.delivery.event = "workflow_job".into();
    e.job=Some(serde_json::from_value(json!({"ownerId":id,"repository":"widget","name":"test","id":23,"run_id":11,"status":"queued",
        "created_at":"2026-12-01T00:00:00Z","labels":["self-hosted"]})).unwrap());
    e
}
fn send(path: &Path, e: &Envelope, host: &mut Fake) -> Result<crate::webhook::Answer> {
    deliver(
        path,
        rust("deploy"),
        e,
        host,
        &mut || "b0000000-0000-4000-8000-000000000001".into(),
        1_800_000_000_000,
    )
}
fn interrupt(path: &Path) -> Result<()> {
    open(path)?.execute_batch("CREATE TRIGGER interrupt BEFORE INSERT ON deploy_delivery_receipts BEGIN SELECT RAISE(ABORT,'simulated'); END;")?;
    Ok(())
}

#[test]
fn the_pin_comes_only_from_the_listing_and_shares_the_commit() -> Result<()> {
    let (_dir, path, mut store) = setup("pin")?;
    let mut host = Fake {
        listed: 4242,
        ..Default::default()
    };
    let e = push();
    interrupt(&path)?;
    assert!(send(&path, &e, &mut host).is_err());
    let mut ledger = Ledger::open_owned(&path, rust("deploy"))?;
    assert!(ledger.owned_apps()?[0].github_repo_id.is_none());
    assert!(ledger.queued_builds()?.is_empty());
    assert_eq!(host.wakes, 0);
    open(&path)?.execute_batch("DROP TRIGGER interrupt")?;
    let first = send(&path, &e, &mut host)?;
    assert!(first.wake);
    assert_eq!(ledger.owned_apps()?[0].github_repo_id, Some(4242));
    assert_eq!(ledger.queued_builds()?.len(), 1);
    let replay = send(&path, &e, &mut host)?;
    assert_eq!(first.body, replay.body);
    assert_eq!((host.wakes, host.reads), (1, 2));
    assert!(store.pause(rust("deploy")).is_err());
    let queued = ledger.queued_builds()?.remove(0);
    assert!(ledger
        .mark_cancelled(&queued.id, queued.updated_at + 1)?
        .is_some());
    store.pause(rust("deploy"))?;
    assert!(send(&path, &e, &mut host).is_err());
    assert!(ledger.owned_apps().is_err());
    Ok(())
}

#[test]
fn live_push_requires_the_owner_installation_before_link_or_enqueue() -> Result<()> {
    for pinned in [false, true] {
        for missing in [true, false] {
            let (_dir, path, _store) = setup("event-installation")?;
            let mut ledger = Ledger::open_owned(&path, rust("deploy"))?;
            if pinned {
                ledger.pin_repository("a1", 4242)?;
            }
            let mut host = Fake {
                listed: 4242,
                ..Default::default()
            };
            let mut e = push();
            let installation = &mut e.delivery.push.as_mut().unwrap().installation;
            if missing {
                *installation = None;
            } else {
                installation.as_mut().unwrap().id = 9002;
            }
            let reply = send(&path, &e, &mut host)?;
            assert_eq!(reply.outcome, "ignored:installation-mismatch");
            assert_eq!(send(&path, &e, &mut host)?.body, reply.body);
            assert_eq!(host.reads, 0);
            assert_eq!(host.wakes, 0);
            assert!(ledger.queued_builds()?.is_empty());
            assert_eq!(
                ledger.owned_apps()?[0].github_repo_id,
                pinned.then_some(4242)
            );
        }
    }
    Ok(())
}

#[test]
fn live_push_retries_after_installation_metadata_recovers() -> Result<()> {
    for pinned in [false, true] {
        let (_dir, path, _store) = setup("cache-installation")?;
        let mut ledger = Ledger::open_owned(&path, rust("deploy"))?;
        if pinned {
            ledger.pin_repository("a1", 4242)?;
        }
        let mut host = Fake {
            listed: 4242,
            unpublished: true,
            ..Default::default()
        };
        let e = push();
        let retry = send(&path, &e, &mut host)?;
        assert_eq!(retry.status, 503);
        assert!(ledger.delivery_outcome(&e.delivery.id)?.is_none());
        assert!(ledger.queued_builds()?.is_empty());
        assert_eq!((host.reads, host.wakes), (0, 0));
        assert_eq!(
            ledger.owned_apps()?[0].github_repo_id,
            pinned.then_some(4242)
        );
        host.unpublished = false;
        let first = send(&path, &e, &mut host)?;
        assert!(first.wake);
        host.unpublished = true;
        assert_eq!(send(&path, &e, &mut host)?.body, first.body);
        assert_eq!(host.wakes, 1);
        assert_eq!(ledger.queued_builds()?.len(), 1);
    }
    Ok(())
}

#[test]
fn forged_link_and_stale_selection_do_not_queue() -> Result<()> {
    for race in [false, true] {
        let (_dir, path, _store) = setup("mismatch")?;
        let mut host = Fake {
            listed: if race { 4242 } else { 99 },
            race: race.then(|| path.clone()),
            ..Default::default()
        };
        let e = push();
        host.broken = true;
        assert_eq!(send(&path, &e, &mut host)?.status, 503);
        host.broken = false;
        let result = send(&path, &e, &mut host);
        let ledger = Ledger::open_owned(&path, rust("deploy"))?;
        if race {
            assert!(result.is_err());
            assert!(ledger.delivery_outcome(&e.delivery.id)?.is_none());
            assert!(!send(&path, &e, &mut host)?.wake);
        } else {
            assert!(!result?.wake)
        }
        assert_eq!(ledger.owned_apps()?[0].github_repo_id, Some(99));
        assert!(ledger.queued_builds()?.is_empty());
        assert_eq!(host.wakes, 0);
    }
    Ok(())
}

#[test]
fn job_and_journal_roll_back_with_delivery_and_obey_both_owners() -> Result<()> {
    for (id, login) in [(88, "trusted"), (77, "owner")] {
        let (_dir, path, mut store) = setup("jobs")?;
        let mut host = Fake::default();
        interrupt(&path)?;
        assert!(send(&path, &job(id), &mut host).is_err());
        assert!(store.game_images(GameTable::RunnerJobs)?.is_empty());
        assert_eq!(host.runners, 0);
        open(&path)?.execute_batch("DROP TRIGGER interrupt")?;
        for _ in 0..2 {
            assert_eq!(send(&path, &job(id), &mut host)?.outcome, "job:queued")
        }
        assert_eq!(host.runners, 1);
        assert_eq!(store.game_journal(0, 10)?.len(), 1);
        let v: Value = serde_json::from_str(&store.game_images(GameTable::RunnerJobs)?[0])?;
        assert_eq!(v["repo"], format!("{login}/widget"));
        store.pause(rust("machines"))?;
        let mut e = job(id);
        e.delivery.id.replace_range(35.., "2");
        assert!(send(&path, &e, &mut host).is_err());
        assert!(Ledger::open_owned(&path, rust("deploy"))?
            .delivery_outcome(&e.delivery.id)?
            .is_none());
    }
    Ok(())
}

#[test]
fn discard_restores_manifest_and_draft_atomically_and_checks_ownership() -> Result<()> {
    use crate::desired::{export_with_policy, PublicClientSettings};
    use daedalus_store::draft::{self, Owner};
    let (_dir, path, mut store) = setup("discard")?;
    let mut ledger = Ledger::open_owned(&path, rust("deploy"))?;
    let (_, generation) = store.draft_begin(Owner::Store)?;
    let document = Some(br#"{"schemaVersion":1}"#.as_slice());
    let revision =
        store.draft_import(generation, document, &draft::digest(document), "operator")?;
    let policy = PublicClientSettings::default();
    let snapshot =
        |db: &Ledger| export_with_policy(&db.owned_apps()?, &policy).map_err(anyhow::Error::msg);
    let before = snapshot(&ledger)?;
    let applied: crate::apps::ManifestEntry = serde_json::from_value(json!({
        "name":"widget","managedInNix":false,"stage":"live","postgres":false,"litellm":false,"prometheus":false,
        "auth":{"mode":"none","allowedGroups":[]},"presentation":{"description":"restored"},
        "env":[{"key":"APP_COLOR","value":"blue","note":null}]
    }))?;
    let entries = [(&applied, vec![])];
    assert!(ledger
        .discard_owned(b"stale", &entries, &policy, Some(revision), 1)
        .is_err());
    assert!(ledger
        .discard_owned(
            &before,
            &[(&applied, vec!["APP_COLOR".into()])],
            &policy,
            Some(revision),
            1
        )
        .is_err());
    assert_eq!(store.draft_read()?.revision, revision);
    assert_eq!(snapshot(&ledger)?, before);
    open(&path)?.execute_batch("CREATE TRIGGER discard_interrupt BEFORE UPDATE ON site_draft BEGIN SELECT RAISE(ABORT,'simulated'); END;")?;
    assert!(ledger
        .discard_owned(&before, &entries, &policy, Some(revision), 1)
        .is_err());
    assert_eq!(snapshot(&ledger)?, before);
    open(&path)?.execute_batch("DROP TRIGGER discard_interrupt")?;
    store.draft_write(revision, document, "other")?;
    assert!(!ledger.discard_owned(&before, &entries, &policy, Some(revision), 1)?);
    let after = snapshot(&ledger)?;
    assert_ne!(after, before);
    assert_eq!(ledger.owned_apps()?[0].description, "restored");
    let current = store.draft_read()?;
    assert!(current.document.is_some());
    assert!(ledger.discard_owned(&after, &[], &policy, Some(current.revision), 1)?);
    assert!(store.draft_read()?.document.is_none());
    store.pause(rust("deploy"))?;
    assert!(ledger.discard_owned(&after, &[], &policy, None, 1).is_err());
    Ok(())
}

/// build.now's row, read back the way getBuild, builds.get and the build
/// page read it: found by a UUID id, "No such build." for a 16-hex one (the
/// shape build.now minted until 6.8.4).
#[test]
fn a_build_now_row_is_found_by_get_build_only_under_a_uuid_id() -> Result<()> {
    use crate::actions::{build_now, ActionApp, Github};
    use crate::ojson::OJson;
    struct Gh;
    impl Github for Gh {
        fn link(&mut self, _: &ActionApp) -> std::result::Result<i64, String> {
            Ok(4242)
        }
        fn repo_by_id(&mut self, _: i64) -> std::result::Result<(String, String), String> {
            Ok(("owner/widget".into(), "main".into()))
        }
        fn tip(&mut self, _: &str, _: &str) -> std::result::Result<Option<String>, String> {
            Ok(Some("c".repeat(40)))
        }
    }
    let app = ActionApp {
        id: "a1".into(),
        name: "widget".into(),
        managed_in_nix: false,
        source_mode: "registry".into(),
        build_on_box: true,
        build_publish: "live".into(),
        build_strategy: "auto".into(),
    };
    for (name, minted, found) in [
        ("now-uuid", "b0000000-0000-4000-8000-0000000000aa", true),
        ("now-hex", "d6eb7a0e598bed84", false),
    ] {
        let (_dir, path, _store) = setup(name)?;
        let mut ledger = Ledger::open_owned(&path, rust("deploy"))?;
        ledger.pin_repository("a1", 4242)?;
        let queued = build_now(
            &mut ledger,
            &mut Gh,
            Some(&app),
            "widget",
            "owner",
            None,
            1_800_000_000_000,
            &mut || minted.into(),
        )?
        .map_err(anyhow::Error::msg)?;
        ensure!(queued.id == minted && !queued.existing, "not queued");
        let copy = Ledger::owned_snapshot(&path, rust("deploy"))?;
        let record = copy.build_record(&queued.id)?;
        ensure!(
            (record != OJson::Null) == found,
            "{name}: getBuild found={}",
            record != OJson::Null
        );
    }
    Ok(())
}
