//! The rows the machines' owner keeps beside the registry: the seven game
//! tables, the two runner tables and the one allowlisted setting. Each is a
//! whole row image by its table's key. The controller is their only writer
//! (own.rs) and the store their only copy; read.rs is the handlers' read.
use super::*;
mod own;
pub mod read;
use rusqlite::params;
use serde_json::Value;
const CAP: usize = 64 * 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    LeagueLatest,
    LeagueGames,
    LeagueFrames,
    AoeClients,
    AoeGames,
    AoeOps,
    AoeNames,
    Settings,
    RunnerJobs,
    Runners,
}
/// The `settings` rows the store holds: an allowlist. `providers.box` is
/// the box's own provider policy; any other key is refused.
pub const SETTINGS: &[&str] = &["providers.box"];
impl Table {
    /// The table's name in the store.
    pub fn name(self) -> &'static str {
        self.spec().0
    }
    fn spec(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::LeagueLatest => ("league_latest", &["node_id", "kind", "key"]),
            Self::LeagueGames => ("league_games", &["game_id"]),
            Self::LeagueFrames => ("league_frames", &["game_id", "n"]),
            Self::AoeClients => ("aoe_clients", &["node_id"]),
            Self::AoeGames => ("aoe_games", &["key"]),
            Self::AoeOps => ("aoe_ops", &["key", "first"]),
            Self::AoeNames => ("aoe_names", &["kind", "id"]),
            Self::Settings => ("settings", &["key"]),
            Self::RunnerJobs => ("runner_jobs", &["id"]),
            Self::Runners => ("runners", &["name"]),
        }
    }
    fn key(self, value: &Value) -> Result<String> {
        let mut parts = vec![];
        for &field in self.spec().1 {
            let part = &value[field];
            let valid = match field {
                "game_id" => part.as_i64().is_some(),
                "id" if self == Self::RunnerJobs => part.as_i64().is_some(),
                "key" if self == Self::Settings => {
                    part.as_str().is_some_and(|s| SETTINGS.contains(&s))
                }
                "n" | "first" | "id" => part.as_i64().is_some_and(|n| i32::try_from(n).is_ok()),
                _ => part
                    .as_str()
                    .is_some_and(|s| !s.contains('\0') && s.len() <= 4096),
            };
            ensure!(valid, "invalid history identity");
            parts.push(part);
        }
        Ok(serde_json::to_string(&parts)?)
    }
}
pub struct Change<'a> {
    pub table: Table,
    /// A complete row image, or the old key for a deletion.
    pub json: &'a str,
    pub delete: bool,
}
impl Change<'_> {
    fn identity(&self, remaining: &mut usize) -> Result<(&'static str, String)> {
        ensure!(self.json.len() <= 8 * 1024 * 1024, "history row too large");
        *remaining = remaining
            .checked_sub(self.json.len())
            .ok_or_else(|| anyhow::anyhow!("history batch too large"))?;
        let value: Value =
            serde_json::from_str(self.json).map_err(|_| anyhow::anyhow!("invalid history row"))?;
        Ok((self.table.spec().0, self.table.key(&value)?))
    }
}
/// Create the rows' table where there is none: a fresh host's store has no
/// earlier copy to take them from. An unknown version is refused.
fn ensure_rows(tx: &Connection) -> Result<()> {
    let version: Option<i64> = tx.query_row(
        "SELECT max(version) FROM migrations WHERE area='game_history'",
        [],
        |r| r.get(0),
    )?;
    if version.is_none() {
        tx.execute_batch(
            "CREATE TABLE game_history_rows(
                source TEXT NOT NULL,
                identity TEXT NOT NULL,
                image TEXT NOT NULL,
                PRIMARY KEY(source,identity)
             ) STRICT, WITHOUT ROWID;
             INSERT INTO migrations(area,version) VALUES('game_history',1);",
        )?;
        return Ok(());
    }
    ensure!(version == Some(1), "incompatible history version");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_keys_for_each_table() -> Result<()> {
        use Table::*;
        for (table, json, key) in [
            (
                LeagueLatest,
                r#"{"node_id":"a","kind":"x","key":"a|b"}"#,
                r#"["a","x","a|b"]"#,
            ),
            (
                LeagueGames,
                r#"{"game_id":9223372036854775807}"#,
                "[9223372036854775807]",
            ),
            (
                LeagueFrames,
                r#"{"game_id":9223372036854775807,"n":2}"#,
                "[9223372036854775807,2]",
            ),
            (AoeClients, r#"{"node_id":"a"}"#, r#"["a"]"#),
            (AoeGames, r#"{"key":"a"}"#, r#"["a"]"#),
            (AoeOps, r#"{"key":"a","first":2}"#, r#"["a",2]"#),
            (AoeNames, r#"{"kind":"x","id":2}"#, r#"["x",2]"#),
            (
                Settings,
                r#"{"key":"providers.box"}"#,
                r#"["providers.box"]"#,
            ),
        ] {
            assert_eq!(table.key(&serde_json::from_str(json)?)?, key);
        }
        for v in [
            r#"{"game_id":"1","n":0}"#,
            r#"{"game_id":1,"n":2147483648}"#,
            r#"{"n":0}"#,
        ] {
            assert!(LeagueFrames.key(&serde_json::from_str(v)?).is_err());
        }
        // A settings row the allowlist does not name is never kept.
        for v in [r#"{"key":"github.app"}"#, r#"{"key":null}"#, r#"{}"#] {
            assert!(Settings.key(&serde_json::from_str(v)?).is_err());
        }
        Ok(())
    }
}
