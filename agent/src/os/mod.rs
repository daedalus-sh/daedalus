//! Everything that differs by operating system, behind one surface.
//!
//! One module per OS — `windows/`, `macos/`, `linux/` — each exporting
//! the SAME names, and exactly one of them selected here. The rest of the
//! crate calls `os::…` and never tests the target itself, so an OS that
//! lacks one of the names below is a compile error on that OS, not an
//! empty string at run time. `unix.rs` holds what macOS and Linux share.
//!
//! The surface, by concern:
//!
//! - paths: the default data directory (config.rs moves it), the user's
//!   own log directory when it is not the service's, the tray's file name;
//! - facts: the OS's name and version, the processor, the memory, the
//!   machine's name (facts.rs);
//! - checks: `here`, this computer as node/checks/ judges it, read only (here.rs);
//! - `inventory`: its open ports, firewall, DNS, SSH, sharing and what starts by
//!   itself, read only (inventory.rs, node/inventory/);
//! - network: the adapter the machine talks through, and one SRV lookup
//!   (net.rs, discover.rs);
//! - HTTPS: the TLS stack the one client uses (http.rs);
//! - power: the awake hold, the power plan, what the OS lists as holding
//!   it awake, and the OS's uptime (power.rs);
//! - identity: how the key is sealed on disk and written (identity.rs);
//! - update: the release's asset table — required and optional — and
//!   making a download executable (update/);
//! - processes: running a child without a console window, whether a pid
//!   lives, every process's parent in one read (`process_table`), whether one
//!   started from a folder (`runs_from`), ending a
//!   process tree, and relaying Ctrl-C / SIGTERM;
//! - the local sockets: the agent's own door for the tray, the session and
//!   the verbs — a unix socket, a named pipe on Windows — with the peer the
//!   kernel names and whom it may serve (ipc/local/); and the controller's API,
//!   a unix socket served to this process's own uid
//!   by its peer credentials, made and cleaned up (api/; unix.rs), and the
//!   sockets it shares with its neighbours (neighbours.rs; no_neighbours.rs
//!   refuses on Windows);
//! - Claude Code: the command's file names, whether the login is in the
//!   keychain, a live session's process (its CPU, memory and command line
//!   on every OS — /proc, libproc, the process's own counters on Windows —
//!   and its start where the CLI records one to compare, on Linux),
//!   and `jobs` — the server and the resumed sessions as jobs of the OS,
//!   never the agent's children (a systemd user unit, a launchd job, a
//!   detached process; jobs/), with the Windows session's terminal
//!   holder (`claude_holder`);
//! - providers: Lemonade's install, process and startup as the OS records
//!   them, its installer, power and startup switch (`lemonade`,
//!   node/providers/);
//! - runners: GitHub's runner unpacked and run as a job in its user's
//!   session, watched, stopped and cleaned up (`runner`, node/runners/) —
//!   macOS today; `runner_none.rs` refuses on the others;
//! - containers: podman for the apps' own user (`containers`,
//!   node/containers/) — Linux, and a Mac through the small Linux it brings;
//!   `containers_none.rs` refuses on Windows;
//! - telemetry: the `Collector` and the OS-updates reader (telemetry.rs);
//! - `svc`: installing, removing and running the service, and starting
//!   the tray (the verbs in bin/daedalus-agent.rs, the watchdog in lib.rs);
//! - the app: whether it owns the session or shows one that runs
//!   elsewhere (`TRAY_OWNS_SESSION`); the rest of it is app/src/os/.

#[cfg(unix)]
mod unix;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows as imp;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use self::macos as imp;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use self::linux as imp;

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
compile_error!("daedalus-agent builds for Windows, macOS and Linux");

// paths
pub use imp::{default_data_dir, user_log_dir, user_state_dir, TRAY_EXE};
// facts
pub use imp::{cpu_name, hostname, memory_bytes, os_name, os_version};
// this computer, for the checks (node/checks/)
pub use imp::{free_at, here};
/// What this computer has, ours or not (node/inventory/).
pub mod inventory {
    pub use super::imp::inventory::{dns, firewall, ports, sharing, ssh, starts, OURS};
}
// network
pub use imp::{primary_adapter, srv_lookup};
// HTTPS
pub use imp::tls;
// power
pub use imp::{converge_plan, os_uptime_secs, requests_report, Hold};
// the status page's port
pub use imp::port_holder;
// identity
pub use imp::{create_private, ensure_private, file_owner, own_uid, seal, unseal, CONFIG_ACCESS};
// update
pub use imp::{mark_executable, ASSETS, OPTIONAL_ASSETS};
// processes, a single-instance lock, the monotonic clock
pub use imp::{
    contain, hide_console, isolate, kill_tree, lock_exclusive, monotonic_usec, on_interrupt,
    pid_alive, process_table, runs_from, try_lock_exclusive, Tree,
};
// the local sockets: the controller's API (controller/api/) and the agent's own door (ipc/local/)
pub use imp::{connect_local, local_allowed, local_socket_path, serve_local, LocalSocket};
// whose the other end of a connection from this computer is (node/front/)
pub use imp::caller;
// the operator: whom santree's socket (santree.rs) and a log-in (enroll.rs) serve
#[cfg(unix)]
pub use self::unix::user_name;
#[cfg(unix)]
pub use imp::{operator_allowed, operator_uid};
// the controller's neighbours: sockets whose peer the kernel names, files whose owner counts
#[cfg(feature = "controller")]
#[cfg_attr(windows, path = "no_neighbours.rs")]
pub mod neighbours;
// what the system runs, for the controller's own machine
#[cfg(feature = "controller")]
pub mod unit;
#[cfg(feature = "controller")]
#[cfg_attr(not(target_os = "linux"), path = "no_units.rs")]
pub mod units;
// Claude Code
pub use imp::{claude_holder, claude_keychain_login, process_stats, CLAUDE_CLI_NAMES};

/// Claude's jobs: the server and the resumed sessions, outside the agent
/// (jobs/): this OS's `Jobs`, what it adds to a job's environment, and
/// what it calls a job. The same names on every OS.
pub mod jobs {
    pub use super::imp::jobs::{server_env, Os, JOB_KIND};
}
/// A provider's install, process and startup, and the calls that change
/// them (node/providers/): the same names on every OS.
pub mod lemonade {
    pub use super::imp::lemonade::{
        find, install, log_path, set_startup, start, stop, uninstall, INSTALLERS,
    };
}
/// The agent in the small Linux of a Mac.
#[cfg(target_os = "linux")]
pub use imp::inside;
#[cfg(windows)]
pub use imp::local_allowed as operator_allowed;
/// Podman for the apps' own user (node/containers/): the same names on every
/// OS, refusing where the agent runs no apps (`SUPPORTED`).
pub mod containers {
    pub use super::imp::containers::{connect, notes, Door, Podman, SHOWN, SUPPORTED};
}
/// GitHub's runner as a job of the OS in its user's session, and the
/// account it runs as (node/runners/): the same names on every OS, refusing
/// where the agent has none yet (`SUPPORTED`).
pub mod runner {
    pub use super::imp::runner::{
        account, clean, cost, launch, log_path, show, stop, worker_log, SUPPORTED,
    };
}
// telemetry
pub use imp::{read_updates, Collector};
// the tray: its relation to the session, and the tray program's entry point
pub use imp::TRAY_OWNS_SESSION;

/// The service: registered, removed, run, and the tray started from it.
pub mod svc {
    pub use super::imp::svc::{
        install, interactive_user, launch_tray_or_session, restart_desktop_side, run_service,
        Leaving, WATCHES_TRAY,
    };
}

/// macOS alone: Daedalus Agent.app — where it runs from, and how a copy is
/// staged, sealed and checked (also the updater's, update/bundle.rs) — and
/// the install and uninstall verbs' Mac-only options.
#[cfg(target_os = "macos")]
pub mod mac {
    pub use super::imp::bundle;
    pub use super::imp::launchd::{
        account_of_uid, daemon_plist, install_with, start_tray, Options, TRAY_LABEL,
    };
}
