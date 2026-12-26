//! Podman for the apps' own user (node/containers/): the user made and its
//! manager kept up, every command run inside that manager, and why the
//! machine cannot when it cannot.
//!
//! The service is root and the containers must not be: each command is a
//! transient unit of `daedalus-apps`' systemd, so what it leaves running
//! (conmon, the network's helpers) is that user's and outlives the agent.

use std::collections::BTreeSet;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use daedalus_plan::places::Places;
use serde::Deserialize;

use super::here::fix;
use crate::exec::{self, locate, Text};
use crate::node::containers::{
    answers, forget_secrets, made, mint_secret, note_made, places, save, save_places, secret,
    secret_path, switched_on, with_secrets, Look, Machine, Ready, State, BASE, FILES, PRIVATE,
};
use crate::os::unix::look_at;
use crate::remove;
use crate::remove::wipe::{self, Why};
use crate::telemetry::parse::linux_sys::{mountinfo, Mount};
use crate::util::{mint_id, write_atomic, Access, Shutdown};

pub const SUPPORTED: bool = true;
pub use super::visits::{connect, Door};

pub const SHOWN: bool = true;

/// What a person should know of apps here: nothing that is not so of any.
pub fn notes() -> Vec<String> {
    Vec::new()
}

const USER: &str = "daedalus-apps";
/// The shelves of the Daedalus folder that hold the apps' own
/// (plan/src/places.rs): what is kept, and what is made again.
const APPS: &str = "/var/lib/daedalus-apps/apps";
const CACHE: &str = "/var/lib/daedalus-apps/cache";
const HOME: &str = "/var/lib/daedalus-apps/home";
/// Where a run's secrets wait for podman to read them: memory, not a disk.
const HANDOVER: &str = "/run/daedalus-agent-containers";

/// Podman 4 mounts over this where the apps' networks are, or over the first
/// directory above it that is there: `/var/lib`, and its own store with it.
const CNI: &str = "/var/lib/cni";

/// The IDs a container can hold, the same count as podman's own default.
const IDS: u32 = 65536;
const TOOL: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Account {
    uid: u32,
    gid: u32,
}

pub struct Podman {
    stop: Shutdown,
    account: Option<Account>,
    /// Taking everything away, which the switch being off does not stop.
    leaving: bool,
}

pub(super) fn tool(name: &str, args: &[&str]) -> Result<String, String> {
    let path = locate(name).ok_or_else(|| format!("no `{name}` on this machine"))?;
    let mut cmd = Command::new(path);
    cmd.args(args);
    exec::stdout_or(cmd, TOOL, Text::Lossy).map_err(|e| format!("{name}: {e}"))
}

/// The machine's accounts, changed by a unit of its own: the service's unit
/// makes `/etc` read-only to it (`ProtectSystem`), and stays that way.
fn accounts(name: &str, args: &[&str]) -> Result<String, String> {
    let path = locate(name).ok_or_else(|| format!("no `{name}` on this machine"))?;
    let path = path.display().to_string();
    // No `--pipe`: SELinux lets no service hand its own to the system.
    let mut all = vec!["--quiet", "--wait", "--collect", "--", &path];
    all.extend(args);
    tool("systemd-run", &all).map_err(|e| format!("{name}: {e} (the journal has why)"))
}

/// `USER`, from the text of /etc/passwd.
fn account_in(passwd: &str) -> Option<Account> {
    let line = passwd.lines().find(|l| l.split(':').next() == Some(USER))?;
    let mut f = line.split(':').skip(2);
    Some(Account {
        uid: f.next()?.parse().ok()?,
        gid: f.next()?.parse().ok()?,
    })
}

fn account() -> Option<Account> {
    account_in(&std::fs::read_to_string("/etc/passwd").ok()?)
}

/// `/etc/subuid` and `/etc/subgid` in one text: whether `USER` has a range
/// in it, and the first that nobody has.
fn free_ids(text: &str) -> u32 {
    let mut taken: Vec<(u32, u32)> = text
        .lines()
        .filter_map(|l| {
            let mut f = l.split(':').skip(1);
            let from: u32 = f.next()?.trim().parse().ok()?;
            let count: u32 = f.next()?.trim().parse().ok()?;
            Some((from, from.saturating_add(count)))
        })
        .collect();
    taken.sort_unstable();
    taken.into_iter().fold(100_000, |at, (from, to)| {
        if to <= at || from >= at.saturating_add(IDS) {
            at
        } else {
            to
        }
    })
}

/// The first of `USER`'s IDs, from the text of /etc/subuid.
fn range_of(subuid: &str) -> Option<u32> {
    let line = subuid.lines().find(|l| l.split(':').next() == Some(USER))?;
    line.split(':').nth(1)?.trim().parse().ok()
}

/// The parts of `podman info` this needs.
#[derive(Deserialize)]
struct Info {
    host: Host,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Host {
    arch: String,
    #[serde(default)]
    network_backend: String,
    security: Security,
}
#[derive(Deserialize)]
struct Security {
    rootless: bool,
}
/// `podman info`, with what the apps' user may limit: podman itself says
/// what the unit it is asked from may.
fn judge(info: &str, controllers: &str) -> Result<Ready, String> {
    let i: Info = serde_json::from_str(info).map_err(|e| format!("podman info answered: {e}"))?;
    if !i.host.security.rootless {
        return Err("podman does not run rootless here".into());
    }
    if i.host.network_backend != "netavark" {
        return Err(fix("podman has no netavark, which joins an app's parts"));
    }
    Ok(Ready {
        architecture: i.host.arch,
        controllers: controllers.split_whitespace().map(String::from).collect(),
    })
}

/// A directory of root's making, with this owner and mode whatever the umask.
fn directory(path: &str, owner: (u32, u32), mode: u32) -> Result<(), String> {
    let made = || -> std::io::Result<()> {
        match std::fs::symlink_metadata(path) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err(std::io::Error::other("it is not a directory")),
            Err(_) => std::fs::DirBuilder::new().mode(0o700).create(path)?,
        }
        std::os::unix::fs::lchown(path, Some(owner.0), Some(owner.1))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    };
    made().map_err(|e| format!("{path}: {e}"))
}

/// A folder of ours, gone.
fn gone(dir: &str) -> Result<(), String> {
    wipe::all(Path::new(dir)).map_err(|why| format!("{dir}: {}", why.words()))
}

/// Podman 4's, if it was not there before us and nobody keeps anything in it.
fn cni_gone() {
    if remove::is_made(Path::new(CNI)) {
        let _ = std::fs::remove_dir(CNI);
    }
}

/// Whether the line of `USER` in /etc/passwd is the one `setup` makes: it
/// lives in the Daedalus folder. One a person made keeps its own home.
fn is_ours(passwd: &str) -> bool {
    let line = passwd.lines().find(|l| l.split(':').next() == Some(USER));
    line.is_some_and(|l| l.split(':').nth(5) == Some(HOME))
}

/// The account made for the apps, gone with its group and its ranges of IDs.
/// `userdel` itself refuses while anything of it still runs. Never on NixOS,
/// which has its accounts from its configuration and no `uninstall`.
///
/// The ranges go first and are on the disk before the account goes: once it
/// is gone, no tool takes back a range that the power left behind.
pub(super) fn account_gone() -> Result<(), Why> {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let passwd = read("/etc/passwd");
    if account_in(&passwd).is_some() {
        if !is_ours(&passwd) {
            return Err(Why::Theirs(format!(
                "the account {USER} was not made by Daedalus"
            )));
        }
        for (file, take) in [
            ("/etc/subuid", "--del-subuids"),
            ("/etc/subgid", "--del-subgids"),
        ] {
            for range in ranges(&read(file)) {
                accounts("usermod", &[take, &range, USER]).map_err(Why::Failed)?;
            }
        }
        written();
        accounts("userdel", &[USER]).map_err(Why::Failed)?;
    }
    // Some systems leave the group of an account that is gone, and a cut may.
    let group = read("/etc/group");
    if group.lines().any(|l| l.split(':').next() == Some(USER)) {
        accounts("groupdel", &[USER]).map_err(Why::Failed)?;
    }
    written();
    Ok(())
}

/// `USER`'s ranges of IDs in the text of /etc/subuid, as `usermod` takes them.
fn ranges(subuid: &str) -> Vec<String> {
    let all = subuid.lines().filter_map(|l| {
        let (from, count) = l.strip_prefix(USER)?.strip_prefix(':')?.split_once(':')?;
        let (from, count): (u32, u32) = (from.parse().ok()?, count.trim().parse().ok()?);
        Some(format!(
            "{from}-{}",
            from.checked_add(count.checked_sub(1)?)?
        ))
    });
    all.collect()
}

/// What was changed is on the disk before anything else is.
fn written() {
    // SAFETY: takes nothing and cannot fail.
    unsafe { libc::sync() }
}

impl Podman {
    pub fn new(stop: Shutdown) -> Self {
        Self {
            stop,
            account: account(),
            leaving: false,
        }
    }

    /// The user, its directories and its manager, each made when absent.
    pub fn setup(&mut self) -> Result<(), String> {
        self.leaving = false;
        if super::own_uid() != Some(0) {
            return Err(
                "running apps needs the installed service (sudo daedalus-agent install)".into(),
            );
        }
        if account().is_none() {
            let shell = locate("nologin").unwrap_or_else(|| "/bin/false".into());
            let shell = shell.display().to_string();
            accounts(
                "useradd",
                &[
                    "--system",
                    "--user-group",
                    "--home-dir",
                    HOME,
                    "--no-create-home",
                    "--shell",
                    &shell,
                    USER,
                ],
            )?;
            tracing::info!(user = USER, "containers: the apps' user was made");
        }
        let a = account().ok_or_else(|| format!("the user {USER} was not made"))?;
        self.account = Some(a);

        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        let (uids, gids) = (read("/etc/subuid"), read("/etc/subgid"));
        let from = free_ids(&format!("{uids}\n{gids}"));
        let range = format!("{from}-{}", from + IDS - 1);
        let has = |t: &str| t.lines().any(|l| l.split(':').next() == Some(USER));
        if !has(&uids) {
            accounts("usermod", &["--add-subuids", &range, USER])?;
        }
        if !has(&gids) {
            accounts("usermod", &["--add-subgids", &range, USER])?;
        }

        directory(BASE, (0, 0), 0o755)?;
        directory(HOME, (a.uid, a.gid), 0o700)?;
        directory(APPS, (a.uid, a.gid), 0o700)?;
        directory(CACHE, (a.uid, a.gid), 0o700)?;
        directory(FILES, (0, a.gid), 0o750)?;
        directory(HANDOVER, (0, a.gid), 0o750)?;
        directory(PRIVATE, (0, a.gid), 0o750)?;
        // What is made in them later takes the same label.
        if Path::new("/sys/fs/selinux/enforce").exists() {
            let all = ["--type=container_file_t", APPS, CACHE, FILES, PRIVATE];
            tool("chcon", &all)?;
        }
        // Left to choose, podman may take the store that copies every layer.
        let config = format!("{HOME}/.config");
        directory(&config, (a.uid, a.gid), 0o700)?;
        directory(&format!("{config}/containers"), (a.uid, a.gid), 0o700)?;
        let store = format!("{config}/containers/storage.conf");
        if !Path::new(&store).exists() {
            let lines = b"[storage]\ndriver = \"overlay\"\n";
            write_atomic(Path::new(&store), lines, Access::Mode(0o644))
                .map_err(|e| format!("{store}: {e}"))?;
        }
        if !Path::new(CNI).exists() {
            remove::note(Path::new(CNI)).map_err(|e| format!("{e:#}"))?;
            directory(CNI, (0, 0), 0o755)?;
        }

        if !Path::new("/var/lib/systemd/linger").join(USER).exists() {
            tool("loginctl", &["enable-linger", USER])?;
        } else {
            manager_again(a.uid)?;
        }
        let until = Instant::now() + Duration::from_secs(20);
        while !Podman::answers(self) {
            if Instant::now() >= until {
                return Err(fix("the apps' user has no D-Bus session"));
            }
            if self.stop.wait(Duration::from_millis(200)) {
                return Err("stopping".into());
            }
        }
        Ok(())
    }

    /// Nothing is to run. True when that is all there is to do: here the
    /// apps' user stays up, ready.
    pub fn resting(&mut self) -> Result<bool, String> {
        Ok(false)
    }

    /// Only a Mac's Linux starts again beside the agent.
    pub fn restarted(&self) -> bool {
        false
    }

    /// Whether what runs can be asked to end: its manager is there.
    pub fn answers(&self) -> bool {
        let bus = |a: Account| format!("/run/user/{}/bus", a.uid);
        (self.account).is_some_and(|a| UnixStream::connect(bus(a)).is_ok())
    }

    /// Nothing of the apps' user runs, or starts again. Its manager is asked
    /// first; what does not end is ended.
    pub fn end(&mut self) -> Result<(), String> {
        let Some(a) = self.account else {
            return Ok(());
        };
        if Path::new("/var/lib/systemd/linger").join(USER).exists() {
            tool("loginctl", &["disable-linger", USER])?;
        }
        let gone = |limit: u64| {
            let until = Instant::now() + Duration::from_secs(limit);
            let runtime = PathBuf::from(format!("/run/user/{}", a.uid));
            while runtime.exists() || super::runs(|p| super::uid_of_process(p) == Some(a.uid)) {
                if Instant::now() >= until {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            true
        };
        if gone(20) {
            return Ok(());
        }
        let slice = format!("user-{}.slice", a.uid);
        let _ = tool("systemctl", &["kill", "--signal=KILL", &slice]);
        let _ = tool("systemctl", &["stop", &slice]);
        if gone(20) {
            return Ok(());
        }
        Err(format!("programs of {USER} still run"))
    }

    /// What the apps kept in the Daedalus folder, gone.
    pub fn remove(&mut self) -> Result<(), String> {
        self.end()?;
        for dir in [HOME, FILES, HANDOVER, CACHE, APPS, BASE] {
            gone(dir)?;
        }
        self.left_outside();
        cni_gone();
        Ok(())
    }

    /// What podman leaves outside its own folders, by whose it is.
    pub fn left_outside(&self) {
        let Some(a) = self.account else {
            return;
        };
        for dir in ["/dev/shm", "/tmp", "/var/tmp"] {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let theirs = std::fs::symlink_metadata(e.path());
                if theirs.is_ok_and(|m| std::os::unix::fs::MetadataExt::uid(&m) == a.uid) {
                    let _ = wipe::all(&e.path());
                }
            }
        }
    }

    /// Everything made here is about to go.
    pub fn leave(&mut self) {
        self.leaving = true;
    }

    /// With nothing left to run, the apps' user stops and podman's store
    /// goes. The user stays, for its folders.
    pub fn rest(&mut self) -> Result<(), String> {
        self.end()?;
        for dir in [HOME, FILES, HANDOVER] {
            gone(dir)?;
        }
        cni_gone();
        Ok(())
    }

    /// Daedalus leaves this computer (remove/): the folders are its list's.
    pub fn depart(&mut self, _keep: bool) -> Result<(), String> {
        self.end()?;
        self.left_outside();
        Ok(())
    }

    /// A command as the apps' user, in its own manager's reach.
    fn as_user(&self, name: &str) -> Result<Command, String> {
        let a = self.account.ok_or("the apps' user is not there")?;
        let path = locate(name).ok_or_else(|| format!("no `{name}` on this machine"))?;
        let mut cmd = Command::new(path);
        let runtime = format!("/run/user/{}", a.uid);
        // `uid` drops the service's other groups with it.
        cmd.uid(a.uid)
            .gid(a.gid)
            .current_dir("/")
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin")
            .env("HOME", HOME)
            .env(
                "DBUS_SESSION_BUS_ADDRESS",
                format!("unix:path={runtime}/bus"),
            )
            .env("XDG_RUNTIME_DIR", runtime);
        Ok(cmd)
    }

    /// A command as a unit of the apps' user; its stdout.
    fn in_a_unit(&self, unit: &str, command: &[String], limit: Duration) -> Result<String, String> {
        let mut cmd = self.as_user("systemd-run")?;
        cmd.args(unit_args(unit, command, limit));
        // Longer than the unit's own limit, which ends it properly.
        let ran = self.follow(cmd, limit + Duration::from_secs(10));
        if ran.is_err() && self.stopping() {
            // Given up, not ended: the unit would go on by itself.
            if let Ok(mut cmd) = self.as_user("systemctl") {
                cmd.args(["--user", "--no-block", "stop", unit]);
                let _ = exec::stdout_or(cmd, Duration::from_secs(5), Text::Lossy);
            }
        }
        ran
    }

    /// `cmd` to its end on a thread, given up when the service stops or the
    /// switch goes off.
    fn follow(&self, cmd: Command, limit: Duration) -> Result<String, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("podman".into())
            .spawn(move || {
                let _ = tx.send(exec::stdout_or(cmd, limit, Text::Lossy));
            })
            .map_err(|e| e.to_string())?;
        loop {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(r) => return r.map_err(|e| e.to_string()),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if self.stopping() => {
                    return Err("stopped".into())
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}

/// The apps' manager, started again if it is gone: nothing else does. All it
/// ran ended with it, and podman learns that as it does after a boot, from
/// what it notes in `/run/user` not being there.
fn manager_again(uid: u32) -> Result<(), String> {
    let manager = format!("user@{uid}.service");
    let now = tool(
        "systemctl",
        &["show", "--property=ActiveState", "--value", &manager],
    )?;
    if !matches!(now.trim(), "failed" | "inactive") {
        return Ok(());
    }
    tracing::info!(was = now.trim(), "containers: the apps' manager is started");
    tool(
        "systemctl",
        &["stop", &format!("user-runtime-dir@{uid}.service")],
    )?;
    tool("systemctl", &["start", &manager]).map(|_| ())
}

/// The transient unit a command is, and what follows it.
fn unit_args(unit: &str, command: &[String], limit: Duration) -> Vec<String> {
    let mut all = vec![
        "--user".into(),
        "--quiet".into(),
        "--pipe".into(),
        "--wait".into(),
        "--collect".into(),
        format!("--unit={unit}"),
        // What it leaves running is the container.
        "--property=KillMode=process".into(),
        format!("--property=RuntimeMaxSec={}", limit.as_secs()),
        "--".into(),
    ];
    // The manager reads `$NAME` in a command; `$$` is one `$`.
    all.extend(command.iter().map(|a| a.replace('$', "$$")));
    all
}

/// The mount `path` is in, whether or not the path is there. Of two on one
/// mount point the later covers the other.
fn mount_of<'a>(mounts: &'a [Mount], path: &str) -> Option<&'a Mount> {
    mounts
        .iter()
        .filter(|m| Path::new(path).starts_with(&m.mount_point))
        .max_by_key(|m| m.mount_point.len())
}

/// The ID of the file system on a device; what is mounted where it has none
/// (a ZFS dataset, a share), as nix/platform/assets/disk-is-here.sh reads it.
fn disk_id(source: &str) -> String {
    let named = std::fs::canonicalize(source).ok().and_then(|device| {
        std::fs::read_dir("/dev/disk/by-uuid")
            .ok()?
            .flatten()
            .find(|e| std::fs::canonicalize(e.path()).is_ok_and(|to| to == device))
            .map(|e| e.file_name().to_string_lossy().into_owned())
    });
    named.unwrap_or_else(|| source.into())
}

impl Machine for Podman {
    fn ready(&mut self) -> Result<Ready, String> {
        let info = self
            .podman(&["info".into(), "--format=json".into()], None, TOOL)
            .map_err(|e| format!("podman does not run rootless here: {e}"))?;
        let id = self.account.ok_or("the apps' user is not there")?.uid;
        let manager = format!("/sys/fs/cgroup/user.slice/user-{id}.slice/user@{id}.service");
        let controllers = std::fs::read_to_string(format!("{manager}/cgroup.controllers"));
        judge(&info, &controllers.unwrap_or_default())
    }

    fn podman(
        &mut self,
        args: &[String],
        env: Option<&str>,
        limit: Duration,
    ) -> Result<String, String> {
        if self.stop.is_stopped() {
            return Err("stopping".into());
        }
        let podman = locate("podman").ok_or("podman is not installed")?;
        let id = mint_id();
        let mut args = args.to_vec();
        let handed = match env {
            None => None,
            Some(text) => {
                let a = self.account.ok_or("the apps' user is not there")?;
                let file = PathBuf::from(HANDOVER).join(&id);
                write_atomic(&file, text.as_bytes(), Access::Private)
                    .and_then(|()| std::os::unix::fs::chown(&file, Some(a.uid), Some(a.gid)))
                    .map_err(|e| format!("the secrets were not handed over: {e}"))?;
                args.insert(1, format!("--env-file={}", file.display()));
                Some(file)
            }
        };
        let pulls = args.first().is_some_and(|a| a == "pull");
        let mut command = vec![podman.display().to_string(), "--log-level=error".into()];
        command.extend(args);
        let ran = self.in_a_unit(&format!("daedalus-podman-{id}"), &command, limit);
        if let Some(file) = handed {
            let _ = std::fs::remove_file(file);
        }
        if pulls && ran.is_ok() {
            // Podman takes an image for whole that a power cut left with empty files.
            // SAFETY: it takes nothing and cannot fail.
            unsafe { libc::sync() };
        }
        ran
    }

    fn alive(&self, pid: u32) -> bool {
        Path::new(&format!("/proc/{pid}")).exists()
    }

    fn root(&self) -> String {
        BASE.into()
    }

    fn files(&self) -> String {
        FILES.into()
    }

    fn private(&self) -> String {
        PRIVATE.into()
    }

    fn places(&mut self) -> Result<Places, String> {
        places()
    }

    fn save_places(&mut self, places: &Places) -> Result<(), String> {
        save_places(places)
    }

    fn disk(&mut self, path: &str) -> Option<String> {
        let mounts = mountinfo(&std::fs::read_to_string("/proc/self/mountinfo").ok()?);
        mount_of(&mounts, path).map(|m| disk_id(&m.source))
    }

    fn mounted_in(&mut self, path: &str) -> Option<String> {
        let mounts = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
        let at = crate::remove::wipe::mounted_in(&mounts, Path::new(path))?;
        Some(at.display().to_string())
    }

    fn look(&mut self, path: &str) -> Look {
        look_at(Path::new(path))
    }

    fn host_id(&mut self, inside: u32) -> Result<u32, String> {
        let a = self.account.ok_or("the apps' user is not there")?;
        if inside > IDS {
            return Err(format!("{inside} is not an ID a container has here"));
        }
        if inside == 0 {
            return Ok(a.uid);
        }
        let from = std::fs::read_to_string("/etc/subuid")
            .ok()
            .and_then(|t| range_of(&t))
            .ok_or("the apps' user has no IDs to give")?;
        Ok(from + inside - 1)
    }

    fn wrote(&mut self, container: &str) -> Result<String, String> {
        let podman = locate("podman").ok_or("podman is not installed")?;
        let command = [
            "/bin/sh",
            "-c",
            // An app says why it stops on either.
            "exec \"$0\" logs --tail=20 \"$1\" 2>&1",
            &podman.display().to_string(),
            container,
        ];
        let unit = format!("daedalus-podman-{}", mint_id());
        self.in_a_unit(&unit, &command.map(String::from), TOOL)
    }

    fn write_file(&mut self, path: &str, text: &str) -> Result<(), String> {
        if std::fs::read(path).is_ok_and(|there| there == text.as_bytes()) {
            return Ok(());
        }
        write_atomic(Path::new(path), text.as_bytes(), Access::Mode(0o644))
            .map_err(|e| format!("{path}: {e}"))
    }

    fn keep_files(&mut self, paths: &BTreeSet<String>) {
        for dir in [FILES, PRIVATE] {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if !paths.contains(&e.path().display().to_string()) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }

    fn save(&mut self, state: &State) -> Result<(), String> {
        save(state)
    }

    fn written(&mut self) -> Result<(), String> {
        // The disks the apps have folders on, not every disk there is.
        let picked = places()?;
        let picked = picked
            .values()
            .flat_map(|f| f.values())
            .map(|p| p.at.as_str());
        for at in std::iter::once(BASE).chain(picked) {
            let Ok(dir) = std::fs::File::open(at) else {
                continue;
            };
            // SAFETY: an open file, only read by the call.
            if unsafe { libc::syncfs(dir.as_raw_fd()) } != 0 {
                let e = std::io::Error::last_os_error();
                return Err(format!("what the apps wrote is not on the disk: {at}: {e}"));
            }
        }
        Ok(())
    }

    fn secret(&mut self, app: &str, name: &str) -> Result<Option<String>, String> {
        secret(app, name)
    }

    fn mint(&mut self, app: &str, name: &str, variable: &str) -> Result<(), String> {
        mint_secret(app, name, variable)
    }

    fn made(&mut self, app: &str, name: &str) -> Option<String> {
        made(app, name)
    }

    fn note_made(&mut self, app: &str, name: &str) -> Result<(), String> {
        note_made(app, name)
    }

    fn secret_path(&self, app: &str, name: &str) -> String {
        secret_path(app, name)
    }

    fn left(&mut self, app: &str) -> Result<(), String> {
        crate::node::orders::left(app)
    }

    fn with_secrets(&mut self) -> Vec<String> {
        with_secrets()
    }

    fn forget_secrets(&mut self, app: &str) -> Result<(), String> {
        forget_secrets(app)
    }

    fn answers(&mut self, at: &str, path: &str) -> bool {
        answers(at, path)
    }

    fn sleep(&mut self, time: Duration) {
        self.stop.wait(time);
    }

    fn stopping(&self) -> bool {
        self.stop.is_stopped() || (!self.leaving && !switched_on())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_free_range_is_past_everybody_s() {
        assert_eq!(free_ids(""), 100_000);
        assert_eq!(free_ids("alice:100000:65536\n"), 165_536);
        // The two files name the same ranges, in any order, and may leave a gap.
        let two = "bob:165536:65536\nalice:100000:65536\n\nalice:100000:65536\n";
        assert_eq!(free_ids(two), 231_072);
        assert_eq!(free_ids("alice:524288:65536\n"), 100_000);
        assert_eq!(free_ids("low:1000:1\nalice:120000:10\n"), 120_010);
    }

    #[test]
    fn the_apps_user_is_found_by_its_whole_name() {
        let text = "root:x:0:0::/root:/bin/sh\ndaedalus-apps2:x:5:5::/:/x\n\
                    daedalus-apps:x:998:997::/var/lib/daedalus-apps/home:/usr/sbin/nologin\n";
        assert_eq!(account_in(text), Some(Account { uid: 998, gid: 997 }));
        assert_eq!(account_in("daedalus-apps2:x:5:5::/:/x\n"), None);
        // Only the one that was made here is ever removed.
        assert!(is_ours(text));
        assert!(!is_ours("daedalus-apps:x:998:997::/home/ana:/bin/sh\n"));
        assert!(!is_ours(""));
        let sub = "ana:100000:65536\ndaedalus-apps:165536:65536\ndaedalus-apps2:9:9\n";
        assert_eq!(ranges(sub), ["165536-231071"]);
    }

    #[test]
    fn a_dollar_stays_a_dollar() {
        let args = ["run".to_string(), "--env=A=$HOME".to_string()];
        let all = unit_args("u", &args, TOOL);
        assert_eq!(all.last().unwrap(), "--env=A=$$HOME");
        assert!(all.contains(&"--property=KillMode=process".to_string()));
    }

    #[test]
    fn a_podman_that_cannot_is_told_why() {
        let info = |rootless: bool, network: &str| {
            format!(
                r#"{{"host":{{"arch":"amd64","cgroupVersion":"v2","networkBackend":"{network}",
                "security":{{"rootless":{rootless}}},"other":1}},"version":{{"Version":"4.3.1"}}}}"#
            )
        };
        let ready = judge(&info(true, "netavark"), "cpu memory pids\n").unwrap();
        assert_eq!(ready.architecture, "amd64");
        assert_eq!(ready.controllers, ["cpu", "memory", "pids"]);
        let no = |i: String| judge(&i, "").unwrap_err();
        assert!(no(info(false, "netavark")).contains("rootless"));
        assert!(no(info(true, "cni")).contains("netavark"));
    }

    #[test]
    fn a_path_is_on_the_mount_nearest_to_it() {
        let text = "\
            21 1 8:2 / / rw - ext4 /dev/sda2 rw\n\
            30 21 8:17 / /mnt/films rw - ext4 /dev/sdb1 rw\n\
            31 21 0:50 / /mnt/tank rw - zfs tank/books rw\n";
        let mounts = mountinfo(text);
        let of = |p: &str| mount_of(&mounts, p).unwrap().source.as_str();
        assert_eq!(of("/mnt/films/not/there"), "/dev/sdb1");
        assert_eq!(of("/mnt/films"), "/dev/sdb1");
        // Beside it, not in it; and gone, its folder is the system's disk.
        assert_eq!(of("/mnt/films2"), "/dev/sda2");
        assert_eq!(mount_of(&mounts[..1], "/mnt/films").unwrap().dev, "8:2");
        assert_eq!(disk_id(of("/mnt/tank/a")), "tank/books");
    }
}
