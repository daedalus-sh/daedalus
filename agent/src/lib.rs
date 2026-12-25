//! daedalus-agent — the box's presence on a machine it does not run.
//!
//! A Windows service (a launchd daemon on macOS, a systemd service on
//! Linux) that holds the machine awake for as long as the box wants it to,
//! keeps one connection to the controller, the box's own agent (node/link.rs),
//! following the policy it carries, answers the app, the session and the
//! verbs on a local socket that knows its callers (ipc/local/; nothing on
//! the network, loopback included), samples the machine's telemetry, and
//! updates itself to the newest `agent-v*` release of the engine repository; a session that —
//! with the user's own login — runs `claude remote-control` the way the box
//! runs its own (claude/). The app on the desktop — the box's screens in a
//! window, and a small menu — is a crate of its own over this one (app/).
//!
//! Two executables (no `.exe` on macOS and Linux):
//!
//!   daedalus-agent.exe        the service and its verbs (src/bin/daedalus-agent.rs)
//!   daedalus-agent-tray.exe   the app (app/)
//!
//! Where each lands on the machine, with its config, state and logs:
//! agent/README.md, "On the machine".
//!
//! Two roles, two modules: the service (service/) and the `session` —
//! Claude Code supervised and reported to the service, with no UI. The app
//! runs the session on Windows and macOS; on Linux it is a user unit of its
//! own (`daedalus-agent session`) and the app only shows it; on the controller
//! it is a thread of the service. Which parts run at all — a node or the
//! controller, whose local API socket (controller/api/) is the app's door —
//! is core/role.rs's one table. The modules below are grouped by that:
//! the roles, what they stand on (core/, ipc/), each side's own (node/,
//! controller/), what both share, and the machine underneath. Everything
//! that differs by OS is behind `os` (os/mod.rs lists the surface); nothing
//! else in the crate tests the target.

// The roles: the service and the Claude session.
pub mod service;
pub mod session;

// What every part stands on, and how the parts talk on the machine.
pub mod core;
pub mod ipc;

// A node's side of the box, and the controller's — the `controller`
// feature, which only the box's build carries.
#[cfg(feature = "controller")]
pub mod controller;
pub mod node;

// Both sides': the link's protocol, meeting by a code, the app↔controller
// contract, Claude Code, the machine's telemetry.
pub mod api;
pub mod claude;
pub mod integrations;
pub mod link;
pub mod meeting;
pub mod telemetry;
pub mod tools;

// The machine underneath: its OS (os/), processes, network and keys.
pub mod discover;
pub mod dns;
pub mod exec;
pub mod http;
pub mod identity;
pub mod jobs;
pub mod line;
pub mod net;
pub mod orders;
pub mod os;
pub mod private;
pub mod procfs;
pub mod remove;
pub mod time;
pub mod util;
pub mod who;

// The app's TypeScript wire types, generated from the types above (a test
// of the controller's build: the contract's constants are the server's).
#[cfg(all(test, feature = "controller"))]
mod ts;

pub const SERVICE_NAME: &str = daedalus_names::SERVICE;
pub const DISPLAY_NAME: &str = daedalus_names::APP;
pub use os::TRAY_EXE;
/// This build's version: the crate's, with `+<build id>` on a build that is
/// not a release (build.rs).
pub const VERSION: &str = env!("DAEDALUS_VERSION");
/// The release people see (0.6, agent/names/names.json). `VERSION` is the build
/// number: what updates compare, and what a report of a fault needs.
pub const RELEASE: &str = daedalus_names::RELEASE;
