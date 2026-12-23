//! One thing the operating system starts and watches, as it says it now:
//! what `units.rs` reads and "Everything that runs" is made from.

/// Whose manager runs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    System,
    /// The operator's own session.
    User,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// Its whole name, suffix and instance included.
    pub id: String,
    pub scope: Scope,
    pub description: String,
    pub active: Active,
    /// Waiting to be started again after it died.
    pub restarting: bool,
    /// Runs until stopped, where the others end by themselves.
    pub daemon: bool,
    /// Counts as done once it has run (`RemainAfterExit`).
    pub remains: bool,
    /// Something starts it with the machine or with another unit.
    pub wanted: bool,
    /// What starts it: timers, sockets, watched paths.
    pub triggers: Vec<String>,
    /// How its last run failed, in the system's word.
    pub failure: Option<String>,
    pub exit_status: i64,
    /// Restarts by itself since it was last started by hand.
    pub restarts: u64,
    /// Seconds since 1970.
    pub started_at: Option<i64>,
    pub changed_at: Option<i64>,
    pub next_at: Option<i64>,
    pub last_at: Option<i64>,
    /// Written to disk by the system's own setup, not made up at run time.
    pub installed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Active {
    Active,
    /// Starting, stopping or reloading.
    Changing,
    Inactive,
    Failed,
}
