//! The control plane's preferences (wave 6.5.6): the values the app kept in
//! its `settings` table that no rebuild reads, now kept beside the draft.
//!
//! A closed list of keys ([`Key`]), each one JSON value, written whole. An
//! absent row answers `None` and the caller's default stands, the app's own
//! reading of a missing row (lib/repo/settings.ts `readSetting`).
//!
//! Once, when the controller first serves them, the values the app held are
//! carried over ([`Store::carry`]): each key the store was never written
//! under takes the app's value, and a marker records that it was done. No
//! later start asks the app again, and a value written here is never
//! overwritten by one carried.
//!
//! The tables are opt-in, like the draft's: a read on a store that never held
//! a preference installs nothing.
use super::*;
use rusqlite::{params, OptionalExtension};

const VERSION: i64 = 1;
/// The largest value kept: a theme choice is a few hundred bytes.
pub const MAX_VALUE: usize = 16 * 1024;
/// Who a carried value is recorded as written by.
pub const CARRIED_ACTOR: &str = "carried from the app's settings";

/// Every preference, by the key the app's `SETTING_KEYS` named it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// `ui.theme`: the palette and mode the control plane draws with.
    Theme,
    /// `site.commit`: whether an Apply commits what it writes under site/.
    SiteCommit,
}
impl Key {
    pub fn name(self) -> &'static str {
        match self {
            Self::Theme => "ui.theme",
            Self::SiteCommit => "site.commit",
        }
    }
}

fn installed(db: &Connection) -> Result<bool> {
    let v: Option<i64> = db.query_row(
        "SELECT max(version) FROM migrations WHERE area='preferences'",
        [],
        |r| r.get(0),
    )?;
    match v {
        None => Ok(false),
        Some(VERSION) => Ok(true),
        _ => anyhow::bail!("incompatible preferences schema"),
    }
}

fn schema(tx: &Connection) -> Result<()> {
    if installed(tx)? {
        return Ok(());
    }
    tx.execute_batch(
        "CREATE TABLE preferences(
       key TEXT PRIMARY KEY CHECK(key IN('ui.theme','site.commit')),
       value BLOB NOT NULL CHECK(length(value)<=16384),
       actor TEXT NOT NULL,
       updated_at INTEGER NOT NULL DEFAULT(unixepoch())
     ) STRICT;
     CREATE TABLE preferences_carried(
       id INTEGER PRIMARY KEY CHECK(id=1),
       keys INTEGER NOT NULL CHECK(keys>=0),
       at INTEGER NOT NULL DEFAULT(unixepoch())
     ) STRICT;
     INSERT INTO migrations(area,version) VALUES('preferences',1);",
    )?;
    Ok(())
}

fn check_actor(actor: &str) -> Result<()> {
    ensure!(
        !actor.is_empty() && actor.len() <= 200 && !actor.chars().any(char::is_control),
        "invalid actor"
    );
    Ok(())
}
fn encoded(value: &serde_json::Value) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(value)?;
    ensure!(bytes.len() <= MAX_VALUE, "the preference is too large");
    Ok(bytes)
}

impl Store {
    /// The value written under `key`, or `None` when none ever was.
    pub fn preference(&self, key: Key) -> Result<Option<serde_json::Value>> {
        if !installed(&self.0)? {
            return Ok(None);
        }
        let bytes: Option<Vec<u8>> = self
            .0
            .query_row(
                "SELECT value FROM preferences WHERE key=?1",
                params![key.name()],
                |r| r.get(0),
            )
            .optional()?;
        bytes
            .map(|b| {
                serde_json::from_slice(&b)
                    .map_err(|_| anyhow::anyhow!("a stored preference is not JSON"))
            })
            .transpose()
    }

    /// Write `value` under `key`, whole. The caller checked its shape.
    pub fn set_preference(
        &mut self,
        key: Key,
        value: &serde_json::Value,
        actor: &str,
    ) -> Result<()> {
        let bytes = encoded(value)?;
        check_actor(actor)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        schema(&tx)?;
        tx.execute(
            "INSERT INTO preferences(key,value,actor) VALUES(?1,?2,?3)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value, actor=excluded.actor,
               updated_at=unixepoch()",
            params![key.name(), bytes, actor],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Whether the app's values were carried over already.
    pub fn preferences_carried(&self) -> Result<bool> {
        if !installed(&self.0)? {
            return Ok(false);
        }
        Ok(self
            .0
            .query_row("SELECT 1 FROM preferences_carried WHERE id=1", [], |_| {
                Ok(())
            })
            .optional()?
            .is_some())
    }

    /// Carry the app's values over, once: each key never written here takes
    /// the app's value, every other key keeps its own, and the marker is set
    /// in the same transaction. `false` when it had been done already, which
    /// changes nothing. The caller checked each value's shape.
    pub fn carry(&mut self, values: &[(Key, serde_json::Value)]) -> Result<bool> {
        let encoded: Vec<(Key, Vec<u8>)> = values
            .iter()
            .map(|(k, v)| Ok((*k, encoded(v)?)))
            .collect::<Result<_>>()?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        schema(&tx)?;
        let done = tx
            .query_row("SELECT 1 FROM preferences_carried WHERE id=1", [], |_| {
                Ok(())
            })
            .optional()?
            .is_some();
        if done {
            return Ok(false);
        }
        let mut kept = 0_i64;
        for (key, bytes) in &encoded {
            kept += tx.execute(
                "INSERT INTO preferences(key,value,actor) VALUES(?1,?2,?3)
                 ON CONFLICT(key) DO NOTHING",
                params![key.name(), bytes, CARRIED_ACTOR],
            )? as i64;
        }
        tx.execute(
            "INSERT INTO preferences_carried(id,keys) VALUES(1,?1)",
            params![kept],
        )?;
        tx.commit()?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> (std::path::PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!("prefs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let s = Store::open(&dir.join("core.sqlite")).unwrap();
        (dir, s)
    }

    #[test]
    fn absent_until_written_then_whole_and_durable() {
        let (dir, mut s) = store("rw");
        assert_eq!(s.preference(Key::Theme).unwrap(), None);
        assert!(!installed(&s.0).unwrap(), "a read installs nothing");
        assert!(!s.preferences_carried().unwrap());
        let theme = serde_json::json!({"preset": "linear", "mode": "dark"});
        s.set_preference(Key::Theme, &theme, "op").unwrap();
        s.set_preference(Key::SiteCommit, &serde_json::json!(true), "op")
            .unwrap();
        drop(s);
        let s = Store::open(&dir.join("core.sqlite")).unwrap();
        assert_eq!(s.preference(Key::Theme).unwrap(), Some(theme));
        assert_eq!(
            s.preference(Key::SiteCommit).unwrap(),
            Some(serde_json::json!(true))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn oversized_values_and_bad_actors_are_refused() {
        let (dir, mut s) = store("bad");
        let big = serde_json::Value::String("x".repeat(MAX_VALUE + 1));
        assert!(s.set_preference(Key::Theme, &big, "op").is_err());
        assert!(s
            .set_preference(Key::Theme, &serde_json::json!(1), "")
            .is_err());
        assert!(s.carry(&[(Key::Theme, big)]).is_err());
        assert_eq!(s.preference(Key::Theme).unwrap(), None);
        assert!(
            !s.preferences_carried().unwrap(),
            "a refused carry marks nothing"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_app_values_are_carried_once_and_never_over_a_written_one() {
        let (dir, mut s) = store("carry");
        let theme = serde_json::json!({"presetId": "moss", "scheme": "light"});
        s.set_preference(Key::Theme, &theme, "op").unwrap();
        let app_theme = serde_json::json!({"presetId": "cobalt", "scheme": "dark"});
        assert!(s
            .carry(&[
                (Key::Theme, app_theme.clone()),
                (Key::SiteCommit, serde_json::json!(true)),
            ])
            .unwrap());
        assert!(s.preferences_carried().unwrap());
        assert_eq!(s.preference(Key::Theme).unwrap(), Some(theme.clone()));
        assert_eq!(
            s.preference(Key::SiteCommit).unwrap(),
            Some(serde_json::json!(true))
        );
        // A second carry, with other values, changes nothing.
        s.set_preference(Key::SiteCommit, &serde_json::json!(false), "op")
            .unwrap();
        assert!(!s
            .carry(&[(Key::SiteCommit, serde_json::json!(true))])
            .unwrap());
        assert_eq!(
            s.preference(Key::SiteCommit).unwrap(),
            Some(serde_json::json!(false))
        );
        // And it survives a reopen.
        drop(s);
        let s = Store::open(&dir.join("core.sqlite")).unwrap();
        assert!(s.preferences_carried().unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_app_with_no_rows_still_marks_the_carry() {
        let (dir, mut s) = store("empty");
        assert!(s.carry(&[]).unwrap());
        assert!(s.preferences_carried().unwrap());
        assert_eq!(s.preference(Key::SiteCommit).unwrap(), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
