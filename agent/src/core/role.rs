//! | apps, their front, model servers, runners | unless the settings live here and nix moves this agent |
//! | listener for the otherWhich parts of the agent run on this computer, decided once from the jobs
//! it holds (config.toml's `holds`) and from who updates it (`updates`), so
//! no other module asks.
//!
//! | part                                     | runs                                     |
//! |------------------------------------------|------------------------------------------|
//! | the local socket (ipc/local/), telemetry | always                                   |
//! | link to the settings (node/link.rs)      | unless the settings live here            |
//! | listener for the other computers' links  | where the settings live, on `listen`     |
//! | metrics page (`/healthz`, `/nodes/metrics`) | where the settings live, on `metrics_listen`; any other computer listens on nothing |
//! | self-update, `install` and `uninstall`, updating Claude Code | unless nix moves this agent |
//! | awake hold                               | unless nix moves this agent: a server does not sleep |
//! | session: Claude remote control           | always; in the service where nix moves it, else in the tray or its unit |
//! | tray                                     | where there is a desktop, unless nix moves this agent |
//!
//! Every computer is a node: Windows, macOS, a Linux desktop or server, and
//! the one that keeps the settings, which is in its own list like the rest.
//! What it offers is derived from this and the config (`api::capabilities`),
//! never from the OS.

use anyhow::{bail, Result};
use daedalus_core::jobs::Job;
use serde::Serialize;

use crate::core::config::UpdateMode;

/// The parts that run, per the table above.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Role {
    /// The settings live here: the pages, the list of computers, the store.
    pub settings: bool,
    /// Keep the link to the computer that keeps them (node/link.rs).
    pub link: bool,
    /// What a computer of a home does: its apps, their front, the model
    /// servers, the runners. A server nix built has those from nix.
    pub works: bool,
    /// Look for, and (per `updates`) install, newer releases.
    pub self_update: bool,
    /// Hold the machine awake while the box's policy says so.
    pub keep_awake: bool,
    /// `install` and `uninstall` may register the service here.
    pub installer: bool,
    /// The session supervises Claude remote control.
    pub session: bool,
    /// The session runs inside the service's own process rather than in a
    /// tray or a user unit of its own.
    pub session_in_service: bool,
    /// Claude Code may be updated by the agent (`claude update`).
    pub claude_update: bool,
    /// A tray may run (where the OS has one and a desktop is present).
    pub tray: bool,
    /// The metrics page answers on `[controller] metrics_listen`: `/healthz`
    /// and `/nodes/metrics` (controller/metrics_page.rs), for Prometheus.
    pub metrics_page: bool,
    /// The other computers' links are accepted (controller/link/), where
    /// `[controller] listen` names an address.
    pub node_listener: bool,
}

impl Role {
    pub fn of(holds: &[Job], updates: UpdateMode) -> Self {
        let settings = holds.contains(&Job::Settings);
        let own = updates != UpdateMode::Nix;
        Self {
            settings,
            link: !settings,
            works: !settings || own,
            self_update: own,
            keep_awake: own,
            installer: own,
            session: true,
            session_in_service: !own,
            claude_update: own,
            tray: own,
            metrics_page: settings,
            node_listener: settings,
        }
    }

    /// A computer that holds no job.
    pub fn plain() -> Self {
        Self::of(&[], UpdateMode::SelfInstall)
    }

    /// `install` and `uninstall` stop here where nix moves the agent.
    pub fn allow_install(&self, verb: &str) -> Result<()> {
        if !self.installer {
            bail!(
                "`{verb}` refuses: nix manages this computer (config.toml says updates = \"nix\")"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
impl Role {
    /// A NixOS server that does every job.
    pub fn server() -> Self {
        Self::of(&Job::ALL, UpdateMode::Nix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jobs_and_who_updates_decide_what_runs() {
        let node = Role::plain();
        assert!(node.link && node.self_update && node.keep_awake && node.installer);
        assert!(node.session && node.tray && node.claude_update);
        assert!(!node.settings && !node.session_in_service && !node.node_listener);
        assert!(!node.metrics_page);
        assert!(node.allow_install("install").is_ok());

        let c = Role::server();
        assert!(!c.link && !c.self_update && !c.keep_awake && !c.installer && !c.tray);
        assert!(!c.claude_update && c.metrics_page && c.settings);
        assert!(c.session && c.session_in_service && c.node_listener);
        let e = c.allow_install("uninstall").unwrap_err().to_string();
        assert!(e.contains("nix"), "{e}");

        // The two are apart: a computer that keeps only the builds still
        // links, and one that keeps the settings may update itself.
        let builds = Role::of(&[Job::Builds], UpdateMode::SelfInstall);
        assert_eq!(builds, node);
        let alone = Role::of(&Job::ALL, UpdateMode::SelfInstall);
        assert!(alone.settings && alone.self_update && alone.tray && !alone.link);
        assert!(alone.works && node.works && !c.works);
    }
}
