//! Podman for the apps on a Mac (node/containers/): it is in the small Linux
//! that linux.rs starts, and each thing asked of it is a call to the agent
//! inside (node/containers/calls.rs). The record, the secrets, the ports and
//! the places are the Mac's, so what was meant is on disk here first, as it is on
//! a Linux machine.
//!
//! A person's folder has the same path in the Linux as on the Mac. Only one
//! that was picked for an app is ever shared, and never a home folder whole.

use std::collections::BTreeSet;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use daedalus_plan::places::Places;

use super::linux::{Linux, Off};
use crate::net::Sock;
use crate::node::containers::calls::{Call, COMES, WAITS};
use crate::node::containers::{
    answers, dir, forget_secrets, load, made, mint_secret, note_made, places, save, save_places,
    secret, secret_path, switched_on, with_secrets, Look, Machine, Ready, State, BASE, FILES,
    PRIVATE,
};
use crate::os::unix::look_at;
use crate::util::{LockExt, Shutdown};

pub const SUPPORTED: bool = true;
/// Until the first ten minutes are whole (10.5) no screen offers it; `daedalus-agent
/// containers on` does.
pub const SHOWN: bool = false;

/// A call that only looks.
const LOOK: Duration = Duration::from_secs(60);

/// An app of this Mac. `at` is its port inside the Linux, which only root and
/// the person the Linux runs as get to.
pub fn connect(at: &str) -> io::Result<Sock> {
    let port: u16 = at.parse().map_err(|_| io::ErrorKind::InvalidInput)?;
    let mut to = UnixStream::connect(super::linux::visits())?;
    to.write_all(&port.to_be_bytes())?;
    Ok(Sock::Unix(to))
}

/// The way out of an app of this Mac (calls.rs `DOOR`).
pub struct Door {
    container: String,
    port: u16,
    waits: Mutex<Option<UnixStream>>,
}

impl Door {
    pub fn open(container: &str, port: u16) -> io::Result<Self> {
        Ok(Self {
            container: container.into(),
            port,
            waits: Mutex::default(),
        })
    }

    fn ask(&self) -> io::Result<UnixStream> {
        let size = u8::try_from(self.container.len()).map_err(io::Error::other)?;
        let mut to = UnixStream::connect(super::linux::visits())?;
        to.write_all(&self.port.to_be_bytes())?;
        to.write_all(&[size])?;
        to.write_all(self.container.as_bytes())?;
        Ok(to)
    }

    /// The next that comes; None when nobody did `within`. An error: the
    /// container does not run.
    pub fn next(&self, within: Duration) -> io::Result<Option<Sock>> {
        let mut held = self.waits.lock_ok();
        let mut to = match held.take() {
            Some(to) => to,
            None => self.ask()?,
        };
        to.set_read_timeout(Some(within + Duration::from_secs(15)))?;
        let mut said = [0];
        match (to.read(&mut said)?, said[0]) {
            (1, WAITS) => {
                *held = Some(to);
                Ok(None)
            }
            (1, COMES) => {
                to.set_read_timeout(None)?;
                Ok(Some(Sock::Unix(to)))
            }
            (1, _) => Err(io::Error::other("it does not run yet")),
            _ => Err(io::Error::other(
                "the small Linux of this Mac is from before apps could ask models",
            )),
        }
    }
}

pub struct Podman {
    stop: Shutdown,
    linux: Linux,
    leaving: bool,
    /// Which start of the Linux has been set up.
    start: Option<SystemTime>,
}

/// What a person should know of apps on this Mac.
pub fn notes() -> Vec<String> {
    let gb = super::linux::memory_mb(super::memory_bytes().unwrap_or(0)) / 1024;
    vec![
        format!("Apps on this Mac use up to {gb} GB of memory together. macOS has it back when the last one is off."),
        "Apps stop while this Mac sleeps. After a restart, sign in once.".into(),
    ]
}

impl Podman {
    pub fn new(stop: Shutdown) -> Self {
        Self {
            stop,
            linux: Linux::new(),
            leaving: false,
            start: None,
        }
    }

    /// The Linux up, with the folders picked and the ports in use.
    pub fn setup(&mut self) -> Result<(), String> {
        self.leaving = false;
        self.raise()
    }

    fn raise(&mut self) -> Result<(), String> {
        let stopping = || self.stop.is_stopped() || (!self.leaving && !switched_on());
        let folders = shared(&places()?);
        let up = self.linux.raise(&folders, self.leaving, &stopping);
        // One that never answered was not met: `ask` waits for it.
        self.start = up.is_ok().then(|| self.linux.start_of()).flatten();
        let folders = up?;
        (self.linux)
            .call::<()>(&Call::Folders(folders), LOOK, &stopping)
            .map_err(String::from)
    }

    /// The Linux ended and launchd started it again: its apps are not up.
    pub fn restarted(&self) -> bool {
        self.start.is_some() && self.linux.running() && self.linux.start_of() != self.start
    }

    /// One call, with the Linux started for it when it is off.
    fn ask<T: serde::de::DeserializeOwned>(
        &mut self,
        call: &Call,
        limit: Duration,
    ) -> Result<T, String> {
        // Switched off just as it starts: its socket is there before it answers.
        if self.leaving && self.linux.running() && self.linux.start_of() != self.start {
            self.raise()?;
        }
        for _ in 0..2 {
            let stopping = || self.stop.is_stopped() || (!self.leaving && !switched_on());
            match self.linux.call(call, limit, &stopping) {
                Err(Off::NotThere) => self.raise()?,
                Err(Off::Said(why)) => return Err(why),
                Ok(v) => return Ok(v),
            }
        }
        Err("the small Linux that runs apps stopped".into())
    }

    /// Nothing is to run: the Linux stops.
    pub fn resting(&mut self) -> Result<bool, String> {
        self.linux.stop()?;
        Ok(true)
    }

    pub fn leave(&mut self) {
        self.leaving = true;
    }

    /// The Linux and all of it gone, but the disk with what the apps kept.
    pub fn rest(&mut self) -> Result<(), String> {
        if !self.linux.there() {
            return Ok(());
        }
        if load(&dir())?.folders.is_empty() {
            return self.linux.remove();
        }
        if self.linux.brought() {
            self.ask::<()>(&Call::Rest, LOOK * 5)?;
        }
        self.linux.keep_data()
    }

    /// Whether what runs can be asked to end.
    pub fn answers(&self) -> bool {
        self.linux.running()
    }

    /// Daedalus leaves this Mac (remove/). The files are its list's; with
    /// `keep` the disk is made small first.
    pub fn depart(&mut self, keep: bool) -> Result<(), String> {
        if keep && self.linux.running() {
            if let Err(e) = self.ask::<()>(&Call::Rest, LOOK * 5) {
                tracing::warn!(error = %e, "containers: the disk was not made smaller");
            }
        }
        self.linux.end()?;
        if keep && self.linux.there() {
            self.linux.keep_data()?;
        }
        Ok(())
    }

    /// Everything of the apps on this Mac, what they kept too.
    pub fn remove(&mut self) -> Result<(), String> {
        self.linux.remove()
    }
}

/// The folders picked that are there.
fn shared(places: &Places) -> BTreeSet<String> {
    places
        .values()
        .flat_map(|p| p.values())
        .filter(|p| forbidden(&p.at).is_none() && look_at(Path::new(&p.at)) == Look::Folder)
        .map(|p| p.at.clone())
        .collect()
}

/// Why no app may have a folder of the Mac: only one inside a person's home,
/// or on another disk, is a person's to give.
fn forbidden(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    match parts[..] {
        ["Users", _, "Library", ..] => Some(format!("{path} is where macOS keeps its own things")),
        ["Users", _, _, ..] => None,
        ["Volumes", _, ..] => None,
        _ => Some(format!(
            "{path} is not shared with apps: pick one folder inside a home, or on another disk"
        )),
    }
}

/// The volume's own ID, which it keeps wherever it is plugged in.
fn volume(path: &Path) -> Option<String> {
    use std::os::unix::ffi::OsStrExt;
    #[repr(C, packed(4))]
    struct Answer {
        size: u32,
        uuid: [u8; 16],
    }
    let there = path.ancestors().find(|p| p.exists())?;
    let c = std::ffi::CString::new(there.as_os_str().as_bytes()).ok()?;
    // SAFETY: `c` ends in a zero; `fs` and `answer` are plain bytes the calls
    // fill, each no longer than the size it is given.
    unsafe {
        let mut fs: libc::statfs = std::mem::zeroed();
        if libc::statfs(c.as_ptr(), &mut fs) != 0 {
            return None;
        }
        let mut ask: libc::attrlist = std::mem::zeroed();
        ask.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
        ask.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_UUID;
        let mut answer = Answer {
            size: 0,
            uuid: [0; 16],
        };
        let ok = libc::getattrlist(
            fs.f_mntonname.as_ptr(),
            (&raw mut ask).cast(),
            (&raw mut answer).cast(),
            std::mem::size_of::<Answer>(),
            0,
        );
        (ok == 0).then(|| hex::encode(answer.uuid))
    }
}

impl Machine for Podman {
    fn ready(&mut self) -> Result<Ready, String> {
        self.ask(&Call::Ready, LOOK)
    }

    fn podman(
        &mut self,
        args: &[String],
        env: Option<&str>,
        limit: Duration,
    ) -> Result<String, String> {
        let call = Call::Podman {
            args: args.to_vec(),
            env: env.map(String::from),
            limit,
        };
        self.ask(&call, limit + LOOK)
    }

    /// The disk its Linux has, and the Mac under it: that one is only as big as
    /// what was written to it.
    fn room(&mut self) -> Option<u64> {
        let ask = ["unshare", "stat", "-f", "--format=%a %S", BASE].map(String::from);
        let said = self.podman(&ask, None, LOOK).ok()?;
        let (blocks, size) = said.trim().split_once(' ')?;
        let inside = blocks.parse::<u64>().ok()? * size.parse::<u64>().ok()?;
        self.here().disk.map(|mac| mac.min(inside))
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
        save_places(places)?;
        if self.linux.running() {
            self.raise()?;
        }
        Ok(())
    }

    fn disk(&mut self, path: &str) -> Option<String> {
        volume(Path::new(path))
    }

    fn off_limits(&self, path: &str) -> Option<String> {
        forbidden(path)
    }

    fn look(&mut self, path: &str) -> Look {
        if PathBuf::from(path).starts_with(BASE) {
            self.ask(&Call::Look(path.into()), LOOK)
                .unwrap_or_else(|e| Look::Other(format!("cannot be read: {e}")))
        } else {
            look_at(Path::new(path))
        }
    }

    fn host_id(&mut self, inside: u32) -> Result<u32, String> {
        self.ask(&Call::HostId(inside), LOOK)
    }

    fn give(&self, _: u32, _: &str, path: &str) -> String {
        format!("In Finder, give yourself Read & Write on {path}")
    }

    fn wrote(&mut self, container: &str) -> Result<String, String> {
        self.ask(&Call::Wrote(container.into()), LOOK)
    }

    fn write_file(&mut self, path: &str, text: &str) -> Result<(), String> {
        let call = Call::WriteFile {
            path: path.into(),
            text: text.into(),
        };
        self.ask(&call, LOOK)
    }

    fn keep_files(&mut self, paths: &BTreeSet<String>) {
        if let Err(e) = self.ask::<()>(&Call::KeepFiles(paths.clone()), LOOK) {
            tracing::warn!(error = %e, "containers: old files of the plan stay");
        }
    }

    fn save(&mut self, state: &State) -> Result<(), String> {
        save(state)
    }

    fn written(&mut self) -> Result<(), String> {
        self.ask(&Call::Written, LOOK)
    }

    fn bare(&self) -> bool {
        !self.linux.brought()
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

    fn publishes(&self) -> bool {
        true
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
    use std::collections::BTreeMap;

    use daedalus_plan::places::Place;

    #[test]
    fn a_home_is_never_shared_and_a_folder_in_it_may_be() {
        for no in [
            "/",
            "/Users",
            "/Users/ana",
            "/Users/ana/Library",
            "/Users/ana/Library/Mail",
            "/Volumes",
            "/etc",
            "/Library/Application Support",
            "/private/tmp/x",
        ] {
            assert!(forbidden(no).is_some(), "{no}");
        }
        for yes in [
            "/Users/ana/Films",
            "/Users/ana/a/b",
            "/Volumes/Disk",
            "/Volumes/Disk/x",
        ] {
            assert_eq!(forbidden(yes), None, "{yes}");
        }
    }

    #[test]
    fn only_the_folders_that_are_there_are_shared() {
        let place = |at: &str| Place {
            at: at.into(),
            disk: None,
        };
        let one = |name: &str, at: &str| (name.to_string(), place(at));
        let places = Places::from([(
            "a".into(),
            BTreeMap::from([one("gone", "/Volumes/not-there-x"), one("home", "/Users")]),
        )]);
        assert!(shared(&places).is_empty());
    }

    #[test]
    fn a_volume_is_known_by_its_own_id() {
        let here = volume(Path::new("/Users")).unwrap();
        assert_eq!(here.len(), 32);
        // A folder that is not there is where its nearest one is.
        assert_eq!(volume(Path::new("/Users/not-there/x")), Some(here));
    }
}
