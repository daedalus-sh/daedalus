//! Podman for the apps' own user (node/containers/): the user made and its
//! manager kept up, every command run inside that manager, and why the
//! machine cannot when it cannot.
//!
//! The service is root and the containers must not be: each command is a
//! transient unit of `daedalus-apps`' systemd, so what it leaves running
//! (conmon, the network's helpers) is that user's and outlives the agent.

use std::collections::BTreeSet;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use daedalus_plan::places::Places;
use serde::Deserialize;

use crate::exec::{self, locate, Text};
use crate::node::containers::{
    made, note_made, places, put_secret, save, save_places, secret, secret_path, switched_on, Look,
    Machine, Ready, State,
};
use crate::telemetry::parse::linux_sys::{mountinfo, Mount};
use crate::util::{mint_id, write_atomic, Access, Shutdown};

pub const SUPPORTED: bool = true;

const USER: &str = "daedalus-apps";
/// The Daedalus folder.
const BASE: &str = "/var/lib/daedalus-apps";
/// The shelves of the Daedalus folder that hold the apps' own
/// (plan/src/places.rs): what is kept, and what is made again.
const APPS: &str = "/var/lib/daedalus-apps/apps";
const CACHE: &str = "/var/lib/daedalus-apps/cache";
const FILES: &str = "/var/lib/daedalus-apps/files";
const HOME: &str = "/var/lib/daedalus-apps/home";
/// Where a run's secrets wait for podman to read them: memory, not a disk.
const HANDOVER: &str = "/run/daedalus-agent-containers";
/// The apps' files that have one in them.
const PRIVATE: &str = "/run/daedalus-agent-containers/files";

/// Podman 4 mounts over this where the apps' networks are, or over the first
/// directory above it that is there: `/var/lib`, and its own store with it.
const CNI: &str = "/var/lib/cni";

/// The IDs a container can hold, the same count as podman's own default.
const IDS: u32 = 65536;
/// The oldest podman whose answers this reads (Debian 12's).
const OLDEST: (u32, u32) = (4, 3);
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

fn tool(name: &str, args: &[&str]) -> Result<String, String> {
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

/// How to install what is missing, for the distributions it is known for.
fn install_words(os: &std::collections::HashMap<String, String>) -> &'static str {
    let like = format!(
        " {} {} ",
        os.get("ID").map_or("", String::as_str),
        os.get("ID_LIKE").map_or("", String::as_str)
    );
    if like.contains(" debian ") || like.contains(" ubuntu ") {
        "sudo apt install -y podman uidmap slirp4netns passt aardvark-dns dbus-user-session"
    } else if like.contains(" fedora ") {
        "sudo dnf install -y podman"
    } else {
        "install podman, newuidmap and a D-Bus user session"
    }
}

fn fix(what: &str) -> String {
    format!("{what}. Run: {}", install_words(&super::os_release()))
}

/// The parts of `podman info` this needs.
#[derive(Deserialize)]
struct Info {
    host: Host,
    version: Version,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Host {
    arch: String,
    cgroup_version: String,
    #[serde(default)]
    network_backend: String,
    security: Security,
}
#[derive(Deserialize)]
struct Security {
    rootless: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Version {
    version: String,
}

/// `podman info`, with what the apps' user may limit: podman itself says
/// what the unit it is asked from may.
fn judge(info: &str, controllers: &str) -> Result<Ready, String> {
    let i: Info = serde_json::from_str(info).map_err(|e| format!("podman info answered: {e}"))?;
    let mut parts = i.version.version.split('.').map(|p| p.parse().unwrap_or(0));
    let version = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    if version < OLDEST {
        return Err(format!(
            "podman {} is too old: it takes {}.{} or newer",
            i.version.version, OLDEST.0, OLDEST.1
        ));
    }
    if !i.host.security.rootless {
        return Err("podman does not run rootless here".into());
    }
    if i.host.cgroup_version != "v2" {
        return Err("this machine uses cgroups v1, where limits need root".into());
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
        if locate("podman").is_none() {
            return Err(fix("podman is not installed"));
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
            directory(CNI, (0, 0), 0o755)?;
        }

        if !Path::new("/var/lib/systemd/linger").join(USER).exists() {
            tool("loginctl", &["enable-linger", USER])?;
        }
        let bus = format!("/run/user/{}/bus", a.uid);
        let until = Instant::now() + Duration::from_secs(20);
        while !Path::new(&bus).exists() {
            if Instant::now() >= until {
                return Err(fix("the apps' user has no D-Bus session"));
            }
            if self.stop.wait(Duration::from_millis(200)) {
                return Err("stopping".into());
            }
        }
        Ok(())
    }

    /// Everything made here is about to go.
    pub fn leave(&mut self) {
        self.leaving = true;
    }

    /// With nothing left to run, the apps' user stops and podman's store
    /// goes. The user stays, for its folders.
    pub fn rest(&mut self) -> Result<(), String> {
        let Some(a) = self.account else {
            return Ok(());
        };
        if Path::new("/var/lib/systemd/linger").join(USER).exists() {
            tool("loginctl", &["disable-linger", USER])?;
        }
        let runtime = PathBuf::from(format!("/run/user/{}", a.uid));
        let until = Instant::now() + Duration::from_secs(20);
        while runtime.exists() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(200));
        }
        for dir in [HOME, FILES, HANDOVER] {
            match std::fs::remove_dir_all(dir) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!("{dir}: {e}"))
                }
                _ => {}
            }
        }
        // Only when nobody keeps anything in it.
        let _ = std::fs::remove_dir(CNI);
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

/// No symlink on the way to `path`, and what is there.
fn look_at(path: &Path) -> Look {
    let mut at = PathBuf::new();
    for part in path.components() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.is_dir() => {}
            Ok(m) if m.is_symlink() => return Look::Other("goes through a link".into()),
            Ok(_) => return Look::Other("is not a folder".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Look::Nothing,
            Err(e) => return Look::Other(format!("cannot be read: {e}")),
        }
    }
    Look::Folder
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
        if locate("podman").is_none() {
            return Err(fix("podman is not installed"));
        }
        if locate("newuidmap").is_none() || locate("newgidmap").is_none() {
            return Err(fix("podman cannot run rootless without newuidmap"));
        }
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
        let mut command = vec![podman.display().to_string(), "--log-level=error".into()];
        command.extend(args);
        let ran = self.in_a_unit(&format!("daedalus-podman-{id}"), &command, limit);
        if let Some(file) = handed {
            let _ = std::fs::remove_file(file);
        }
        ran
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

    fn look(&mut self, path: &str) -> Look {
        look_at(Path::new(path))
    }

    fn host_id(&self, inside: u32) -> Result<u32, String> {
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

    fn secret(&mut self, app: &str, name: &str) -> Result<Option<String>, String> {
        secret(app, name)
    }

    fn mint(&mut self, app: &str, name: &str, variable: &str) -> Result<(), String> {
        let value: String = (0..4).map(|_| mint_id()).collect();
        put_secret(app, name, &format!("{variable}={value}\n"))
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

    fn port_free(&mut self, port: u16) -> bool {
        std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
    }

    fn answers(&mut self, host: &str, path: &str) -> bool {
        let asked = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(5))
            .redirects(0)
            .build()
            .get(&format!("http://{host}{path}"))
            .call();
        match asked {
            Ok(_) => true,
            Err(ureq::Error::Status(code, _)) => code < 500,
            Err(_) => false,
        }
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
        let info = |version: &str, rootless: bool, cgroup: &str| {
            format!(
                r#"{{"host":{{"arch":"amd64",
                "cgroupVersion":"{cgroup}","networkBackend":"netavark",
                "security":{{"rootless":{rootless}}},"other":1}},
                "version":{{"Version":"{version}"}}}}"#
            )
        };
        let ready = judge(&info("4.3.1", true, "v2"), "cpu memory pids\n").unwrap();
        assert_eq!(ready.architecture, "amd64");
        assert_eq!(ready.controllers, ["cpu", "memory", "pids"]);
        assert!(judge(&info("3.4.4", true, "v2"), "")
            .unwrap_err()
            .contains("too old"));
        assert!(judge(&info("5.4.2", false, "v2"), "")
            .unwrap_err()
            .contains("rootless"));
        assert!(judge(&info("5.4.2", true, "v1"), "")
            .unwrap_err()
            .contains("cgroups v1"));
    }

    #[test]
    fn the_fix_is_the_distribution_s_own() {
        let os = |t: &str| crate::telemetry::parse::linux_sys::os_release(t);
        assert!(install_words(&os("ID=debian\n")).starts_with("sudo apt install"));
        assert!(install_words(&os("ID=pop\nID_LIKE=\"ubuntu debian\"\n")).starts_with("sudo apt"));
        assert!(install_words(&os("ID=fedora\n")).starts_with("sudo dnf"));
        assert!(!install_words(&os("ID=arch\n")).contains("sudo"));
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

    #[test]
    fn a_link_on_the_way_is_no_folder() {
        let dir = std::env::temp_dir().join(format!("daedalus-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("real/in")).unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
        assert_eq!(look_at(&dir.join("real/in")), Look::Folder);
        assert_eq!(look_at(&dir.join("real/none")), Look::Nothing);
        assert!(matches!(look_at(&dir.join("link/in")), Look::Other(_)));
        assert!(matches!(look_at(&dir.join("link")), Look::Other(_)));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
