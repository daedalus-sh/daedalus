//! macOS: a root LaunchDaemon and a menu bar LaunchAgent (`launchd`), and
//! Apple's tools and a few kernel calls behind the facts, the network, the
//! awake hold and the telemetry. What each file holds:
//!
//! - `facts`: `sw_vers` and `sysctl` for the OS, the processor, the memory;
//! - `net`: the default route's interface, its addresses, and the search
//!   domains (`route`, `ifconfig`, `scutil`);
//! - `power`: the IOKit assertion and the boot time;
//! - `bundle`: Daedalus Agent.app — where it runs from, and how a copy of
//!   it is staged, sealed and checked before it replaces the one there;
//! - `launchd`: `install`, `uninstall`, `run` and the menu bar app's
//!   kickstart — the `svc` surface;
//! - `linux`: the small Linux apps run in, and the program that runs it;
//! - `containers`: podman, which is in that Linux;
//! - `jobs`: Claude's server and resumed sessions as launchd jobs of the
//!   user's gui domain;
//! - `telemetry`: the collector and its tiers.
//!
//! The rest is here: paths, the SRV lookup, and Claude Code's keychain
//! login; unix.rs has what Linux shares.

pub mod bundle;
pub mod containers;
mod facts;
mod here;
pub mod inventory;
pub mod jobs;
pub mod launchd;
mod leaving;
pub mod lemonade;
mod linux;
mod net;
mod power;
pub mod runner;
mod telemetry;

pub use super::unix::{
    claude_holder, connect_local, contain, create_private, ensure_private, file_owner,
    hide_console, isolate, kill_tree, local_socket_path, lock_exclusive, mark_executable,
    monotonic_usec, on_interrupt, own_uid, pid_alive, seal, serve_local, try_lock_exclusive,
    unseal, LocalSocket, Tree, CLAUDE_CLI_NAMES, CONFIG_ACCESS,
};
pub use facts::{cpu_name, hostname, memory_bytes, os_name, os_version};
pub use here::{free_at, here};
pub use launchd as svc;
pub use net::primary_adapter;
pub use power::{converge_plan, os_uptime_secs, requests_report, Hold};
pub use telemetry::{read_updates, Collector};

use std::path::PathBuf;
use std::process::Command;

/// One command's stdout, as text; empty when it fails. For the quick
/// facts (`sw_vers`, `sysctl`, `scutil`, `route`, `ifconfig`), which
/// answer at once.
fn stdout_of(cmd: &str, args: &[&str]) -> String {
    let mut c = Command::new(cmd);
    c.args(args);
    crate::exec::stdout_or(
        c,
        std::time::Duration::from_secs(5),
        crate::exec::Text::Lossy,
    )
    .unwrap_or_default()
}

// ── paths ─────────────────────────────────────────────────────────────────

pub const TRAY_EXE: &str = daedalus_names::TRAY;

pub fn default_data_dir() -> PathBuf {
    PathBuf::from("/Library/Application Support").join(crate::SERVICE_NAME)
}

/// The data directory is root's, so the menu bar app writes to the user's
/// own `~/Library/Logs/daedalus-agent`.
pub fn user_log_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| {
        PathBuf::from(h)
            .join("Library")
            .join("Logs")
            .join(crate::SERVICE_NAME)
    })
}

/// The menu bar app's own state — its jobs' plists, the sessions to
/// recover — in `~/Library/Application Support/daedalus-agent`. Under
/// `DAEDALUS_AGENT_DATA_DIR` (a development run) None: the moved directory.
pub fn user_state_dir() -> Option<PathBuf> {
    if std::env::var_os(crate::core::paths::DATA_DIR_ENV).is_some_and(|v| !v.is_empty()) {
        return None;
    }
    std::env::var_os("HOME").map(|h| {
        PathBuf::from(h)
            .join("Library")
            .join("Application Support")
            .join(crate::SERVICE_NAME)
    })
}

// ── the status page's port ────────────────────────────────────────────────

/// Who holds the status page's port when it cannot be bound: not read
/// here (Linux reads /proc/net/tcp).
pub fn port_holder(port: u16) -> Option<String> {
    let _ = port;
    None
}

/// Whose the program at `from` is, connected to `to` here; both ends are this
/// computer's. None for a connection no program holds, or one of a program this
/// agent may not look into. The system's own list of connections
/// (`net.inet.tcp.pcblist_n`) shows a program its own alone since macOS 27, so
/// the programs are asked.
pub fn caller(
    from: std::net::SocketAddr,
    to: std::net::SocketAddr,
) -> Option<crate::ipc::door::Peer> {
    use std::sync::atomic::{AtomicU32, Ordering};
    // A browser asks for many things in a row: who it was is looked at first.
    static BEFORE: AtomicU32 = AtomicU32::new(0);
    let before = BEFORE.load(Ordering::Relaxed);
    let holds = |pid: &u32| *pid > 0 && holds(*pid, from, to);
    let pid = Some(before)
        .filter(holds)
        .or_else(|| all_pids().into_iter().find(holds))?;
    let uid = pidinfo::<libc::proc_bsdinfo>(pid, libc::PROC_PIDTBSDINFO)?.pbi_uid;
    BEFORE.store(pid, Ordering::Relaxed);
    // It is still that program's: its number was not given to another.
    holds(&pid).then_some(crate::ipc::door::Peer::Uid(uid))
}

/// Whether `pid` has the socket at `from` that is connected to `to`.
fn holds(pid: u32, from: std::net::SocketAddr, to: std::net::SocketAddr) -> bool {
    use crate::telemetry::parse::macos_sockets::{ends, FLAVOR, SIZE};
    let Ok(pid) = libc::c_int::try_from(pid) else {
        return false;
    };
    let same =
        |a: std::net::SocketAddr, b: std::net::SocketAddr| (a.ip(), a.port()) == (b.ip(), b.port());
    open_files(pid).into_iter().any(|fd| {
        let mut info = [0u8; SIZE];
        // SAFETY: the buffer is SIZE long, and the call says how much it filled.
        let n = unsafe {
            libc::proc_pidfdinfo(
                pid,
                fd,
                FLAVOR,
                info.as_mut_ptr().cast(),
                SIZE as libc::c_int,
            )
        };
        n == SIZE as libc::c_int && ends(&info).is_some_and(|(a, b)| same(a, from) && same(b, to))
    })
}

/// The numbers of a program's open sockets.
fn open_files(pid: libc::c_int) -> Vec<libc::c_int> {
    const ONE: usize = std::mem::size_of::<libc::proc_fdinfo>();
    // SAFETY: no buffer asks for the size; the second call fills at most the
    // buffer's and says how much it wrote.
    unsafe {
        let list = |to: *mut libc::c_void, size: libc::c_int| {
            libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, to, size)
        };
        let Ok(size @ 1..) = usize::try_from(list(std::ptr::null_mut(), 0)) else {
            return Vec::new();
        };
        // It may open more meanwhile.
        let zero: libc::proc_fdinfo = std::mem::zeroed();
        let mut all = vec![zero; size / ONE + 32];
        let room = libc::c_int::try_from(all.len() * ONE).unwrap_or(0);
        let got = usize::try_from(list(all.as_mut_ptr().cast(), room)).unwrap_or(0);
        all.truncate(got / ONE);
        let socket = |f: &libc::proc_fdinfo| f.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32;
        all.iter()
            .filter(|f| socket(f))
            .map(|f| f.proc_fd)
            .collect()
    }
}

// ── the local socket ──────────────────────────────────────────────────────

/// Whom the agent's local socket serves (ipc/local/): root, the service's own
/// uid, and the user at the console — the owner of `/dev/console`, whose
/// menu bar app runs Claude — read at each connection, since it changes
/// with the person logged in.
pub fn local_allowed() -> crate::ipc::door::Allowed {
    use std::os::unix::fs::MetadataExt;
    let console: Vec<u32> = std::fs::metadata("/dev/console")
        .map(|m| m.uid())
        .into_iter()
        .filter(|u| *u != 0)
        .collect();
    crate::ipc::door::unix_allowed(super::unix::own_uid().unwrap_or(0), &console)
}

/// The operator: whom santree's socket (santree.rs), a tunnel and
/// leaving the box (enroll.rs) serve — root, the service's own uid, and the user who
/// installed the agent (`launchd::installer_uid`, recorded by `install`
/// from `sudo`) — never whoever holds the console:
/// a santree connection is a shell on the box, so another account that fast-user-switches in gets
/// `forbidden`.
pub fn operator_allowed() -> crate::ipc::door::Allowed {
    let installer: Vec<u32> = operator_uid().into_iter().collect();
    crate::ipc::door::unix_allowed(super::unix::own_uid().unwrap_or(0), &installer)
}

/// The installing user, when `install` recorded one.
pub fn operator_uid() -> Option<u32> {
    launchd::installer_uid()
}

// ── network ───────────────────────────────────────────────────────────────

/// The SRV records from the resolv.conf macOS generates from its primary
/// resolver (dns.rs), as Linux asks: no `dig` forked.
pub fn srv_lookup(name: &str) -> Vec<crate::dns::Srv> {
    crate::dns::query_system(name)
}

// ── update ────────────────────────────────────────────────────────────────

/// One asset: Daedalus Agent.app, universal (Apple Silicon and Intel), zipped
/// — (release target, asset name, what it is here). The updater replaces
/// the bundle whole in its fixed place (update/bundle.rs, bundle.rs).
pub const ASSETS: &[(&str, &str, &str)] = &[(
    "universal-apple-darwin",
    "daedalus-agent-universal-apple-darwin.app.zip",
    "Daedalus Agent.app.zip",
)];
/// Nothing optional: the bundle carries the service and the menu bar app.
pub const OPTIONAL_ASSETS: &[(&str, &str, &str)] = &[];

// ── Claude Code ───────────────────────────────────────────────────────────

/// macOS keeps the login in the login keychain under the service name the
/// CLI uses. Listing the item's attributes needs no access to the secret
/// and so triggers no prompt; the dates inside it would, so they stay
/// unread.
pub fn claude_keychain_login() -> bool {
    let mut c = Command::new("/usr/bin/security");
    c.args(["find-generic-password", "-s", "Claude Code-credentials"]);
    crate::exec::both(c, std::time::Duration::from_secs(5)).is_some_and(|r| r.ok)
}

/// One `proc_pidinfo` flavor of a process, whole; None when it is gone or
/// not this user's to read.
pub(super) fn pidinfo<T>(pid: u32, flavor: libc::c_int) -> Option<T> {
    let size = libc::c_int::try_from(std::mem::size_of::<T>()).ok()?;
    let mut info = std::mem::MaybeUninit::<T>::zeroed();
    // SAFETY: a buffer of exactly `size` bytes for the flavor's struct;
    // read only when the kernel filled all of it.
    unsafe {
        let n = libc::proc_pidinfo(
            libc::c_int::try_from(pid).ok()?,
            flavor,
            0,
            info.as_mut_ptr().cast(),
            size,
        );
        (n == size).then(|| info.assume_init())
    }
}

/// Every process, from libproc (no `ps`).
fn all_pids() -> Vec<u32> {
    // SAFETY: a null buffer asks for the count; the second call fills at
    // most the buffer's size and says how many it wrote.
    let pids = unsafe {
        let n = libc::proc_listallpids(std::ptr::null_mut(), 0);
        let mut pids = vec![0 as libc::c_int; usize::try_from(n).unwrap_or(0) + 64];
        let bytes = libc::c_int::try_from(std::mem::size_of_val(pids.as_slice())).unwrap_or(0);
        let got = libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes);
        pids.truncate(usize::try_from(got).unwrap_or(0));
        pids
    };
    let pids = pids.into_iter().filter_map(|p| u32::try_from(p).ok());
    pids.filter(|p| *p > 0).collect()
}

/// Whether a program started from below `dir` still runs.
pub fn runs_from(dir: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    all_pids().into_iter().any(|p| {
        let Ok(p) = libc::c_int::try_from(p) else {
            return false;
        };
        let mut buf = [0u8; 4096];
        // SAFETY: at most the buffer's size is written, and it says how much.
        let n = unsafe { libc::proc_pidpath(p, buf.as_mut_ptr().cast(), 4096) };
        let n = usize::try_from(n).unwrap_or(0);
        n > 0 && std::path::Path::new(std::ffi::OsStr::from_bytes(&buf[..n])).starts_with(&dir)
    })
}

/// Every process's parent: pid → ppid.
pub fn process_table() -> std::collections::HashMap<u32, u32> {
    all_pids()
        .into_iter()
        .filter_map(|p| {
            pidinfo::<libc::proc_bsdinfo>(p, libc::PROC_PIDTBSDINFO).map(|i| (p, i.pbi_ppid))
        })
        .collect()
}

/// The ratio that turns a task's mach time into nanoseconds (1/1 on Intel).
fn timebase() -> (u64, u64) {
    #[repr(C)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }
    extern "C" {
        fn mach_timebase_info(info: *mut Timebase) -> libc::c_int;
    }
    let mut t = Timebase { numer: 1, denom: 1 };
    // SAFETY: one out-struct of the declared layout.
    let rc = unsafe { mach_timebase_info(&mut t) };
    if rc != 0 || t.denom == 0 {
        return (1, 1);
    }
    (u64::from(t.numer), u64::from(t.denom))
}

/// A process's command line (`KERN_PROCARGS2`), at most 64 arguments; empty
/// when it cannot be read.
fn args_of(pid: u32) -> Vec<String> {
    let Ok(pid) = libc::c_int::try_from(pid) else {
        return Vec::new();
    };
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    // SAFETY: a null buffer asks the size; the second call fills at most
    // `size` bytes of a buffer that long and says how many it wrote.
    unsafe {
        if libc::sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        ) != 0
        {
            return Vec::new();
        }
        let mut buf = vec![0u8; size];
        if libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        ) != 0
        {
            return Vec::new();
        }
        buf.truncate(size);
        crate::jobs::parse_procargs2(&buf, 64)
    }
}

/// A process's CPU time in milliseconds and its resident memory in bytes,
/// without its command line.
pub fn process_cost(pid: u32) -> Option<(u64, u64)> {
    let t = pidinfo::<libc::proc_taskinfo>(pid, libc::PROC_PIDTASKINFO)?;
    let (numer, denom) = timebase();
    let mach = t.pti_total_user.saturating_add(t.pti_total_system);
    let nanos = u128::from(mach) * u128::from(numer) / u128::from(denom);
    Some((
        u64::try_from(nanos / 1_000_000).unwrap_or(u64::MAX),
        t.pti_resident_size,
    ))
}

/// A process from libproc: CPU time, resident memory and command line. Its
/// start is not compared: the CLI records `ps -o lstart` here, not a count
/// (jobs/proc.rs `ProcStats`).
pub fn process_stats(pid: u32) -> Option<crate::jobs::ProcStats> {
    let t = pidinfo::<libc::proc_taskinfo>(pid, libc::PROC_PIDTASKINFO)?;
    let (numer, denom) = timebase();
    let mach = t.pti_total_user.saturating_add(t.pti_total_system);
    let nanos = u128::from(mach) * u128::from(numer) / u128::from(denom);
    Some(crate::jobs::ProcStats {
        start_ticks: None,
        cpu_ms: u64::try_from(nanos / 1_000_000).unwrap_or(u64::MAX),
        rss_bytes: t.pti_resident_size,
        args: args_of(pid),
    })
}

// ── HTTPS ─────────────────────────────────────────────────────────────────

/// Security.framework, through native-tls: the machine's trust store decides.
pub fn tls() -> std::sync::Arc<impl ureq::TlsConnector + 'static> {
    std::sync::Arc::new(native_tls::TlsConnector::new().expect("the OS TLS stack initialises"))
}

// ── the tray program ──────────────────────────────────────────────────────

/// The menu bar app owns the session: it is the one process in the user's
/// Aqua session, where the Claude login (the keychain) is.
pub const TRAY_OWNS_SESSION: bool = true;
