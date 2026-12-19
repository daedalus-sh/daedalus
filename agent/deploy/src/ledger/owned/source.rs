//! App records and deploy settings belong to the generation which owns
//! the ledger. Never patch the passive mirror. Keep the PostgreSQL row
//! images as the durable source for reads and reverse reconciliation.
use super::*;
use crate::{apps::App, mirror::SETTINGS_KEYS};
use rusqlite::OptionalExtension;
use serde_json::json;

/// Check even no-ops and reads against this connection's original fence.
/// The temporary triggers installed at open remain the final write check.
fn active(db: &Connection) -> Result<()> {
    ensure!(
        !db.is_autocommit()
            && db.query_row(
                "SELECT EXISTS(SELECT 1 FROM main.owners JOIN temp.holder USING(epoch,generation)
 WHERE family='deploy' AND executor='rust' AND paused=0 AND checkpoint IS NOT NULL)",
                [],
                |r| r.get::<_, bool>(0)
            )?,
        "inactive deploy writer"
    );
    Ok(())
}

/// PostgreSQL JSONB cannot represent NUL in either keys or values.
fn representable(v: &Value) -> bool {
    match v {
        Value::String(s) => !s.contains('\0'),
        Value::Array(a) => a.iter().all(representable),
        Value::Object(o) => o.iter().all(|(k, v)| !k.contains('\0') && representable(v)),
        _ => true,
    }
}

fn valid_setting(key: &str, v: &Value) -> bool {
    use crate::github_app::{self, Key};
    match key {
        "github.app.creation" => github_app::valid_setting(Key::Creation, v),
        "github.app.pendingApply" => github_app::valid_setting(Key::PendingApply, v),
        "builds.lastSweep" => {
            v.as_object().is_some_and(|o| o.len() == 4)
                && v["at"].is_string()
                && ["pinned", "enqueued"].iter().all(|k| {
                    v[*k]
                        .as_array()
                        .is_some_and(|a| a.iter().all(Value::is_string))
                })
                && v.get("skipped")
                    .is_some_and(|s| s.is_null() || s.is_string())
        }
        "builds.reportFailures" => v.as_object().is_some_and(|o| {
            o.len() <= 50
                && o.values().all(|f| {
                    f.as_object().is_some_and(|f| f.len() == 6)
                        && f["step"].is_string()
                        && f["kind"].is_string()
                        && f.get("status")
                            .is_some_and(|s| s.is_null() || s.is_number())
                        && f["attempts"].is_number()
                        && f["at"].is_string()
                        && f["gaveUp"].is_boolean()
                })
        }),
        _ => false,
    }
}

fn timestamp(ms: i64) -> Result<String> {
    ensure!(
        chrono::DateTime::from_timestamp_millis(ms).is_some(),
        "invalid deployment time"
    );
    Ok(crate::builds::iso(ms))
}

impl Ledger {
    /// The webhook uses this inside the very transaction recording its answer.
    pub fn owned_apps_in(db: &Connection) -> Result<Vec<App>> {
        active(db)?;
        let mut stmt = db.prepare("SELECT id,image FROM deploy_source WHERE name=? ORDER BY id")?;
        let mut rows: [Vec<String>; 3] = Default::default();
        for (slot, t) in rows
            .iter_mut()
            .zip([Table::Apps, Table::AppEnvVars, Table::AppTasks])
        {
            let mut cursor = stmt.query([t.name()])?;
            while let Some(row) = cursor.next()? {
                let raw: String = row.get(1)?;
                ensure!(
                    t.key(&serde_json::from_str(&raw)?)? == row.get::<_, String>(0)?,
                    "app identity mismatch"
                );
                slot.push(raw);
            }
        }
        Ok(projection::registry(&rows[0], &rows[1], &rows[2])?)
    }

    pub fn owned_apps(&self) -> Result<Vec<App>> {
        let tx = self.db.unchecked_transaction()?;
        let rows = Self::owned_apps_in(&tx)?;
        tx.commit()?;
        Ok(rows)
    }

    /// The pin is observed state. Never change updated_at or replace a pin,
    /// including one set by another webhook while the repository was read.
    pub fn pin_repository_in(db: &Connection, app_id: &str, repo_id: i64) -> Result<bool> {
        active(db)?;
        ensure!(
            (1..=9_007_199_254_740_991).contains(&repo_id),
            "invalid repository id"
        );
        Ok(db.execute("UPDATE deploy_source SET image=json_set(image,'$.github_repo_id',?)
 WHERE name='apps' AND id=? AND json_extract(image,'$.id')=id AND json_type(image,'$.github_repo_id')='null'",params![repo_id,app_id])?==1)
    }

    pub fn pin_repository(&mut self, app_id: &str, repo_id: i64) -> Result<bool> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let pinned = Self::pin_repository_in(&tx, app_id, repo_id)?;
        tx.commit()?;
        Ok(pinned)
    }

    pub fn owned_setting(&self, key: &str) -> Result<Option<Value>> {
        ensure!(SETTINGS_KEYS.contains(&key), "not a deploy setting");
        let tx = self.db.unchecked_transaction()?;
        active(&tx)?;
        let raw: Option<String> = tx
            .query_row(
                "SELECT image FROM deploy_source WHERE name='settings' AND id=?",
                [key],
                |r| r.get(0),
            )
            .optional()?;
        tx.commit()?;
        raw.map(|r| {
            let mut v: Value = serde_json::from_str(&r)?;
            ensure!(Table::Settings.key(&v)? == key, "setting identity mismatch");
            Ok(v.get_mut("value").context("setting value missing")?.take())
        })
        .transpose()
    }

    /// Only the four captured keys. Absence deletes. A JSON null is not
    /// absence. Callers pass the settings generated by sweep/report/github.
    pub fn write_owned_setting(
        &mut self,
        key: &str,
        value: Option<&Value>,
        now: i64,
    ) -> Result<()> {
        ensure!(SETTINGS_KEYS.contains(&key), "not a deploy setting");
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        active(&tx)?;
        if let Some(v) = value {
            ensure!(
                representable(v) && valid_setting(key, v),
                "invalid deploy setting"
            );
            let raw = json!({"key":key,"value":v,"updated_at":timestamp(now)?}).to_string();
            ensure!(raw.len() <= 8 * 1024 * 1024, "setting too large");
            tx.execute("INSERT INTO deploy_source(name,id,image) VALUES('settings',?,?) ON CONFLICT(name,id) DO UPDATE SET image=excluded.image",params![key,raw])?;
        } else {
            tx.execute(
                "DELETE FROM deploy_source WHERE name='settings' AND id=?",
                [key],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

mod apps;
mod setup;
pub use apps::{Publishing, SaveRefusal};
