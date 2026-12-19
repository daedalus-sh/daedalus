//! Offline writer handoff. The host unit holds both the rebuild and site locks,
//! with the controller, detached launchers and legacy application stopped.
//! Read observations here, never command-line booleans from the caller.
use super::*;
use daedalus_deploy::{
    desired::PublicClientSettings,
    exporter::FAMILY,
    ledger::owned::transfer::{self, Step, Stopped},
};
use daedalus_store::{
    ownership::{Executor, Fence},
    Store,
};
use std::fs;

fn path(key: &str) -> Result<PathBuf> {
    let value = PathBuf::from(std::env::var_os(key).context("missing handoff path")?);
    ensure!(value.is_absolute(), "absolute handoff path required");
    Ok(value)
}

fn stopped(systemctl: &Path) -> Result<()> {
    check_stopped(|action, writers| {
        let mut cmd = Command::new(systemctl);
        cmd.env_clear()
            .args([action, "--no-legend", "--no-pager", "--plain"]);
        if action == "list-units" {
            cmd.arg("--state=active,activating,deactivating,reloading,refreshing,maintenance");
        }
        let out = cmd.args(writers).output()?;
        Ok(out.status.success() && out.stdout.is_empty() && out.stderr.is_empty())
    })
}

fn check_stopped(mut idle: impl FnMut(&str, &[&str]) -> Result<bool>) -> Result<()> {
    // Use the same unit patterns for running jobs and queued starts.
    // Unrelated observers and the handoff itself may legitimately run.
    let writers = [
        "daedalus-controller.service",
        "podman-app-daedalus.service",
        "podman-daedalus-webhook.service",
        "daedalus-build@*.service",
        "daedalus-build-cancel@*.service",
        "app-*-deploy.service",
        "app-*-deploy.timer",
        "daedalus-secret-set@*.service",
        "daedalus-register@*.service",
        "daedalus-apply@*.service",
        "daedalus-site@*.service",
        "daedalus-root.socket",
        "daedalus-root@*.service",
    ];
    for action in ["list-units", "list-jobs"] {
        ensure!(
            idle(action, &writers)?,
            "deploy services or jobs not confirmed stopped"
        );
    }
    Ok(())
}

fn registry(repo: &Path, git: &Path) -> Result<(String, Vec<u8>)> {
    let read = |args: &[&str]| -> Result<Vec<u8>> {
        let cmd = Command::new(git)
            .env_clear()
            .current_dir(repo)
            .args(args)
            .output()?;
        ensure!(cmd.status.success(), "cannot inspect registry revision");
        Ok(cmd.stdout)
    };
    let head = String::from_utf8(read(&["rev-parse", "--verify", "HEAD"])?)?;
    let head = head.trim();
    ensure!(
        head.len() == 40 && head.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid revision"
    );
    let file = repo.join("site/apps.json");
    ensure!(
        file.symlink_metadata()?.is_file() && file.canonicalize()? == file,
        "invalid registry path"
    );
    let bytes = fs::read(file)?;
    ensure!(
        bytes == read(&["show", &format!("{head}:site/apps.json")])?
            && read(&[
                "diff",
                "--cached",
                "--name-only",
                head,
                "--",
                "site/apps.json"
            ])?
            .is_empty(),
        "uncommitted registry"
    );
    Ok((head.to_owned(), bytes))
}

// The live export wraps its data. Never read an empty policy by silently
// treating an envelope as its payload during forward or reverse handoff.
fn public_policy(bytes: &[u8]) -> Result<PublicClientSettings> {
    let mut doc: serde_json::Value = serde_json::from_slice(bytes)?;
    ensure!(
        doc["daedalusExport"] == 1
            && doc["schemaVersion"] == 1
            && doc["domain"] == "apps"
            && doc["data"].is_object(),
        "invalid apps export"
    );
    match doc["data"].get_mut("publicClientSettings") {
        None => Ok(PublicClientSettings::default()),
        Some(value) => serde_json::from_value(value.take())
            .map_err(|_| anyhow::anyhow!("invalid public client settings")),
    }
}

// The normal follower is stopped with the controller. Advance its existing
// copy through any last admissions. Never seed a missing transfer source,
// silently accept an unequal snapshot, or repair the writer's ledger.
fn catch_up(copy: &mut Mirror, source: &mut impl Source) -> Result<()> {
    ensure!(
        copy.checkpoint()?.is_some(),
        "review a seeded deployment mirror first"
    );
    // The source keeps 256 batches. A larger gap is one verified snapshot.
    for _ in 0..=BURST {
        if matches!(copy.follow(source)?, Progress::Current(_)) {
            ensure!(
                copy.verify(source)?,
                "deployment mirror verification failed"
            );
            return Ok(());
        }
    }
    bail!("deployment history has not settled")
}

fn final_copy(store: &Path, host: Stopped<'_>) -> Result<()> {
    let mut reader = Psql::connect(
        &path("DAEDALUS_DEPLOY_PSQL")?,
        &std::env::var("DAEDALUS_DEPLOY_DSN")?,
        &path("DAEDALUS_DEPLOY_PASSFILE")?,
        false,
    )?;
    let mut copy = Mirror::open(store)?;
    catch_up(&mut copy, &mut reader)?;
    let (at, rows) = copy
        .tables(&[Table::Apps, Table::AppEnvVars, Table::AppTasks])?
        .context("deployment mirror missing")?;
    let apps = projection::registry(&rows[0], &rows[1], &rows[2])?;
    daedalus_deploy::desired::Transfer::preview_with_policy(
        host.head,
        at,
        host.file,
        &apps,
        host.policy,
    )
    .map_err(anyhow::Error::msg)?;
    Ok(())
}

const USAGE: &str = "deploy-handoff enroll|pause|stage|resume|review-reset|confirm-reset-DIGEST|review-activity legacy|rust GENERATION, or reconcile legacy|rust GENERATION KIND TOKEN EVIDENCE";

/// `reconcile` alone also names the reviewed row: its kind, its token and the
/// SHA-256 of the operator's written evidence of the row's actual effect.
fn parse(args: &[String]) -> Result<(&str, &str, &str, Option<[&str; 3]>)> {
    match args {
        [a, s, g] if a != "reconcile" => Ok((a, s, g, None)),
        [a, s, g, kind, token, evidence] if a == "reconcile" => {
            Ok((a, s, g, Some([kind, token, evidence])))
        }
        _ => bail!(USAGE),
    }
}

pub fn run(args: &[String]) -> Result<()> {
    let (action, source, generation, row) = parse(args)?;
    let generation: i64 = generation.parse()?;
    ensure!(generation > 0, "invalid generation");
    let executor = match source {
        "legacy" => Executor::Legacy,
        "rust" => Executor::Rust,
        _ => bail!("invalid source"),
    };
    let epoch = std::env::var("DAEDALUS_DEPLOY_EPOCH")?;
    let from = Fence {
        family: FAMILY,
        epoch: &epoch,
        executor,
        generation,
    };
    // The declarative wrapper acquires these before dropping privileges.
    // Refuse a direct invocation missing either inherited file description.
    use std::os::unix::fs::MetadataExt;
    for (fd, key) in [
        (9, "DAEDALUS_DEPLOY_REBUILD_LOCK"),
        (8, "DAEDALUS_DEPLOY_SITE_LOCK"),
    ] {
        let actual = fs::metadata(format!("/proc/self/fd/{fd}"))?;
        let expected = fs::symlink_metadata(path(key)?)?;
        ensure!(
            expected.is_file()
                && expected.uid() == 0
                && expected.dev() == actual.dev()
                && expected.ino() == actual.ino(),
            "invalid handoff lock"
        );
        let info = fs::read_to_string(format!("/proc/self/fdinfo/{fd}"))?;
        ensure!(
            info.lines().any(|line| line.starts_with("lock:")
                && line.contains("FLOCK")
                && line.contains("WRITE")),
            "handoff lock not held"
        );
    }
    let store = path("DAEDALUS_CONTROLLER_STORE")?;
    ensure!(
        store.symlink_metadata()?.is_file() && store.canonicalize()? == store,
        "controller store required"
    );
    let systemctl = path("DAEDALUS_DEPLOY_SYSTEMCTL")?;
    let repo = path("DAEDALUS_DEPLOY_REPO")?;
    let git = path("DAEDALUS_DEPLOY_GIT")?;
    let (head, file) = registry(&repo, &git)?;
    let mut bytes = Vec::new();
    let export_file = fs::File::open(path("DAEDALUS_CONTROLLER_EXPORT")?.join("apps.json"))?;
    export_file.take((8 << 20) + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 8 << 20, "oversized apps export");
    let policy = public_policy(&bytes)?;
    stopped(&systemctl)?;
    let host = Stopped {
        head: &head,
        file: &file,
        policy: &policy,
        registry_writes_stopped: true,
        scheduler_stopped: true,
        webhook_stopped: true,
        exporters_stopped: true,
        build_running: Some(false),
        deploy_running: Some(false),
        register_running: Some(false),
        apply_running: Some(false),
    };
    if action == "enroll" {
        return Store::open(&store)?.enroll_family(from);
    }
    if executor == Executor::Legacy && matches!(action, "pause" | "stage") {
        final_copy(&store, host)?;
        stopped(&systemctl)?;
    }
    let pg = transfer_session(
        &path("DAEDALUS_DEPLOY_PSQL")?,
        &std::env::var("DAEDALUS_DEPLOY_PG_HOST")?,
        &path("DAEDALUS_DEPLOY_CA")?,
        &path("DAEDALUS_DEPLOY_TRANSFER_PASSFILE")?,
    )?;
    match action {
        "review-reset" => {
            let digest = transfer::review_reset(pg, &store, from, host, None)?;
            println!("Frozen PostgreSQL rows match all seven original tables. New empty feed. Both writers paused. Review digest {digest}");
            Ok(())
        }
        s if s.starts_with("confirm-reset-") => {
            transfer::review_reset(pg, &store, from, host, s.strip_prefix("confirm-reset-"))?;
            Ok(())
        }
        "review-activity" => {
            for row in transfer::activity(pg, from)? {
                println!("{row}");
            }
            Ok(())
        }
        "reconcile" => {
            let [kind, token, evidence] = row.context("missing reviewed row")?;
            transfer::reconcile(pg, from, kind, token, evidence)
        }
        "pause" => transfer::pause(pg, &store, from, host),
        "stage" | "resume" => {
            let step = if action == "stage" {
                Step::Stage
            } else {
                Step::Resume
            };
            transfer::run(pg, &store, from, host, step)?;
            Ok(())
        }
        _ => bail!("invalid deploy handoff action"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_reconcile_names_a_reviewed_row() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(matches!(
            parse(&v(&["pause", "legacy", "1"])),
            Ok(("pause", "legacy", "1", None))
        ));
        assert!(matches!(
            parse(&v(&["reconcile", "legacy", "1", "effect.apply", "t", "e"])),
            Ok(("reconcile", _, _, Some(["effect.apply", "t", "e"])))
        ));
        for bad in [
            &["reconcile", "legacy", "1"][..],
            &["pause", "legacy", "1", "effect.apply", "t", "e"],
            &["review-activity", "legacy"],
        ] {
            assert!(parse(&v(bad)).is_err());
        }
    }

    #[test]
    fn handoff_advances_late_history_but_never_accepts_a_missing_or_unequal_copy() -> Result<()> {
        struct Feed(Checkpoint, bool);
        impl Source for Feed {
            fn next(&mut self, after: Checkpoint) -> mirror::Result<Next> {
                Ok(if self.0 == after {
                    Next::Current(after)
                } else {
                    Next::Gap(self.0)
                })
            }
            fn snapshot(&mut self, sink: &mut Snapshot<'_>) -> mirror::Result<()> {
                let row = r#"{"id":"delivery"}"#;
                if self.1 {
                    sink.begin(self.0, 1, row.len())?;
                    sink.push(0, Table::GithubDeliveries, row)
                } else {
                    sink.begin(self.0, 0, 0)
                }
            }
        }
        let file = std::env::temp_dir().join(format!("deploy-{}.sqlite", crate::util::mint_id()));
        drop(Store::open(&file)?);
        let mut copy = Mirror::open(&file)?;
        let mut feed = Feed(
            Checkpoint {
                epoch: [5; 16],
                position: 1,
            },
            false,
        );
        assert!(catch_up(&mut copy, &mut feed).is_err());
        copy.follow(&mut feed)?;
        feed.0.position += 1;
        feed.1 = true;
        catch_up(&mut copy, &mut feed)?;
        assert_eq!(copy.checkpoint()?, Some(feed.0));
        feed.1 = false;
        assert!(catch_up(&mut copy, &mut feed).is_err());
        drop(copy);
        std::fs::remove_file(file)?;
        Ok(())
    }

    #[test]
    fn handoff_requires_stopped_pollers_and_no_queued_restarts() {
        for busy in ["list-units", "list-jobs"] {
            for unit in [
                "app-*-deploy.timer",
                "app-*-deploy.service",
                "daedalus-secret-set@*.service",
                "daedalus-root.socket",
            ] {
                assert!(check_stopped(|action, patterns| Ok(
                    action != busy || !patterns.contains(&unit)
                ))
                .is_err());
            }
        }
        assert!(check_stopped(|_, _| anyhow::bail!("inventory unavailable")).is_err());
        check_stopped(|_, _| Ok(true)).unwrap();
    }

    #[test]
    fn handoff_uses_only_the_approved_apps_payload() {
        let approved = json!({"maps":{"CLIENT_ID":"fixture"}});
        let mut export = json!({
            "daedalusExport":1,"schemaVersion":1,"domain":"apps",
            "publicClientSettings":{},
            "data":{"publicClientSettings":approved}
        });
        let read = |v: &serde_json::Value| public_policy(&serde_json::to_vec(v).unwrap());
        assert_eq!(
            serde_json::to_value(read(&export).unwrap()).unwrap(),
            approved
        );
        assert!(read(&export["data"]).is_err());
        export["domain"] = json!("machines");
        assert!(read(&export).is_err());
        export["domain"] = json!("apps");
        export["data"]["publicClientSettings"] = json!(false);
        assert!(read(&export).is_err());
    }
}
