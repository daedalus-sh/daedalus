//! The jobs a home needs once, each done by one computer. A computer says
//! which ones it does (config.toml's `holds`); the one that keeps the
//! settings tells every other where each lives (link/wire.rs `Welcome`), and
//! each remembers it. One computer alone does all five.

use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Job {
    /// The settings, their history, the list of computers and the pages.
    Settings,
    /// People and how they sign in.
    SignIn,
    /// The Postgres its apps use.
    Database,
    /// The way in from the internet, and its addresses.
    Door,
    /// Building apps, and the images.
    Builds,
    /// A newer computer's word.
    #[serde(other)]
    Unknown,
}

impl Job {
    pub const ALL: [Job; 5] = [
        Job::Settings,
        Job::SignIn,
        Job::Database,
        Job::Door,
        Job::Builds,
    ];
}

/// Where one job lives: the computer and its key.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobHome {
    pub job: Job,
    /// The computer's id (identity.rs `node_id`) and its name.
    pub node_id: String,
    pub name: String,
    /// Its key's fingerprint.
    pub key: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_reads_as_a_word_and_a_newer_one_stops_nothing() {
        assert_eq!(
            serde_json::to_string(&Job::ALL).unwrap(),
            r#"["settings","sign-in","database","door","builds"]"#
        );
        let read: Vec<Job> = serde_json::from_str(r#"["door","weather"]"#).unwrap();
        assert_eq!(read, [Job::Door, Job::Unknown]);
    }
}
