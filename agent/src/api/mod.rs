//! The controller's methods as types (wire.rs, from which the browser UI's
//! TypeScript is generated), and what an agent offers (`capabilities`) —
//! shared by the controller (controller/api/) and every machine, whose
//! hello names its capabilities to the controller (node/link.rs).

pub mod wire;

use crate::core::config::{Config, TelemetryLevel};
use wire::Capability;

/// The version of these types, as `system.info` states it.
pub const API_VERSION: u32 = 1;

/// What the controller serves beyond its config, as it starts: machines
/// (`[controller] listen`), a session host it follows, its own link key.
/// A node serves none of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Serves {
    pub nodes: bool,
    pub santree: bool,
    pub keys: bool,
}

/// What this agent offers, from its role and config
/// (controller/api/mod.rs, **Capabilities**).
pub fn capabilities(cfg: &Config, serves: Serves) -> Vec<Capability> {
    let role = cfg.role();
    let mut c = Vec::new();
    // A node runs Claude as the box's policy says; the controller only
    // when nix turned it on — never offered while it cannot run.
    let claude = match role.mode {
        crate::core::config::Mode::Node => true,
        crate::core::config::Mode::Controller => cfg.controller.claude_remote_control,
    };
    if role.session && claude {
        c.push(Capability::ClaudeRemoteControl);
        if role.claude_update {
            c.push(Capability::ClaudeUpdate);
        }
        c.push(Capability::ClaudeSessions);
    }
    match cfg.telemetry {
        TelemetryLevel::Full => c.push(Capability::TelemetryFull),
        TelemetryLevel::Minimal => c.push(Capability::TelemetryMinimal),
        TelemetryLevel::Off => {}
    }
    // A node reads its providers and drives their residency, install and
    // power for the box.
    if role.link {
        c.push(Capability::ProvidersResidency);
        c.push(Capability::ProvidersLifecycle);
        // And GitHub's runners, where the agent has them for this OS: the
        // one capability an OS decides, since the box places a job by it.
        if crate::os::runner::SUPPORTED {
            c.push(Capability::Runners);
        }
    }
    if serves.nodes && role.node_listener {
        c.push(Capability::Nodes);
    }
    let controller = role.mode == crate::core::config::Mode::Controller;
    // The root helper answers only the controller (root/mod.rs), and only
    // where nix named its socket.
    if controller && cfg.controller.root_socket.is_some() {
        c.push(Capability::Root);
        // The writer of site/nodes.json goes through the same helper.
        c.push(Capability::NodesFile);
    }
    if controller && serves.santree {
        c.push(Capability::Santree);
    }
    if controller && serves.keys {
        c.push(Capability::Controller);
    }
    // The site draft lives in the controller's store, and Apply runs here.
    if controller {
        c.extend([Capability::SiteDraft, Capability::ApplyRunner]);
    }
    // The update queue, runs and lists live in the store (wave 6.7.3), only
    // where nix moved them.
    if controller && cfg.controller.updates.is_some() {
        c.push(Capability::UpdatesStore);
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_come_from_the_role_and_the_config() {
        let cfg = |text: &str| toml::from_str::<Config>(text).unwrap();
        let nodes = Serves {
            nodes: true,
            ..Serves::default()
        };
        // `runners` is the one capability the OS decides, so it is held
        // apart: the lists below read the same on every OS.
        let capabilities = |cfg: &Config, serves: Serves| -> Vec<String> {
            super::capabilities(cfg, serves)
                .iter()
                .map(ToString::to_string)
                .filter(|c| c != "runners")
                .collect()
        };
        assert_eq!(
            super::capabilities(&cfg(""), Serves::default()).contains(&Capability::Runners),
            crate::os::runner::SUPPORTED
        );
        assert_eq!(
            capabilities(&cfg(""), Serves::default()),
            [
                "claude.remote_control",
                "claude.update",
                "claude.sessions",
                "telemetry.full",
                "providers.residency",
                "providers.lifecycle"
            ]
        );
        // A node never offers `nodes`, whatever it is told.
        assert_eq!(
            capabilities(&cfg("telemetry = \"off\""), nodes),
            [
                "claude.remote_control",
                "claude.update",
                "claude.sessions",
                "providers.residency",
                "providers.lifecycle"
            ]
        );
        // The controller offers Claude only when nix turned it on, and never
        // `claude.update`: nix pins Claude there.
        let on = "mode = \"controller\"\n[controller]\nclaude_remote_control = true\n";
        assert_eq!(
            capabilities(&cfg(on), Serves::default()),
            [
                "claude.remote_control",
                "claude.sessions",
                "telemetry.full",
                "site.draft",
                "apply.runner"
            ]
        );
        assert_eq!(
            capabilities(&cfg("mode = \"controller\""), Serves::default()),
            ["telemetry.full", "site.draft", "apply.runner"]
        );
        assert_eq!(
            capabilities(
                &cfg("mode = \"controller\"\ntelemetry = \"minimal\""),
                nodes
            ),
            ["telemetry.minimal", "nodes", "site.draft", "apply.runner"]
        );
        assert_eq!(
            capabilities(
                &cfg(&format!("telemetry = \"off\"\n{on}")),
                Serves::default()
            ),
            [
                "claude.remote_control",
                "claude.sessions",
                "site.draft",
                "apply.runner"
            ]
        );
        // `root`, and `nodes.file` beside it, only on the controller and only
        // with the helper's socket.
        let root = "mode = \"controller\"\ntelemetry = \"off\"\n[controller]\nroot_socket = \"/run/r.sock\"\n";
        assert_eq!(
            capabilities(&cfg(root), Serves::default()),
            ["root", "nodes.file", "site.draft", "apply.runner"]
        );
        let node_root = "telemetry = \"off\"\n[controller]\nroot_socket = \"/run/r.sock\"\n";
        assert!(capabilities(&cfg(node_root), Serves::default())
            .iter()
            .all(|c| !matches!(
                c.as_str(),
                "root" | "nodes.file" | "site.draft" | "apply.runner"
            )));
        // `santree` and `controller` where the controller follows a session
        // host and holds its link key; a node offers neither.
        let all = Serves {
            nodes: true,
            santree: true,
            keys: true,
        };
        assert_eq!(
            capabilities(&cfg("mode = \"controller\"\ntelemetry = \"off\""), all),
            [
                "nodes",
                "santree",
                "controller",
                "site.draft",
                "apply.runner"
            ]
        );
        assert!(capabilities(&cfg("telemetry = \"off\""), all)
            .iter()
            .all(|c| c != "santree" && c != "controller"));
    }
}
