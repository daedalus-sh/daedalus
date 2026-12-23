//! What was done here, by time: the applies, the updates and the actions asked
//! for by name, each with who asked and how it ended. Read only.
use crate::history::read::Reader;
use anyhow::Result;
use rusqlite::{params, Connection};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum Did {
    /// Settings applied, and the commit that holds them.
    Applied { commit: Option<String> },
    /// `kind` as `updates::Kind` names it; `outcome` is the worker's status.
    Updated {
        kind: String,
        request: Value,
        outcome: Option<Value>,
    },
    /// A module's own action (a restart) on this unit.
    Acted { unit: String },
}

/// Times in seconds since 1970.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub at: i64,
    pub ended_at: Option<i64>,
    pub actor: String,
    /// The word its own table keeps: empty for an action nobody saw end.
    pub state: String,
    pub did: Did,
}

fn has(db: &Connection, table: &str) -> Result<bool> {
    Ok(db.table_exists(None, table)?)
}

impl Reader {
    /// The newest `limit` of each kind from before `before`, newest first
    /// within a kind. A kind that never happened has no table, and no rows.
    pub fn activity(&mut self, before: i64, limit: u32) -> Result<Vec<Event>> {
        let tx = self.0.transaction()?;
        let mut events = vec![];
        if has(&tx, "apply_operations")? {
            let mut query = tx.prepare(
                "SELECT created_at,settled_at,actor,state,outcome_commit FROM apply_operations
                 WHERE created_at<? ORDER BY created_at DESC,seq DESC LIMIT ?",
            )?;
            let rows = query.query_map(params![before, limit], |r| {
                Ok(Event {
                    at: r.get(0)?,
                    ended_at: r.get(1)?,
                    actor: r.get(2)?,
                    state: r.get(3)?,
                    did: Did::Applied { commit: r.get(4)? },
                })
            })?;
            for row in rows {
                events.push(row?);
            }
        }
        if has(&tx, "update_runs")? {
            // The worker's status says when it began. Without one the row's
            // own last change is all there is.
            let mut query = tx.prepare(
                "SELECT * FROM (SELECT
                   coalesce(unixepoch(json_extract(outcome,'$.startedAt')),updated_at) AS began,
                   iif(state IN('applied','cancelled','restored'),updated_at,NULL),
                   principal,state,kind,request,outcome,id
                 FROM runs JOIN update_runs ON run=id)
                 WHERE began<? ORDER BY began DESC,id DESC LIMIT ?",
            )?;
            let mut rows = query.query(params![before, limit])?;
            while let Some(r) = rows.next()? {
                let outcome: Option<String> = r.get(6)?;
                events.push(Event {
                    at: r.get(0)?,
                    ended_at: r.get(1)?,
                    actor: r.get(2)?,
                    state: r.get(3)?,
                    did: Did::Updated {
                        kind: r.get(4)?,
                        request: serde_json::from_str(r.get_ref(5)?.as_str()?)?,
                        outcome: outcome.map(|o| serde_json::from_str(&o)).transpose()?,
                    },
                });
            }
        }
        if has(&tx, "module_actions_v1")? {
            let mut query = tx.prepare(
                "SELECT started,finished,actor,coalesce(outcome,''),unit FROM module_actions_v1
                 WHERE started<? ORDER BY started DESC,id DESC LIMIT ?",
            )?;
            let rows = query.query_map(params![before, limit], |r| {
                Ok(Event {
                    at: r.get(0)?,
                    ended_at: r.get(1)?,
                    actor: r.get(2)?,
                    state: r.get(3)?,
                    did: Did::Acted { unit: r.get(4)? },
                })
            })?;
            for row in rows {
                events.push(row?);
            }
        }
        tx.commit()?;
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{apply_ops::State, ownership::updates::Kind, ownership::*, Store};
    use serde_json::json;

    #[test]
    fn each_kind_says_who_when_and_how_and_an_empty_store_says_nothing() {
        let dir = std::env::temp_dir().join(format!("activity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("store.db");
        let mut s = Store::open(&file).unwrap();
        let far = i64::MAX;
        assert_eq!(
            Reader::open(&file).unwrap().activity(far, 9).unwrap(),
            vec![]
        );

        let id = "0123456789abcdef";
        s.apply_op_intent(id, &[1; 32], "base", "ana").unwrap();
        s.apply_op_settle(id, State::Committed, Some("abc1234"))
            .unwrap();
        s.claim_module_action("node:phone", "r", "web.service", &[1; 32], true)
            .unwrap();
        s.begin_updates().unwrap();
        let request = json!({"targets": [{"container": "web"}]});
        let Ok((Admission::New(run), _)) = s.admit_update(
            "mcp:helper",
            "k",
            "image-update",
            Kind::Image,
            &request,
            false,
            true,
        ) else {
            panic!("not admitted")
        };
        s.begin_update(run, "life", "unit", true).unwrap();
        let outcome = json!({"startedAt": "2026-01-02T03:04:05.678Z", "state": "done"});
        s.finish_update(run, "unit", Observation::Applied, &outcome, true, "x")
            .unwrap();

        let mut reader = Reader::open(&file).unwrap();
        let events = reader.activity(far, 9).unwrap();
        let [applied, updated, acted] = &events[..] else {
            panic!("{events:?}")
        };
        assert_eq!((&*applied.actor, &*applied.state), ("ana", "committed"));
        assert!(applied.ended_at.is_some());
        assert_eq!(
            applied.did,
            Did::Applied {
                commit: Some("abc1234".into())
            }
        );
        assert_eq!(updated.at, 1_767_323_045);
        assert_eq!(
            updated.did,
            Did::Updated {
                kind: "image".into(),
                request,
                outcome: Some(outcome)
            }
        );
        assert_eq!((&*acted.actor, &*acted.state), ("node:phone", ""));
        assert_eq!(acted.ended_at, None);
        // Older than the update's own start: nothing.
        assert_eq!(reader.activity(1_767_323_045, 9).unwrap(), vec![]);
        // Windows deletes no open file.
        drop((reader, s));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
