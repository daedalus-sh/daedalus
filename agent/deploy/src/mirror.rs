//! The names the deploy ledger shares with what it replaced: the tables of
//! area 6.8 as Node's PostgreSQL spelled them, the `settings` keys the deploy
//! platform owns, and the checkpoint (epoch and position) the ledger's origin
//! and every owned write are fenced on. The passive follower of 6.8.2 that
//! lived here went in 6.8.6, with the PostgreSQL capture it followed.
use serde_json::Value;

pub type Result<T> = std::result::Result<T, Error>;

/// What went wrong, in words that carry no row content.
#[derive(Debug)]
pub struct Error(String);
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl Error {
    /// A failure of the source (its transport, or what it sent), in words
    /// that carry no row content.
    pub fn source(why: impl Into<String>) -> Self {
        Self(why.into())
    }
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self(format!("store: {e}"))
    }
}
fn fail<T>(why: &str) -> Result<T> {
    Err(Error(why.into()))
}

/// Node's six tables of area 6.8, each keyed by `id` alone, and the deploy
/// platform's rows of `settings`, keyed by `key` (`SETTINGS_KEYS` only).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Table {
    Apps,
    AppEnvVars,
    AppTasks,
    Deployments,
    Builds,
    GithubDeliveries,
    Settings,
}

/// The `settings` keys the deploy platform owns (the 6.8.2 capture took these):
/// the copy refuses any other.
pub const SETTINGS_KEYS: [&str; 4] = [
    "builds.lastSweep",
    "builds.reportFailures",
    "github.app.creation",
    "github.app.pendingApply",
];

impl Table {
    pub const ALL: [Table; 7] = [
        Self::Apps,
        Self::AppEnvVars,
        Self::AppTasks,
        Self::Deployments,
        Self::Builds,
        Self::GithubDeliveries,
        Self::Settings,
    ];
    /// The source table's name, as PostgreSQL and the change stream spell it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Apps => "apps",
            Self::AppEnvVars => "app_env_vars",
            Self::AppTasks => "app_tasks",
            Self::Deployments => "deployments",
            Self::Builds => "builds",
            Self::GithubDeliveries => "github_deliveries",
            Self::Settings => "settings",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }
    /// The row's `id` (a uuid, or GitHub's delivery id), or a deploy
    /// setting's `key`.
    pub(crate) fn key(self, value: &Value) -> Result<String> {
        if self == Self::Settings {
            return match value.get("key").and_then(Value::as_str) {
                Some(key) if SETTINGS_KEYS.contains(&key) => Ok(key.into()),
                _ => fail("a settings row the deploy history does not take"),
            };
        }
        match value.get("id").and_then(Value::as_str) {
            Some(id) if !id.is_empty() && id.len() <= 4096 && !id.contains('\0') => Ok(id.into()),
            _ => fail("invalid deploy history identity"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub epoch: [u8; 16],
    pub position: i64,
}
