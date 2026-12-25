//! The small Linux a Mac runs its apps in: brought, started, updated and
//! removed here. What runs it is a program of its own beside this one
//! (agent/macos/linux/helper.swift), spoken to by the commands its header
//! lists and by nothing else.
//!
//! **Where.** `<data>/linux/`:
//!
//! - `images/<sha256>/`: `kernel`, `initrd` and `root.img`, as downloaded and
//!   checked. Never written to: a start is from a copy.
//! - `image.json`: which of them runs, and which ran before.
//! - `machine.json`, `job.plist`: what is wanted of the machine, and its job.
//! - `own/`: the operator's, who the machine runs as. `data.img` is the disk
//!   with all the apps have, which nothing here replaces.
//!
//! **One image, by its fingerprint** (agent/macos/linux/pin.json, in this program).
//! Another fingerprint is another image, whole. One that does not come up is
//! refused for good and the one before it runs again; that one stays on the disk, so
//! going back to an older agent needs no download either.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::core::paths::data_dir;
use crate::exec::{self, Text};
use crate::node::containers::calls::{Call, Hello, LONGEST, PROTOCOL};
use crate::node::containers::Ready;
use crate::util::{write_atomic, Access};

/// helper.swift has the same number: a change of the program that a running
/// one must not outlive raises both.
const REVISION: u32 = 2;
/// helper.swift's `folderPlaces`: how many folders may be shared.
const PLACES: usize = 16;
/// The oldest macOS it is offered on.
const MACOS: u64 = 26;
const GB: u64 = 1 << 30;
/// The first time, for the image, the apps' own images and what they keep.
const FREE: u64 = 20 * GB;
/// Every other time.
const FREE_AGAIN: u64 = 2 * GB;
/// How long a Linux has to answer once it is started.
const UP: Duration = Duration::from_secs(90);
/// A clean stop: helper.swift's own limit and more.
const DOWN: Duration = Duration::from_secs(180);
const QUICK: Duration = Duration::from_secs(20);
/// Its apps' user up and its podman asked.
const SETUP: Duration = Duration::from_secs(60);

// ── can this Mac ──────────────────────────────────────────────────────────

struct Mac {
    apple_silicon: bool,
    /// False inside a virtual machine that cannot hold another.
    virtualization: bool,
    macos: String,
    memory: u64,
    free: u64,
    /// The apps' disk is here already.
    again: bool,
}

/// Why this Mac cannot run apps, in one sentence for a person.
fn judge(m: &Mac) -> Result<(), String> {
    let gb = |b: u64| b / GB;
    let major = m.macos.split('.').next().and_then(|v| v.parse().ok());
    let need = if m.again { FREE_AGAIN } else { FREE };
    Err(if !m.apple_silicon {
        "Apps need a Mac with Apple silicon, and this one has an Intel processor.".into()
    } else if major.is_none_or(|v: u64| v < MACOS) {
        format!(
            "Update macOS to run apps here: they need macOS {MACOS}, and this Mac has {}.",
            m.macos
        )
    } else if !m.virtualization {
        "This Mac cannot run apps, because macOS does not let it run a small Linux.".into()
    } else if m.memory < 8 * GB {
        format!(
            "Apps need a Mac with 8 GB of memory, and this one has {} GB.",
            gb(m.memory)
        )
    } else if m.free < need {
        format!(
            "Apps need {} GB of free disk, and this Mac has {} GB.",
            gb(need),
            gb(m.free)
        )
    } else {
        return Ok(());
    })
}

fn sysctl_on(name: &str) -> bool {
    super::stdout_of("/usr/sbin/sysctl", &["-n", name]).trim() == "1"
}

fn free_at(path: &Path) -> u64 {
    use std::os::unix::ffi::OsStrExt;
    let Some(c) = path
        .ancestors()
        .find(|p| p.exists())
        .and_then(|p| std::ffi::CString::new(p.as_os_str().as_bytes()).ok())
    else {
        return 0;
    };
    // SAFETY: `c` ends in a zero and `fs` is a plain struct the call fills.
    unsafe {
        let mut fs: libc::statfs = std::mem::zeroed();
        if libc::statfs(c.as_ptr(), &mut fs) != 0 {
            return 0;
        }
        fs.f_bavail.saturating_mul(u64::from(fs.f_bsize))
    }
}

/// Before anything is downloaded or started.
pub fn able() -> Result<(), String> {
    let d = home();
    judge(&Mac {
        apple_silicon: sysctl_on("hw.optional.arm64"),
        virtualization: sysctl_on("kern.hv_support"),
        macos: super::os_version(),
        memory: super::memory_bytes().unwrap_or(0),
        free: free_at(&d),
        again: d.join("own/data.img").exists(),
    })
}

/// A quarter of the Mac's memory, between 2 and 4 GB: what a Linux has used
/// counts as used until it stops, so it is never much.
pub fn memory_mb(mac: u64) -> u64 {
    (mac / GB / 4).clamp(2, 4) * 1024
}

// ── the image ─────────────────────────────────────────────────────────────

/// What agent/macos/linux/image.sh writes beside the image.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    /// None until it is published.
    url: Option<String>,
    sha256: String,
    size: u64,
    /// On the disk.
    unpacked: u64,
    protocol: u32,
}

const PIN: &str = include_str!("../../../macos/linux/pin.json");

/// This agent's image, or the one a developer names in `<data>/linux-pin.json`.
fn pin() -> Result<Pin, String> {
    let text = match std::fs::read_to_string(data_dir().join("linux-pin.json")) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => PIN.into(),
        Err(e) => return Err(format!("linux-pin.json: {e}")),
    };
    let p: Pin = serde_json::from_str(&text).map_err(|e| format!("the Linux's pin: {e}"))?;
    if p.sha256.len() != 64 || !p.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("the Linux's pin has no fingerprint".into());
    }
    Ok(p)
}

/// Which image runs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Images {
    current: Option<String>,
    /// It came up at least once.
    works: bool,
    previous: Option<String>,
    /// The last one that did not come up.
    refused: Option<String>,
}

impl Images {
    /// Take `sha`; false when it runs already, or was refused and another runs.
    fn take(&mut self, sha: &str) -> bool {
        if self.current.as_deref() == Some(sha)
            || (self.refused.as_deref() == Some(sha) && self.current.is_some())
        {
            return false;
        }
        let was = self.current.replace(sha.into());
        // One that never worked is nothing to go back to.
        if self.works {
            self.previous = was;
        }
        self.works = false;
        true
    }

    /// The current one did not come up: true when there is one to go back to.
    fn back(&mut self) -> bool {
        if self.works || self.previous.is_none() {
            return false;
        }
        self.refused = std::mem::replace(&mut self.current, self.previous.take());
        self.works = true;
        true
    }
}

/// `r` into `to`, its size and SHA-256; given up when `stopping` says so.
fn hash(
    r: &mut impl Read,
    mut to: impl Write,
    stopping: &dyn Fn() -> bool,
) -> std::io::Result<(u64, String)> {
    let (mut h, mut size, mut buf) = (Sha256::new(), 0, vec![0; 1 << 20]);
    loop {
        if stopping() {
            return Err(std::io::Error::other("it was given up"));
        }
        let n = r.read(&mut buf)?;
        if n == 0 {
            return Ok((size, hex::encode(h.finalize())));
        }
        h.update(&buf[..n]);
        to.write_all(&buf[..n])?;
        size += n as u64;
    }
}

/// Download `pin`'s image, check it and unpack it into `images`.
fn fetch(pin: &Pin, images: &Path, stopping: &dyn Fn() -> bool) -> Result<(), String> {
    let url = pin
        .url
        .as_deref()
        .ok_or("this version of the agent has no Linux for apps yet")?;
    if pin.protocol != PROTOCOL {
        return Err("the Linux this agent names is for another version of it".into());
    }
    let e = |e: std::io::Error| format!("the Linux for apps was not kept: {e}");
    let new = images.join("new");
    let _ = std::fs::remove_dir_all(&new);
    std::fs::create_dir_all(&new).map_err(e)?;
    tracing::info!(url, size = pin.size, "containers: downloading the Linux");
    let got = crate::http::downloads()
        .get(url)
        .call()
        .map_err(|e| format!("the Linux for apps was not downloaded: {e}"))?;
    let until = Instant::now() + Duration::from_secs(45 * 60);
    let given_up = || stopping() || Instant::now() > until;
    let file = new.join("download");
    let out = std::fs::File::create(&file).map_err(e)?;
    // One byte more than it should have, to see that it has more.
    let (size, sha) = hash(&mut got.into_reader().take(pin.size + 1), &out, &given_up)
        .map_err(|e| format!("the Linux for apps was not downloaded whole: {e}"))?;
    if size != pin.size || sha != pin.sha256 {
        let _ = std::fs::remove_dir_all(&new);
        return Err(
            "the Linux that was downloaded is not the one this agent names; it was thrown away"
                .into(),
        );
    }
    let mut tar = Command::new("/usr/bin/tar");
    tar.arg("-xf").arg(&file).arg("-C").arg(&new);
    tar.args(["kernel", "initrd", "root.img"]);
    exec::stdout_or(tar, Duration::from_secs(600), Text::Lossy)
        .map_err(|e| format!("the Linux for apps was not unpacked: {e}"))?;
    std::fs::remove_file(&file).map_err(e)?;
    for f in ["kernel", "initrd", "root.img"] {
        let f = std::fs::File::open(new.join(f)).map_err(e)?;
        f.set_permissions(std::fs::Permissions::from_mode(0o644))
            .and_then(|()| f.sync_all())
            .map_err(e)?;
    }
    std::fs::rename(&new, images.join(&pin.sha256)).map_err(e)
}

// ── the machine ───────────────────────────────────────────────────────────

/// `machine.json`: helper.swift's `Wanted`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Wanted {
    label: String,
    app: String,
    cpus: usize,
    memory_mb: u64,
    image: String,
    data_gb: u64,
    caching: String,
    sync: String,
    folders: BTreeMap<String, String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Seen {
    running: bool,
    revision: u32,
    taken: Vec<u16>,
}

/// Why a call has no answer.
#[derive(Debug, PartialEq)]
pub enum Off {
    /// Nothing is there to ask: nothing was done.
    NotThere,
    Said(String),
}

impl From<Off> for String {
    fn from(o: Off) -> String {
        match o {
            Off::NotThere => "the small Linux that runs apps is off".into(),
            Off::Said(why) => why,
        }
    }
}

fn home() -> PathBuf {
    data_dir().join("linux")
}

/// Each folder at a place of its own. One that has a place keeps it, because
/// an app may have it open.
fn at_places(
    was: &BTreeMap<String, String>,
    folders: &BTreeSet<String>,
) -> Result<BTreeMap<String, String>, String> {
    let mut at = was.clone();
    at.retain(|_, path| folders.contains(path));
    for path in folders {
        if at.values().any(|p| p == path) {
            continue;
        }
        let free = (0..PLACES)
            .map(|n| format!("folder{n}"))
            .find(|n| !at.contains_key(n))
            .ok_or_else(|| {
                format!("apps on a Mac can use {PLACES} folders you picked, and no more")
            })?;
        at.insert(free, path.clone());
    }
    Ok(at)
}

/// The machine's launchd job; a development run has one of its own.
fn label() -> String {
    let own = format!("{}-linux", daedalus_names::MAC_SERVICE);
    match std::env::var_os(crate::core::paths::DATA_DIR_ENV) {
        Some(d) if !d.is_empty() => {
            let sha = hex::encode(Sha256::digest(d.to_string_lossy().as_bytes()));
            format!("{own}.{}", &sha[..16])
        }
        _ => own,
    }
}

pub struct Linux {
    dir: PathBuf,
}

impl Linux {
    pub fn new() -> Self {
        Self { dir: home() }
    }

    /// Anything of it is on this Mac but the disk with the data.
    pub fn there(&self) -> bool {
        self.dir.join("images").exists()
    }

    /// An image was downloaded whole: it may have run.
    pub fn brought(&self) -> bool {
        self.dir.join("image.json").exists()
    }

    /// It was started, and not stopped since.
    pub fn running(&self) -> bool {
        self.dir.join("job.plist").exists()
    }

    /// When the one that runs was started: it makes its socket anew.
    pub fn start_of(&self) -> Option<SystemTime> {
        let socket = std::fs::metadata(self.dir.join("own/calls.sock"));
        socket.and_then(|m| m.modified()).ok()
    }

    fn helper(&self, what: &str, more: &[String], limit: Duration) -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe = exe.with_file_name(format!("{}-linux", daedalus_names::SERVICE));
        let mut cmd = Command::new(exe);
        cmd.arg(what).arg(&self.dir).args(more);
        exec::stdout_or(cmd, limit, Text::Lossy).map_err(|e| match e {
            exec::Failed::Exit(_, why) if !why.is_empty() => why,
            e => format!("the program that runs the small Linux: {e}"),
        })
    }

    fn seen(&self, text: &str) -> Seen {
        serde_json::from_str(text).unwrap_or_default()
    }

    fn images(&self) -> Result<Images, String> {
        match std::fs::read(self.dir.join("image.json")) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("image.json: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Images::default()),
            Err(e) => Err(format!("image.json: {e}")),
        }
    }

    fn write(&self, name: &str, v: &impl Serialize) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
        write_atomic(&self.dir.join(name), &text, Access::Mode(0o644))
            .map_err(|e| format!("{name}: {e}"))
    }

    /// The directory, and in it the one of the person the machine runs as.
    fn make(&self) -> Result<(), String> {
        let e = |e: std::io::Error| format!("{}: {e}", self.dir.display());
        std::fs::create_dir_all(self.dir.join("images")).map_err(e)?;
        let own = self.dir.join("own");
        if !own.exists() {
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(&own)
                .map_err(e)?;
            if super::own_uid() == Some(0) {
                let who = super::operator_uid().ok_or(
                    "nobody is named as the one this Mac's agent serves: install it again",
                )?;
                std::os::unix::fs::lchown(&own, Some(who), None).map_err(e)?;
            }
        }
        Ok(())
    }

    /// The image this agent names, or the one before it when it was refused.
    /// Only to remove the apps (`leaving`), the one that is here: another is
    /// not downloaded for that.
    fn image(&self, leaving: bool, stopping: &dyn Fn() -> bool) -> Result<Images, String> {
        let mut kept = self.images()?;
        let here = |sha: &String| self.dir.join("images").join(sha).exists();
        if leaving && kept.current.as_ref().is_some_and(here) {
            return Ok(kept);
        }
        let pin = pin()?;
        if kept.take(&pin.sha256) {
            if !self.dir.join("images").join(&pin.sha256).exists() {
                if stopping() {
                    return Err("stopping".into());
                }
                if free_at(&self.dir) < pin.unpacked + pin.size + GB {
                    return Err("there is no room for the Linux that runs apps".into());
                }
                fetch(&pin, &self.dir.join("images"), stopping)?;
            }
            self.write("image.json", &kept)?;
        }
        Ok(kept)
    }

    /// Up and answering, with these folders shared, and at which places; as it
    /// is when it already is.
    pub fn raise(
        &self,
        folders: &BTreeSet<String>,
        leaving: bool,
        stopping: &dyn Fn() -> bool,
    ) -> Result<BTreeMap<String, String>, String> {
        able()?;
        self.make()?;
        let mut kept = self.image(leaving, stopping)?;
        loop {
            let up = self.start(&kept, folders, leaving, stopping);
            let why = match up {
                Ok(at) => return Ok(at),
                Err(why) => why,
            };
            if stopping() || !kept.back() {
                return Err(why);
            }
            tracing::error!(error = %why, "containers: the new Linux did not come up; the one before it is started");
            self.write("image.json", &kept)?;
        }
    }

    fn start(
        &self,
        kept: &Images,
        folders: &BTreeSet<String>,
        leaving: bool,
        stopping: &dyn Fn() -> bool,
    ) -> Result<BTreeMap<String, String>, String> {
        let sha = kept.current.as_deref().ok_or("no Linux is here")?;
        let was: Option<Wanted> = std::fs::read(self.dir.join("machine.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        let empty = BTreeMap::new();
        let folders = at_places(was.as_ref().map_or(&empty, |w| &w.folders), folders)?;
        let cpus = std::thread::available_parallelism().map_or(2, usize::from);
        let wanted = Wanted {
            label: label(),
            app: super::bundle::BUNDLE_ID.into(),
            cpus: cpus.min(4),
            memory_mb: memory_mb(super::memory_bytes().unwrap_or(0)),
            image: self.dir.join("images").join(sha).display().to_string(),
            // Room it may take, not room it takes: half of what is free, once.
            data_gb: was.as_ref().map_or_else(
                || (free_at(&self.dir) / GB / 2).clamp(16, 512),
                |w| w.data_gb,
            ),
            caching: "cached".into(),
            sync: "full".into(),
            folders: folders.clone(),
        };
        let same = |w: &Wanted| {
            Wanted {
                folders: folders.clone(),
                ..w.clone()
            } == wanted
        };
        if self.running() {
            let seen = self.seen(&self.helper("state", &[], QUICK)?);
            if !was.as_ref().is_some_and(same) || (seen.running && seen.revision != REVISION) {
                self.stop()?;
            }
        }
        if was.as_ref() != Some(&wanted) {
            self.write("machine.json", &wanted)?;
        }
        self.helper("start", &[], QUICK).map_err(|e| {
            if e.contains("signed in") {
                "Apps start once you sign in to this Mac.".into()
            } else {
                e
            }
        })?;
        let until = Instant::now() + UP;
        loop {
            match self.call::<Hello>(&Call::Hello, Duration::from_secs(5), stopping) {
                // An older one knows every call that removes the apps.
                Ok(h) if h.protocol == PROTOCOL || leaving => break,
                Ok(_) => return Err("this Linux is for another version of the agent".into()),
                Err(_) if stopping() => return Err("stopping".into()),
                Err(e) if Instant::now() > until => {
                    return Err(format!(
                        "the small Linux did not start: {}",
                        String::from(e)
                    ))
                }
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
        self.call::<()>(&Call::Setup, SETUP, stopping)?;
        if !kept.works {
            // An image proves itself by its podman, not by answering.
            self.call::<Ready>(&Call::Ready, SETUP, stopping)?;
            self.works()?;
        }
        Ok(folders)
    }

    /// The current image came up whole: the ones nothing goes back to go.
    fn works(&self) -> Result<(), String> {
        let mut kept = self.images()?;
        if !kept.works {
            kept.works = true;
            self.write("image.json", &kept)?;
        }
        let used = [&kept.current, &kept.previous];
        for e in std::fs::read_dir(self.dir.join("images"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = e.file_name().to_string_lossy().into_owned();
            if !used.contains(&&Some(name)) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
        Ok(())
    }

    /// These ports of 127.0.0.1, and no others, lead to the apps.
    pub fn forward(&self, ports: impl Iterator<Item = u16>) -> Result<(), String> {
        let ports: Vec<String> = ports.map(|p| p.to_string()).collect();
        let seen = self.seen(&self.helper("forward", &ports, QUICK)?);
        match seen.taken.first() {
            Some(p) => Err(format!("another program on this Mac uses the port {p}")),
            None => Ok(()),
        }
    }

    pub fn stop(&self) -> Result<(), String> {
        if self.running() {
            self.helper("stop", &[], DOWN)?;
            std::fs::remove_file(self.dir.join("job.plist")).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Stopped, and all of it gone but the disk with the data.
    pub fn keep_data(&self) -> Result<(), String> {
        self.stop()?;
        let e = |e: std::io::Error| format!("the Linux was not all removed: {e}");
        for f in std::fs::read_dir(self.dir.join("own"))
            .map_err(e)?
            .flatten()
        {
            if f.file_name() != "data.img" {
                std::fs::remove_file(f.path()).map_err(e)?;
            }
        }
        if self.brought() {
            std::fs::remove_file(self.dir.join("image.json")).map_err(e)?;
        }
        std::fs::remove_dir_all(self.dir.join("images")).map_err(e)
    }

    pub fn remove(&self) -> Result<(), String> {
        if self.dir.join("machine.json").exists() {
            self.helper("remove", &[], DOWN)?;
        }
        match std::fs::remove_dir_all(&self.dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{}: {e}", self.dir.display()))
            }
            _ => Ok(()),
        }
    }

    // ── a call ────────────────────────────────────────────────────────────

    pub fn call<T: DeserializeOwned>(
        &self,
        call: &Call,
        limit: Duration,
        stopping: &dyn Fn() -> bool,
    ) -> Result<T, Off> {
        let c = UnixStream::connect(self.dir.join("own/calls.sock")).map_err(|_| Off::NotThere)?;
        ask(c, call, limit, stopping)
    }
}

/// One call over `c`, given up at the limit or when `stopping` says so: the
/// Linux ends what it does for a caller that left.
fn ask<T: DeserializeOwned>(
    c: UnixStream,
    call: &Call,
    limit: Duration,
    stopping: &dyn Fn() -> bool,
) -> Result<T, Off> {
    let said = |e: String| Off::Said(e);
    let lost = || said("the small Linux that runs apps went away".into());
    let mut line = serde_json::to_vec(call).map_err(|e| said(e.to_string()))?;
    line.push(b'\n');
    (&c).write_all(&line).map_err(|_| lost())?;
    c.set_read_timeout(Some(Duration::from_millis(500)))
        .map_err(|e| said(e.to_string()))?;
    let until = Instant::now() + limit;
    let mut read = BufReader::new(c.take(LONGEST));
    let mut answer = Vec::new();
    loop {
        match read.read_until(b'\n', &mut answer) {
            Ok(_) if answer.last() == Some(&b'\n') => break,
            Ok(_) => return Err(lost()),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if stopping() {
                    return Err(said("stopped".into()));
                }
                if Instant::now() > until {
                    return Err(said("no answer in time".into()));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Err(lost()),
        }
    }
    serde_json::from_slice::<Result<T, String>>(&answer)
        .map_err(|e| said(format!("the small Linux answered: {e}")))?
        .map_err(said)
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
