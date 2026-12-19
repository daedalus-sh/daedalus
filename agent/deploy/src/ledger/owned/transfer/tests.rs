use super::*;
use crate::{
    ledger::DeliveryRecord,
    mirror::{self, Next, Snapshot, Source},
};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdout, Command, Stdio},
};

#[derive(PartialEq)]
enum Cut {
    BeforeCommit,
    AfterCommit,
    None,
}
struct Pg(Child, BufReader<ChildStdout>, Cut);
impl Pg {
    fn start(cut: Cut) -> Self {
        let socket = std::env::var("DAEDALUS_TEST_PG_SOCKET").unwrap();
        assert!(socket.starts_with("/tmp/") && Path::new(&socket).join("db/PG_VERSION").is_file());
        let mut p = Command::new(std::env::var_os("DAEDALUS_TEST_PSQL").unwrap())
            .args([
                "-qXAtw",
                "-h",
                &socket,
                "-U",
                "tester",
                "-d",
                "postgres",
                "-v",
                "ON_ERROR_STOP=1",
            ])
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let out = BufReader::new(p.stdout.take().unwrap());
        Self(p, out, cut)
    }
}
impl Drop for Pg {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Session for Pg {
    fn send(&mut self, cmd: &str) -> Result<()> {
        if self.2 == Cut::BeforeCommit && cmd.starts_with("COMMIT;") {
            anyhow::bail!("simulated disconnect")
        }
        writeln!(self.0.stdin.as_mut().unwrap(), "{cmd}")?;
        Ok(())
    }
    fn line(&mut self) -> Result<String> {
        let mut buf = String::new();
        ensure!(self.1.read_line(&mut buf)? > 0, "psql closed");
        if self.2 == Cut::AfterCommit && buf == "done\n" {
            anyhow::bail!("lost acknowledgement")
        }
        Ok(buf.trim_end().to_owned())
    }
}
struct CopyAt(Checkpoint, Rows);
impl Source for CopyAt {
    fn next(&mut self, _: Checkpoint) -> mirror::Result<Next> {
        Ok(Next::Gap(self.0))
    }
    fn snapshot(&mut self, sink: &mut Snapshot<'_>) -> mirror::Result<()> {
        sink.begin(
            self.0,
            self.1.iter().map(Vec::len).sum(),
            self.1.iter().flatten().map(String::len).sum(),
        )?;
        let mut i = 0;
        for (t, rs) in Table::ALL.into_iter().zip(&self.1) {
            for r in rs {
                sink.push(i, t, r)?;
                i += 1;
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "private disposable PostgreSQL with deploy capture and gate"]
fn handoff_pg() -> Result<()> {
    let path = Path::new(&std::env::var("DAEDALUS_TEST_PG_SOCKET")?).join("controller.sqlite");
    let from = Fence {
        family: FAMILY,
        epoch: "disposable",
        executor: Executor::Legacy,
        generation: 1,
    };
    let mut store = Store::open(&path)?;
    store.enroll_family(from)?;

    let pg = || Pg::start(Cut::None);
    let mut setup = pg();
    setup.send("SET TIME ZONE 'UTC'; SET ROLE daedalus_deploy_transfer;")?;
    let (at, rows) = postgres::read(&mut setup)?;
    ensure!(rows.iter().all(|r| r.len() == 1), "fixture incomplete");
    let apps = projection::registry(&rows[0], &rows[1], &rows[2])?;
    let file = crate::desired::export(&apps).map_err(anyhow::Error::msg)?;
    let host = Stopped {
        head: "synthetic",
        file: &file,
        policy: &PublicClientSettings::default(),
        registry_writes_stopped: true,
        scheduler_stopped: true,
        webhook_stopped: true,
        exporters_stopped: true,
        build_running: Some(false),
        deploy_running: Some(false),
        register_running: Some(false),
        apply_running: Some(false),
    };
    assert!(pause(
        pg(),
        &path,
        from,
        Stopped {
            deploy_running: None,
            ..host
        }
    )
    .is_err());
    assert!(pause(Pg::start(Cut::AfterCommit), &path, from, host).is_err());
    assert_eq!(state(&open(&path)?, from)?, Some((false, None)));
    open(&path)?.execute_batch(
        "CREATE TABLE apply_operations(state TEXT);
         INSERT INTO apply_operations VALUES('intent');",
    )?;
    assert!(pause(pg(), &path, from, host).is_err());
    open(&path)?.execute_batch("UPDATE apply_operations SET state='started'")?;
    assert!(pause(pg(), &path, from, host).is_err());
    open(&path)?.execute_batch("DELETE FROM apply_operations")?;
    pause(pg(), &path, from, host)?;
    pause(pg(), &path, from, host)?;
    let mut mirror = Mirror::open(&path)?;
    let mut bad = rows.clone();
    bad[5].clear();
    mirror.follow(&mut CopyAt(
        Checkpoint {
            epoch: [21; 16],
            ..at
        },
        bad,
    ))?;
    assert!(run(pg(), &path, from, host, Step::Stage).is_err());
    // A preceding Rust generation retained two receipts. Only the
    // delivery that still exists in PostgreSQL can be replayed.
    open(&path)?.execute_batch(
        "INSERT INTO deploy_delivery_receipts VALUES
        ('old',zeroblob(32),'retained'),('expired',zeroblob(32),'stale')",
    )?;
    mirror.follow(&mut CopyAt(at, rows))?;
    assert!(run(
        pg(),
        &path,
        from,
        Stopped {
            apply_running: None,
            ..host
        },
        Step::Stage
    )
    .is_err());
    assert_eq!(
        run(Pg::start(Cut::BeforeCommit), &path, from, host, Step::Stage)
            .unwrap_err()
            .to_string(),
        "simulated disconnect"
    );
    ensure!(state(&open(&path)?, other(from)?)?.is_some(), "not staged");
    assert!(run(
        pg(),
        &path,
        from,
        Stopped {
            head: "edited",
            ..host
        },
        Step::Stage
    )
    .is_err());
    let rust = run(pg(), &path, from, host, Step::Stage)?;
    assert!(Ledger::open_owned(&path, rust).is_err());
    assert_eq!(
        run(Pg::start(Cut::AfterCommit), &path, from, host, Step::Resume)
            .unwrap_err()
            .to_string(),
        "lost acknowledgement"
    );
    assert!(Ledger::open_owned(&path, rust).is_err());
    run(pg(), &path, from, host, Step::Resume)?;
    let mut writer = Ledger::open_owned(&path, rust)?;
    assert!(Ledger::open(open(&path)?).is_err());
    let b = writer.builds_since(0, 10)?.pop().context("build absent")?;
    writer.mark_reported(&b.id, None, None, Some(true))?;
    writer.record_delivery(
        &DeliveryRecord {
            id: "new".into(),
            event: "ping".into(),
            action: None,
            outcome: "ok".into(),
            edge: None,
        },
        None,
        1_000_000_123,
    )?;

    let facts = crate::ledger::owned::source::Publishing {
        base_domain: "example.test",
        taken_hostnames: &["taken.example.test".to_owned()],
        manifest_names: &["managed".to_owned()],
        reserved_labels: &std::collections::BTreeMap::from([(
            "hooks".to_owned(),
            "reserved".to_owned(),
        )]),
        secret_keys: &["SEALED_FIELD".to_owned()],
        policy: host.policy,
    };
    let now = 1_700_000_000_456;
    let first = writer.owned_apps()?.remove(0);
    let first_id = first.id.clone();
    assert!(writer.pin_repository(&first_id, 1234)?);
    assert!(!writer.pin_repository(&first_id, 5678)?);
    writer.set_owned_build_settings(
        &json!({"app":"aurora","buildPublish":"candidate","buildOnBox":true}),
        facts.policy,
    )?;
    let pinned = writer.owned_apps()?.remove(0);
    ensure!(
        pinned.github_repo_id == Some(1234) && pinned.updated_at == first.updated_at,
        "pin or build changed timestamp"
    );
    let patch = |v: Value| serde_json::from_value::<crate::registry::Ordered>(v).unwrap();
    for bad in [
        json!({"hostname":"taken.example.test"}),
        json!({"hostname":"hooks.example.test"}),
        json!({"env":[{"key":"SEALED_FIELD","value":"test"}]}),
        json!({"env":[{"key":"TEST_API_KEY","value":"test"}]}),
        json!({"managedInNix":true}),
        json!({"limitPids":2147483648_i64}),
    ] {
        assert!(writer
            .save_owned_app("aurora", &patch(bad), &facts, now)
            .is_err());
    }
    ensure!(
        writer.owned_apps()?[0] == pinned,
        "invalid patch changed source"
    );
    let change = patch(
        json!({"description":"edited","hostname":" Demo.Example.Test ","limitCpus":1.25,
        "env":[{"key":"FIRST_VAR","value":"one","note":"test"},{"key":"SECOND_VAR","value":"two"}],
        "tasks":[{"id":"rotate","schedule":"*-*-* 03:13:00","command":["tool","once"],"timeoutSec":125}]}),
    );
    // Replace the pause fixture with the complete Store schema.
    open(&path)?.execute_batch("DROP TABLE apply_operations")?;
    let operation = "1111111111111111";
    store.apply_op_intent(operation, &[9; 32], "aaaa", "tester")?;
    assert!(writer
        .save_owned_app("aurora", &change, &facts, now)
        .is_err());
    store.apply_op_started(operation, "2222222222222222")?;
    assert!(writer.delete_owned_app("aurora").is_err());
    store.apply_op_settle(operation, daedalus_store::apply_ops::State::Failed, None)?;
    writer.db.execute_batch("CREATE TEMP TRIGGER reject_task BEFORE INSERT ON deploy_source WHEN NEW.name='app_tasks' BEGIN SELECT RAISE(ABORT,'simulated task failure'); END;")?;
    assert!(writer
        .save_owned_app("aurora", &change, &facts, now)
        .is_err());
    writer.db.execute_batch("DROP TRIGGER reject_task")?;
    ensure!(
        writer.owned_apps()?[0] == pinned,
        "failed task write changed apps or env"
    );
    writer.save_owned_app("aurora", &change, &facts, now)?;
    let next = writer.owned_apps()?.remove(0);
    ensure!(
        next.hostname.as_deref() == Some("demo.example.test")
            && next.env_vars.len() == 2
            && next.tasks.len() == 1
            && next.updated_at == crate::builds::iso(now),
        "incorrect app write"
    );
    let mut input = crate::registry::NewApp {
        name: " Orbit ".into(),
        stage: "lab".into(),
        description: " fresh ".into(),
        postgres: false,
        object_storage: true,
        litellm: false,
        prometheus: false,
        image: None,
        hostname: None,
    };
    let create = writer.create_owned_app(&input, &facts, now)?;
    ensure!(create == "orbit", "create normalization");
    let new = writer.owned_apps()?.remove(1);
    ensure!(
        new.awaiting_image
            && new.build_on_box
            && new.auth_mode == "native"
            && new.auth_health_path.as_deref() == Some("/api/healthz"),
        "missing creation defaults"
    );
    assert!(writer.mark_first_image(&new)?);
    assert!(!writer.mark_first_image(&new)?);
    input.name = "temporary".into();
    writer.create_owned_app(&input, &facts, now)?;
    writer.delete_owned_app("temporary")?;
    let restored: crate::apps::ManifestEntry = serde_json::from_value(json!({
      "name":"orbit","managedInNix":false,"stage":"live","postgres":false,"litellm":true,"prometheus":false,
      "auth":{"mode":"native","allowedGroups":["member"]},"presentation":{"description":"restored"},
      "notes":{"one":"sample"},"env":[{"key":"APP_COLOR","value":"blue","note":null}]
    }))?;
    writer.revert_owned_app(&restored, &facts, now + 1)?;
    let sweep = json!({"at":"2025-01-01T00:00:00.000Z","pinned":[],"enqueued":[],"skipped":null});
    writer.write_owned_setting("builds.lastSweep", Some(&sweep), now)?;
    writer.write_owned_setting("builds.reportFailures", Some(&json!({})), now)?;
    writer.write_owned_setting("builds.reportFailures", None, now)?;
    ensure!(
        writer.owned_setting("builds.reportFailures")?.is_none(),
        "forgotten setting still present"
    );
    assert!(writer.write_owned_setting("other", None, now).is_err());
    assert!(writer
        .write_owned_setting("builds.lastSweep", Some(&Value::Null), now)
        .is_err());
    let creation = json!({"stateHash":"a".repeat(64),"actor":"tester","ownerId":1,"expiresAt":now,"replace":false});
    writer.write_owned_setting("github.app.creation", Some(&creation), now)?;
    assert!(writer
        .write_owned_setting(
            "github.app.creation",
            Some(&json!({"state":"unhashed"})),
            now
        )
        .is_err());
    assert!(writer
        .write_owned_setting(
            "github.app.pendingApply",
            Some(&json!({"ciphertext":"unsealed"})),
            now
        )
        .is_err());
    drop(writer);
    let mut writer = Ledger::open_owned(&path, rust)?;
    ensure!(
        writer.owned_setting("builds.lastSweep")? == Some(sweep),
        "setting did not survive reopen"
    );
    let saved = writer.owned_apps()?;
    ensure!(
        saved.len() == 2
            && saved[0] == next
            && saved[1].description == "restored"
            && saved[1].build_on_box,
        "reopen changed source"
    );
    let changed_file = crate::desired::export(&saved).map_err(anyhow::Error::msg)?;
    let old_host = host;
    let host = Stopped {
        file: &changed_file,
        head: "edited",
        ..host
    };
    writer
        .db
        .execute("INSERT INTO deploy_dispatch VALUES(1,?,0,NULL)", [&b.id])?;
    let snapshot = Ledger::owned_snapshot(&path, rust)?;
    assert_eq!(snapshot.apps[0].name, "aurora");
    assert_eq!(snapshot.at, at);
    assert_eq!(snapshot.ledger.builds_since(0, 10)?[0].id, b.id);
    let retained: String = writer.db.query_row(
        "SELECT group_concat(id || ':' || answer) FROM deploy_delivery_receipts",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(retained, "old:retained");
    assert!(pause(pg(), &path, rust, host).is_err());
    writer.db.execute("DELETE FROM deploy_dispatch", [])?;
    assert!(pause(pg(), &path, rust, old_host).is_err());
    let mut check = pg();
    check.send("SET ROLE daedalus_deploy_transfer; SELECT NOT paused FROM public.deploy_owner WHERE singleton;")?;
    ensure!(
        check.line()? == "t",
        "a refused reverse drain paused PostgreSQL"
    );
    drop(check);
    pause(pg(), &path, rust, host)?;
    assert!(Ledger::owned_snapshot(&path, rust).is_err());
    assert!(writer.owned_apps().is_err());
    assert!(writer
        .write_owned_setting("builds.lastSweep", None, now)
        .is_err());
    assert!(writer.delete_owned_app("aurora").is_err());
    // Model an unresolved effect discovered independently after pause.
    open(&path)?.execute("INSERT INTO deploy_dispatch VALUES(1,?,0,NULL)", [&b.id])?;
    assert!(writer
        .db
        .execute("DELETE FROM deploy_delivery_receipts", [])
        .is_err());
    assert!(writer
        .db
        .execute("DELETE FROM deploy_dispatch", [])
        .is_err());
    assert_eq!(
        run(pg(), &path, rust, host, Step::Stage)
            .unwrap_err()
            .to_string(),
        "unresolved dispatch"
    );
    // Simulate completed recovery by a separate, privileged test fixture.
    open(&path)?.execute("DELETE FROM deploy_dispatch", [])?;
    assert!(review_reset(pg(), &path, rust, host, None).is_err());
    if std::env::var("DAEDALUS_TEST_CRASH_FEED").as_deref() == Ok("1") {
        // Reboot the disposable cluster without a checkpoint. Logged rows
        // survive but the UNLOGGED feed starts at a different epoch.
        drop(setup);
        let socket = std::env::var("DAEDALUS_TEST_PG_SOCKET")?;
        let dbdir = Path::new(&socket).join("db");
        assert!(socket.starts_with("/tmp/deploy-pg.") && dbdir.join("PG_VERSION").is_file());
        assert!(Command::new("pg_ctl")
            .arg("-D")
            .arg(&dbdir)
            .args(["-m", "immediate", "-w", "stop"])
            .status()?
            .success());
        assert!(Command::new("pg_ctl").arg("-D").arg(&dbdir)
        .arg("-l").arg(Path::new(&socket).join("log"))
        .args(["-o",&format!("-c listen_addresses='' -c unix_socket_directories={socket} -c log_statement=none -c log_min_error_statement=panic -c log_min_messages=panic"),"-w","start"]).status()?.success());
        assert!(Command::new("psql")
            .args([
                "-XqwAt",
                "-h",
                &socket,
                "-U",
                "postgres",
                "-d",
                "postgres",
                "-v",
                "ON_ERROR_STOP=1",
                "-c",
                "SELECT deploy_history.bootstrap()"
            ])
            .status()?
            .success());
        setup = pg();
        setup.send("SET TIME ZONE 'UTC'; SET ROLE daedalus_deploy_transfer;")?;
        let (reset, original_rows) = postgres::read(&mut setup)?;
        assert_ne!(reset.epoch, at.epoch);
        assert_eq!(reset.position, 0);
        assert!(Ledger { db: open(&path)? }.original(at, &original_rows)?);
        assert_eq!(
            run(pg(), &path, rust, host, Step::Stage)
                .unwrap_err()
                .to_string(),
            "PostgreSQL changed while Rust owned deploy"
        );
        // Even with a new feed and both sides paused, a mismatched
        // original digest cannot be approved.
        let db = open(&path)?;
        db.execute("UPDATE deploy_origin SET digest=zeroblob(32)", [])?;
        assert!(review_reset(pg(), &path, rust, host, None).is_err());
        db.execute(
            "UPDATE deploy_origin SET digest=?",
            [history(&original_rows)?],
        )?;
        let proof = review_reset(pg(), &path, rust, host, None)?;
        assert!(review_reset(pg(), &path, from, host, Some(&proof)).is_err());
        assert!(review_reset(pg(), &path, rust, old_host, Some(&proof)).is_err());
        assert!(review_reset(pg(), &path, rust, host, Some("wrong")).is_err());
        assert!(Ledger { db: open(&path)? }.original(at, &original_rows)?);
        review_reset(pg(), &path, rust, host, Some(&proof))?;
        assert!(review_reset(pg(), &path, rust, host, Some(&proof)).is_err());
        assert_eq!(state(&open(&path)?, rust)?, Some((true, None)));
    }
    assert!(run(pg(), &path, rust, old_host, Step::Stage).is_err());
    assert!(writer
        .mark_reported(&b.id, None, None, Some(false))
        .is_err());
    assert_eq!(
        run(Pg::start(Cut::BeforeCommit), &path, rust, host, Step::Stage)
            .unwrap_err()
            .to_string(),
        "simulated disconnect"
    );
    ensure!(
        state(&open(&path)?, other(rust)?)?.is_some(),
        "reverse not staged"
    );
    assert_eq!(
        run(Pg::start(Cut::AfterCommit), &path, rust, host, Step::Stage)
            .unwrap_err()
            .to_string(),
        "lost acknowledgement"
    );
    let legacy = run(pg(), &path, rust, host, Step::Stage)?;
    assert_eq!(legacy.generation, 3);
    run(pg(), &path, rust, host, Step::Resume)?;
    assert!(Ledger::open_owned(&path, rust).is_err());
    assert!(writer
        .mark_reported(&b.id, None, None, Some(false))
        .is_err());
    setup.send("SELECT reported AND created_at='2025-01-01T00:00:00.456789Z' AND phase IS NULL AND (SELECT count(*) FROM public.github_deliveries)=2 FROM public.builds;")?;
    ensure!(setup.line()? == "t", "reverse changed the wrong fields");
    let (_, actual) = postgres::read(&mut setup)?;
    let returned = projection::registry(&actual[0], &actual[1], &actual[2])?;
    ensure!(
        returned == saved,
        "handback did not return exact app projection"
    );
    ensure!(
        crate::desired::export(&returned).map_err(anyhow::Error::msg)? == changed_file,
        "managed file differs on handback"
    );
    ensure!(actual[6].len() == 2, "unexpected deploy settings");
    let settings: Vec<Value> = actual[6]
        .iter()
        .map(|s| serde_json::from_str(s))
        .collect::<Result<_, _>>()?;
    ensure!(
        settings
            .iter()
            .any(|s| s["key"] == "github.app.creation" && s["value"] == creation),
        "creation not transferred"
    );
    let setting = settings
        .iter()
        .find(|s| s["key"] == "builds.lastSweep")
        .context("sweep not transferred")?;
    ensure!(
        setting["key"] == "builds.lastSweep"
            && setting["value"]["at"] == "2025-01-01T00:00:00.000Z",
        "wrong handed-back setting"
    );
    setup.send("SELECT created_at='2025-01-01T00:00:00.123456Z' AND auth_isolated AND auth_allowed_groups=ARRAY['member']::text[] AND notes='{\"retained\":\"yes\"}'::jsonb AND github_repo_id=1234 AND build_publish='candidate' FROM public.apps WHERE name='aurora';")?;
    ensure!(setup.line()? == "t", "legacy-only or unedited field lost");

    Ok(())
}

/// Answers nothing: a refusal must come before the first command is sent.
struct Unreachable;
impl Session for Unreachable {
    fn send(&mut self, _: &str) -> Result<()> {
        anyhow::bail!("sent to PostgreSQL")
    }
    fn line(&mut self) -> Result<String> {
        anyhow::bail!("read from PostgreSQL")
    }
}

#[test]
fn a_non_uuid_build_id_is_refused_before_staging() {
    let mut rows = Rows::default();
    let build = |id: &str| json!({"id":id,"app_id":"a1","state":"succeeded"}).to_string();
    rows[Table::Builds as usize] = vec![
        build("b0000000-0000-4000-8000-000000000001"),
        build("d6eb7a0e598bed84"),
    ];
    let err = postgres::canonical(&mut Unreachable, &rows)
        .unwrap_err()
        .to_string();
    assert_eq!(
        err,
        "1 ledger build id(s) are not UUIDs; PostgreSQL's builds.id cannot take them"
    );
    assert!(!err.contains("d6eb7a0e598bed84"), "no row content: {err}");
    rows[Table::Builds as usize].pop();
    postgres::uuid_builds(&rows).unwrap();
    // A UUID-only ledger goes on to the session, which this one refuses.
    assert_eq!(
        postgres::canonical(&mut Unreachable, &rows)
            .unwrap_err()
            .to_string(),
        "sent to PostgreSQL"
    );
}
