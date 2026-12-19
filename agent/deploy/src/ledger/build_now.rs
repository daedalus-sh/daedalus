//! No reservation spans GitHub. A simultaneous request can win during the
//! lookup, so repeat the replay check under the same lock as the insertion.
use super::*;
use crate::actions::{ActionApp, BuildNow};

type Answer = std::result::Result<BuildNow, String>;

fn intent(app: &ActionApp) -> String {
    serde_json::json!({"app":app.name,"id":app.id}).to_string()
}

fn replay(db: &Connection, key: Option<&RequestKey>, app: &ActionApp) -> Result<Option<Answer>> {
    let Some(k) = key else { return Ok(None) };
    let seen:Option<(String,Option<String>)>=db.query_row(
        "SELECT intent,outcome FROM deploy_requests WHERE principal=? AND operation=? AND target=? AND key=?",
        params![k.principal,k.operation,k.target,k.key], |r|Ok((r.get(0)?,r.get(1)?))
    ).optional()?;
    Ok(seen.map(|(stored, outcome)| {
        if stored != intent(app) {
            return Err("This request key was used for another request.".into());
        }
        outcome
            .and_then(|s| serde_json::from_str(&s).ok())
            .ok_or_else(|| "The previous build request needs reconciliation.".into())
    }))
}

impl Ledger {
    pub(crate) fn replay_build_now(
        &self,
        key: Option<&RequestKey>,
        app: &ActionApp,
    ) -> Result<Option<Answer>> {
        replay(&self.db, key, app)
    }
    pub(crate) fn finish_build_now(
        &mut self,
        key: Option<&RequestKey>,
        app: &ActionApp,
        repo_id: i64,
        build: EnqueueIntent,
        now: i64,
        mint: &mut dyn FnMut() -> String,
    ) -> Result<Answer> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(answer) = replay(&tx, key, app)? {
            return Ok(answer);
        }
        // Only a standalone comparison ledger has no controller app source.
        if tx.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))? != 0 {
            let fresh = Self::owned_apps_in(&tx).map_err(|_| rusqlite::Error::InvalidQuery)?;
            if !fresh.iter().any(|a| {
                a.id == app.id
                    && a.name == app.name
                    && a.github_repo_id == Some(repo_id)
                    && a.managed_in_nix == app.managed_in_nix
                    && a.source_mode == app.source_mode
                    && a.build_on_box == app.build_on_box
                    && a.build_strategy == app.build_strategy
                    && a.build_publish == app.build_publish
            }) {
                return Ok(Err("The app changed. Try again.".into()));
            }
        }
        let open = one(
            &tx,
            &format!(
                "WHERE app_id=? AND sha=? AND (state IN {ACTIVE} OR state='queued')
            ORDER BY (state='queued'),created_at,id LIMIT 1"
            ),
            params![app.id, build.sha],
        )?;
        let answer = match open {
            Some(b) => BuildNow {
                id: b.id,
                sha: b.sha,
                existing: true,
            },
            None => {
                let q = supersede_then_insert(
                    &tx,
                    &NewBuild {
                        id: mint(),
                        intent: build,
                    },
                    now,
                )?;
                BuildNow {
                    id: q.row.id,
                    sha: q.row.sha,
                    existing: q.already_queued,
                }
            }
        };
        if let Some(k) = key {
            tx.execute("INSERT INTO deploy_requests(principal,operation,target,key,intent,outcome,at) VALUES(?,?,?,?,?,?,?)",
                params![k.principal,k.operation,k.target,k.key,intent(app),serde_json::to_string(&answer).expect("build result"),now])?;
        }
        tx.commit()?;
        Ok(Ok(answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{build_now, Github};
    struct Gh(bool);
    impl Github for Gh {
        fn link(&mut self, _: &ActionApp) -> std::result::Result<i64, String> {
            Ok(1)
        }
        fn repo_by_id(&mut self, _: i64) -> std::result::Result<(String, String), String> {
            Ok(("owner/demo".into(), "main".into()))
        }
        fn tip(&mut self, _: &str, _: &str) -> std::result::Result<Option<String>, String> {
            Ok(self.0.then(|| "a".repeat(40)))
        }
    }
    #[test]
    fn no_partial_receipt_or_queue_entry_on_failure() -> Result<()> {
        let mut l = Ledger::in_memory()?;
        let key = RequestKey {
            principal: "owner".into(),
            operation: "build.now".into(),
            target: "demo".into(),
            key: "one".into(),
        };
        let mut app = ActionApp {
            id: "app1".into(),
            name: "demo".into(),
            managed_in_nix: false,
            source_mode: "registry".into(),
            build_on_box: true,
            build_publish: "live".into(),
            build_strategy: "auto".into(),
        };
        let call = |l: &mut Ledger, ok| {
            build_now(
                l,
                &mut Gh(ok),
                Some(&app),
                "demo",
                "owner",
                Some(&key),
                123,
                &mut || "build".into(),
            )
        };
        assert!(call(&mut l, false)?.is_err());
        assert!(l.replay_build_now(Some(&key), &app)?.is_none());
        l.db.execute_batch("CREATE TEMP TRIGGER interrupt BEFORE INSERT ON deploy_requests BEGIN SELECT RAISE(ABORT,'test'); END;")?;
        assert!(call(&mut l, true).is_err());
        assert!(l.live_builds()?.is_empty());
        assert!(l.replay_build_now(Some(&key), &app)?.is_none());
        l.db.execute_batch("DROP TRIGGER interrupt")?;
        let first = call(&mut l, true)?.unwrap();
        assert_eq!(call(&mut l, false)?.unwrap(), first);
        app.id = "replacement".into();
        assert!(l.replay_build_now(Some(&key), &app)?.unwrap().is_err());
        Ok(())
    }
}
