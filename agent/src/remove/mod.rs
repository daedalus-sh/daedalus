//! Daedalus taken off a computer (`daedalus-agent uninstall`).
//!
//! **Two answers, and no third.** "Keep my data" leaves what the apps keep,
//! where it is, and installing again finds it. "Remove everything" leaves no
//! file, job, account or machine of ours. What goes is `list.rs` and nothing
//! else; where it cannot be sure that something is ours it leaves it and says
//! where it is.
//!
//! **It needs nothing of Daedalus to run.** The command is one program with
//! the list in it. The service, when it is up, only tells the home and says
//! the sizes to the window.
//!
//! **Interrupted, it goes on.** What was chosen is on the disk before the
//! first thing goes (`removing.json` beside config.toml), and is itself among
//! the last. Asked again it does not ask: it finishes. A disk that cannot be
//! written refuses that first word, so there nothing is removed at all.
//!
//! **The order.** The home is told; then the list, from its first line to its
//! last: what runs is stopped, the apps go, then the files. The window stays
//! open until only what it uses is left, so it can say what went wrong; where
//! something of ours could not be removed the window and the program stay too,
//! to be asked again. The program is the last.

pub mod list;
pub mod wipe;

#[cfg(all(test, unix))]
mod made;
#[cfg(all(test, unix))]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::env::consts::OS;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::core::{config, paths};
use crate::ipc::local::{call_within, LocalRequest, DEADLINE};
use crate::node::containers;
use crate::util::{write_atomic, Access};
use list::{Is, Thing, Where, MADE, MARKER};
use wipe::Why;

#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RemovalChoice"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Choice {
    KeepData,
    Everything,
}

impl Choice {
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "keep-data" => Some(Self::KeepData),
            "everything" => Some(Self::Everything),
            _ => None,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::KeepData => "keep-data",
            Self::Everything => "everything",
        }
    }
}

/// What the system does for this, one OS each (`os::svc::Leaving`).
pub trait System {
    /// A line of the list that is the system's own (`Is::System`), by its ID:
    /// gone. `keep`: what the apps keep stays.
    fn gone(&mut self, id: &str, keep: bool) -> Result<(), Why>;
    /// This file, where it cannot be removed as any other: the program that
    /// runs this, on Windows.
    fn program(&mut self, _file: &Path) -> Option<Result<(), String>> {
        None
    }
}

/// `removing.json`: what was chosen, and what became of telling the home.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Marker {
    choice: Choice,
    /// Where the data folder is, once config.toml is gone.
    data: PathBuf,
    home: Option<String>,
}

/// One line of what goes, or stays.
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RemovalPart"))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub what: String,
    /// The room it takes, in bytes.
    #[cfg_attr(test, ts(type = "number"))]
    pub bytes: u64,
    /// There is more than that: it was not counted to the end.
    pub more: bool,
    pub at: Vec<String>,
}

/// What a removal would do, before anything of it is done.
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RemovalPreview"))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    /// To know before anything else, a sentence each.
    pub first: Vec<String>,
    /// What goes either way.
    pub goes: Vec<Part>,
    /// What "Keep my data" keeps, and "Remove everything" removes.
    pub data: Vec<Part>,
    /// What stays either way, a sentence each.
    pub stays: Vec<String>,
    /// One began, and goes on as this.
    pub began: Option<Choice>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    /// What was not ours to remove: where, and why.
    pub stays: Vec<(String, String)>,
    /// What is ours and is still there: where, and why.
    pub failed: Vec<(String, String)>,
}

// ── where ─────────────────────────────────────────────────────────────────

/// This computer. `data` is the marker's once there is one: config.toml,
/// which says where the data is, may be gone by then.
pub fn here() -> Where {
    let root = if cfg!(windows) {
        let drive = std::env::var_os("SystemDrive").unwrap_or_else(|| "C:".into());
        let mut drive = drive.to_os_string();
        drive.push("\\");
        PathBuf::from(drive)
    } else {
        PathBuf::from("/")
    };
    let config = paths::config_dir();
    let data = marker(&config).map_or_else(paths::data_dir, |m| m.data);
    let homes = homes(&root);
    Where {
        home: config::load_for_user().is_ok_and(|c| c.role().settings),
        made: known(OS, made(&data), &root, &homes),
        homes,
        root,
        config,
        data,
    }
}

fn homes(root: &Path) -> Vec<PathBuf> {
    if cfg!(target_os = "linux") {
        let text = std::fs::read_to_string(root.join("etc/passwd")).unwrap_or_default();
        return homes_in(&text);
    }
    let all = std::fs::read_dir(root.join("Users"));
    let all = all.into_iter().flatten().flatten().map(|e| e.path());
    // A link here ("All Users") is another folder by another name.
    all.filter(|p| p.is_dir() && !wipe::is_link(p)).collect()
}

/// The people's homes, and root's, from the text of /etc/passwd.
fn homes_in(passwd: &str) -> Vec<PathBuf> {
    let all = passwd.lines().filter_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        let id: u32 = f.get(2)?.parse().ok()?;
        let home = Path::new(*f.get(5)?);
        let person = id == 0 || (1000..65000).contains(&id);
        (person && home.is_absolute() && home != Path::new("/")).then(|| home.to_path_buf())
    });
    all.collect::<BTreeSet<_>>().into_iter().collect()
}

fn marker(config: &Path) -> Option<Marker> {
    serde_json::from_slice(&std::fs::read(config.join(MARKER)).ok()?).ok()
}

// ── the folders install makes ─────────────────────────────────────────────

/// Folders that are everybody's and that install makes where they are not
/// there, the innermost first.
fn shared(os: &str, root: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let (system, own): (&[&str], &[&str]) = match os {
        "linux" => (
            &[
                "usr/local/share/applications",
                "usr/local/share",
                "usr/local/bin",
                "etc/systemd/user",
                "etc/xdg/autostart",
                "etc/xdg",
                "opt",
                "var/lib/cni",
            ],
            &[
                ".config/systemd/user/default.target.wants",
                ".config/systemd/user",
                ".config/systemd",
                ".config",
                ".local/state",
                ".local/share",
                ".local",
                ".cache",
            ],
        ),
        "macos" => (&["usr/local/bin", "usr/local"], &[]),
        _ => (&[], &[]),
    };
    let own = home.into_iter().flat_map(|h| own.iter().map(|d| h.join(d)));
    own.chain(system.iter().map(|d| root.join(d))).collect()
}

/// Write down which of them are not there. What an install before this one
/// wrote stays.
fn note_made_at(os: &str, data: &Path, root: &Path, home: Option<&Path>) -> Result<()> {
    let all = shared(os, root, home).into_iter();
    write_made(data, all.filter(|d| !d.exists()).collect())
}

fn write_made(data: &Path, new: Vec<PathBuf>) -> Result<()> {
    let was = made(data);
    let mut all = was.clone();
    all.extend(new.into_iter().filter(|d| !was.contains(d)));
    // The innermost first, whichever install wrote it.
    all.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    if all != was {
        std::fs::create_dir_all(data).context("creating the data directory")?;
        let text = serde_json::to_vec_pretty(&all)?;
        write_atomic(&data.join(MADE), &text, Access::Mode(0o644))
            .context("writing down which folders are new")?;
    }
    Ok(())
}

/// `install` begins: which shared folders are not there yet is written down
/// before any is made, and a removal that stopped half way is over.
/// install.sh made some before this ran, and names them.
pub fn begin_install(home: Option<&Path>) -> Result<()> {
    let marker = paths::config_dir().join(MARKER);
    if marker.exists() {
        std::fs::remove_file(&marker).context("ending the removal that began")?;
    }
    let by_script = std::env::var("DAEDALUS_AGENT_NEW_FOLDERS").unwrap_or_default();
    let by_script = by_script.split_whitespace().map(PathBuf::from).collect();
    write_made(
        &paths::data_dir(),
        known(OS, by_script, Path::new("/"), &[]),
    )?;
    note_made_at(OS, &paths::data_dir(), Path::new("/"), home)
}

/// Write down one that is about to be made.
pub fn note(dir: &Path) -> Result<()> {
    write_made(&paths::data_dir(), vec![dir.to_path_buf()])
}

/// Whether it was not there before us.
pub fn is_made(dir: &Path) -> bool {
    made(&paths::data_dir()).iter().any(|d| d == dir)
}

/// Of what is written there, what install can have made and nothing else.
fn known(os: &str, made: Vec<PathBuf>, root: &Path, homes: &[PathBuf]) -> Vec<PathBuf> {
    let mut may = shared(os, root, None);
    may.extend(homes.iter().flat_map(|h| shared(os, root, Some(h))));
    made.into_iter().filter(|d| may.contains(d)).collect()
}

fn made(data: &Path) -> Vec<PathBuf> {
    let text = std::fs::read(data.join(MADE)).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

// ── before ────────────────────────────────────────────────────────────────

/// What it would do here, for a person to read. Nothing is changed. A window
/// does not wait longer than `limit` for the sizes.
pub fn preview(limit: Option<Duration>) -> Preview {
    let w = here();
    let until = limit.map(|l| Instant::now() + l);
    let mut p = look(&w, &list::here(&w), until);
    p.first = first(&w);
    p
}

fn look(w: &Where, things: &[Thing], until: Option<Instant>) -> Preview {
    let mut p = Preview {
        began: marker(&w.config).map(|m| m.choice),
        ..Default::default()
    };
    for t in things {
        // A shared folder is only named once it is known to be empty.
        let all: Vec<PathBuf> = match &t.is {
            Is::System | Is::Shared(_) => continue,
            Is::File(at) | Is::Link(at, _) | Is::Folder(at) | Is::Tools { root: at, .. } => {
                vec![at.clone()]
            }
            Is::Files(at, names) => files(at, names),
        };
        let all: Vec<PathBuf> = all.into_iter().filter(|p| wipe::there(p)).collect();
        if all.is_empty() {
            continue;
        }
        let sizes: Vec<_> = all.iter().map(|p| wipe::size(p, until)).collect();
        let bytes = sizes.iter().map(|s| s.0).sum();
        let more = sizes.iter().any(|s| !s.1);
        let at = list::path(&t.is).unwrap_or(&all[0]).display().to_string();
        let to = if t.data { &mut p.data } else { &mut p.goes };
        match to.iter_mut().find(|l| l.what == t.what) {
            Some(l) => {
                l.bytes += bytes;
                l.more |= more;
                if !l.at.contains(&at) {
                    l.at.push(at);
                }
            }
            None => to.push(Part {
                what: t.what.into(),
                bytes,
                more,
                at: vec![at],
            }),
        }
    }
    // An empty record is no data.
    if !w.home && kept_folders(w).is_ok_and(|n| n == 0) && !wipe::there(&secrets(w)) {
        for l in std::mem::take(&mut p.data) {
            p.goes.push(l);
        }
    }
    p.stays = stays(w);
    for t in things {
        let Is::Files(dir, _) = &t.is else {
            continue;
        };
        let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let names = all.map(|e| e.file_name().to_string_lossy().into_owned());
        let theirs: Vec<String> = names
            .filter(|n| !wipe::is_link(dir) && !named(&dir.join(n), things))
            .collect();
        let said = format!("{}: {}.", dir.display(), strange(&theirs));
        if !theirs.is_empty() && !p.stays.contains(&said) {
            p.stays.push(said);
        }
    }
    p
}

/// The files in `dir` that have one of these names.
fn files(dir: &Path, names: &[&str]) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    all.filter(|e| {
        let folder = e.file_type().is_ok_and(|t| t.is_dir());
        !folder && wipe::named(&e.file_name().to_string_lossy(), names)
    })
    .map(|e| e.path())
    .collect()
}

fn secrets(w: &Where) -> PathBuf {
    w.data.join("containers/secrets")
}

/// How many folders the apps have here. A record that cannot be read is an
/// error: there may be any number.
fn kept_folders(w: &Where) -> Result<usize, String> {
    containers::load(&w.data.join("containers")).map(|s| s.folders.len())
}

/// To know first: the home, and whoever belongs to it.
fn first(w: &Where) -> Vec<String> {
    let mut all = vec![];
    if w.home {
        let who = crate::who::load(&w.data).ok().flatten();
        let mine = crate::identity::load_at(&w.data.join(crate::identity::FILE))
            .map(|i| i.public_key().to_bytes())
            .ok();
        let others = who.map_or(vec![], |who| {
            let not_me = who.members().iter().filter(|m| Some(m.key.0) != mine);
            not_me.map(|m| m.kind).collect()
        });
        all.push(home_with(&others));
    } else if paired() {
        all.push(
            "This computer leaves your home. If your home cannot be reached, it lists this computer until you remove it there."
                .into(),
        );
    }
    all
}

fn paired() -> bool {
    config::load_for_user().is_ok_and(|c| c.settings_key.as_ref().is_some())
}

/// What removing the home does to the others in it.
fn home_with(others: &[crate::who::Kind]) -> String {
    let count = |kind, one: &str, more: &str| {
        let n = others.iter().filter(|k| **k == kind).count();
        (n > 0).then(|| {
            if n == 1 {
                format!("1 {one}")
            } else {
                format!("{n} {more}")
            }
        })
    };
    let all: Vec<String> = [
        count(
            crate::who::Kind::Computer,
            "other computer",
            "other computers",
        ),
        count(crate::who::Kind::Device, "phone", "phones"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if all.is_empty() {
        return "This computer keeps your home. No other computer is in it.".into();
    }
    format!(
        "This computer keeps your home, and {} belong to it. They go on running what they run, but they no longer reach each other and nothing on them can be changed from another one. Each has to join a home again.",
        all.join(" and ")
    )
}

/// What Daedalus used and did not make.
fn stays(w: &Where) -> Vec<String> {
    let mut all = vec![];
    match containers::places_at(&w.data.join("containers")) {
        Ok(places) => {
            for (app, folders) in &places {
                for place in folders.values() {
                    all.push(format!("{}, the folder you chose for {app}.", place.at));
                }
            }
        }
        Err(e) => all.push(format!("Every folder you chose for an app ({e}).")),
    }
    if w.data.join("providers/lemonade-install.json").exists() {
        all.push(
            "Lemonade and its models. It is a program of its own: remove it as any other program."
                .into(),
        );
    }
    all.push("Claude Code and the other tools you installed yourself, and the settings and sign-ins of all of them.".into());
    all
}

// ── the removal ───────────────────────────────────────────────────────────

/// Whether anything is kept. With nothing to keep the account and the record
/// go as well.
fn keeps(w: &Where, choice: Choice) -> bool {
    choice == Choice::KeepData && (w.home || kept_folders(w) != Ok(0) || wipe::there(&secrets(w)))
}

/// The list, line by line; or the rest of one that was interrupted.
fn remove(things: &[Thing], keep: bool, system: &mut dyn System) -> Result<Outcome> {
    let mut out = Outcome::default();
    for t in things {
        // From here on goes what a second try needs.
        if [list::WINDOW_OPEN, "marker"].contains(&t.id) && !out.failed.is_empty() {
            return Ok(out);
        }
        if t.data && keep {
            continue;
        }
        #[cfg(all(test, unix))]
        tests::cut();
        let Some(at) = list::path(&t.is) else {
            match system.gone(t.id, keep) {
                Err(e) if t.id == list::JOBS => {
                    bail!(
                        "Daedalus could not be stopped, so nothing of it was removed: {}",
                        e.words()
                    )
                }
                Err(Why::Theirs(why)) => out.stays.push((t.what.into(), why)),
                Err(Why::Failed(why)) => out.failed.push((t.what.into(), why)),
                Ok(()) => {}
            }
            continue;
        };
        match take(t, keep, things, system) {
            Ok(()) => {}
            Err(Why::Theirs(why)) => out.stays.push((at.display().to_string(), why)),
            Err(Why::Failed(why)) => out.failed.push((at.display().to_string(), why)),
        }
    }
    Ok(out)
}

/// One thing of the list gone, or why not.
fn take(t: &Thing, keep: bool, things: &[Thing], system: &mut dyn System) -> Result<(), Why> {
    let at = list::path(&t.is).unwrap_or(Path::new(""));
    if let Some(link) = t.home.as_ref().and_then(|h| wipe::link_on_the_way(h, at)) {
        if !wipe::there(at) {
            return Ok(());
        }
        let link = link.display();
        return Err(Why::Theirs(format!("{link} is a link to somewhere else")));
    }
    match &t.is {
        Is::System => Ok(()),
        Is::File(p) => wipe::file(p),
        Is::Folder(p) => wipe::all(p),
        // One that leads elsewhere is somebody else's.
        Is::Link(p, into) => match std::fs::read_link(p) {
            Ok(to) if to.starts_with(into) => wipe::file(p),
            _ => Ok(()),
        },
        // Somebody else may use it by now.
        Is::Shared(p) if wipe::is_link(p) => Ok(()),
        Is::Shared(p) => wipe::empty(p).map(drop),
        Is::Tools { root, bin, windows } => tools(root, bin, *windows, t.home.as_deref()),
        Is::Files(dir, names) => {
            if !wipe::is_link(dir) {
                for file in files(dir, names) {
                    match system.program(&file) {
                        Some(done) => done.map_err(Why::Failed)?,
                        None => wipe::file(&file)?,
                    }
                }
            }
            // Said once, by the last line that is about this folder.
            let mut inside = wipe::empty(dir)?;
            inside.retain(|n| !expected(&dir.join(n), keep, things));
            let about = |o: &&Thing| matches!(&o.is, Is::Files(d, _) if d == dir);
            if inside.is_empty() || things.iter().rfind(about) != Some(t) {
                return Ok(());
            }
            Err(Why::Theirs(strange(&inside)))
        }
    }
}

/// The tools of the list gone, and what a person had before them back.
fn tools(root: &Path, bin: &Path, windows: bool, home: Option<&Path>) -> Result<(), Why> {
    if !wipe::there(root) {
        return Ok(());
    }
    let all = daedalus_tools::file::all();
    let folder = |p: &Path| -> Vec<PathBuf> {
        let all = std::fs::read_dir(p).into_iter().flatten().flatten();
        all.map(|e| e.path()).collect()
    };
    // Files are moved here, by root: through no link.
    let mut ways = vec![root.to_path_buf(), root.join("aside"), bin.to_path_buf()];
    for t in all {
        let aside = root.join("aside").join(&t.id);
        ways.extend(folder(&aside));
        ways.extend([aside, root.join(&t.id)]);
    }
    ways.extend(home.and_then(|h| wipe::link_on_the_way(h, bin)));
    if let Some(link) = ways.iter().find(|p| wipe::is_link(p)) {
        return Err(Why::Theirs(format!(
            "{} is a link to somewhere else",
            link.display()
        )));
    }
    let spot = daedalus_tools::place::Spot {
        root: root.into(),
        bin: bin.into(),
        windows,
        local: None,
    };
    spot.leave(all).map_err(Why::Failed)?;
    for t in all {
        wipe::all(&root.join(&t.id))?;
    }
    wipe::all(&root.join("new"))?;
    let left = wipe::empty(&root.join("aside"))?;
    if left.is_empty() {
        return Ok(());
    }
    Err(Why::Theirs(format!(
        "it holds the copy you had of {}, and another one has taken its place since",
        left.join(", ")
    )))
}

fn strange(names: &[String]) -> String {
    format!("Daedalus did not make what is in it: {}", names.join(", "))
}

/// Whether a line of the list is about `path`, or about something in it.
fn named(path: &Path, things: &[Thing]) -> bool {
    expected(path, true, things)
}

/// Whether something of the list may still be at `path`: kept, or said by a
/// line of its own.
fn expected(path: &Path, keep: bool, things: &[Thing]) -> bool {
    things.iter().any(|t| match &t.is {
        Is::Files(dir, names) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            dir.starts_with(path)
                || (path.parent() == Some(dir) && wipe::named(&name, names) && (keep || !t.data))
        }
        Is::File(p) | Is::Link(p, _) | Is::Folder(p) => p.starts_with(path),
        Is::Tools { root, .. } => root.starts_with(path) || path == root.join("aside"),
        Is::Shared(_) | Is::System => false,
    })
}

/// `daedalus-agent uninstall …`, after a person said it twice, or once more
/// after one that was interrupted.
pub fn run(choice: Choice) -> Result<Outcome> {
    let w = here();
    let mut system = crate::os::svc::Leaving;
    go(&w, &list::here(&w), choice, &mut system, &mut tell_home)
}

fn go(
    w: &Where,
    things: &[Thing],
    choice: Choice,
    system: &mut dyn System,
    tell: &mut dyn FnMut() -> String,
) -> Result<Outcome> {
    let told = marker(&w.config).and_then(|m| m.home);
    let mark = |home: Option<String>| {
        let m = Marker {
            choice,
            data: w.data.clone(),
            home,
        };
        let text = serde_json::to_vec_pretty(&m)?;
        std::fs::create_dir_all(&w.config)
            .and_then(|()| write_atomic(&w.config.join(MARKER), &text, Access::Mode(0o644)))
            .with_context(|| {
                let at = w.config.display();
                format!("{at} cannot be written, so nothing was removed")
            })
    };
    mark(told.clone())?;
    // Told before, it was logged out then: there is nobody to tell any more.
    let told = match told {
        Some(told) => told,
        None => {
            let told = tell();
            mark(Some(told.clone()))?;
            told
        }
    };
    if !told.is_empty() {
        say(&told);
    }
    remove(things, keeps(w, choice), system)
}

/// A line to whoever asked, who may be gone by now: the window is.
pub fn say(line: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "{line}");
}

/// What a home that was not told goes on doing.
pub const STILL_LISTED: &str = "It lists this computer until you remove it there, in Computers.";

/// The home forgets this computer. Empty: there was no home to tell.
fn tell_home() -> String {
    if !paired() {
        return String::new();
    }
    match call_within::<String>(&LocalRequest::LinkLeave, DEADLINE) {
        Ok(said) => said,
        Err(e) => format!("Your home was not told ({e}). {}", STILL_LISTED),
    }
}

// ── in words ──────────────────────────────────────────────────────────────

/// Bytes, as a person reads them.
pub fn room(bytes: u64) -> String {
    let units = ["KB", "MB", "GB", "TB"];
    let mut n = bytes as f64 / 1000.0;
    let mut unit = 0;
    while n >= 999.5 && unit < units.len() - 1 {
        n /= 1000.0;
        unit += 1;
    }
    if n < 9.95 && unit > 0 {
        format!("{n:.1} {}", units[unit])
    } else {
        format!("{} {}", n.ceil(), units[unit])
    }
}

/// The whole of it on a terminal.
pub fn words(p: &Preview) -> String {
    let mut out = String::new();
    let part = |l: &Part| {
        format!(
            "  {} ({}{})\n      {}\n",
            l.what,
            if l.more { "more than " } else { "" },
            room(l.bytes),
            l.at.join("\n      ")
        )
    };
    for s in &p.first {
        out.push_str(&format!("{s}\n\n"));
    }
    out.push_str("This goes:\n");
    p.goes.iter().for_each(|l| out.push_str(&part(l)));
    if !p.data.is_empty() {
        out.push_str("\nYour data. \"keep-data\" leaves it there, and installing again finds it; \"everything\" removes it for good:\n");
        p.data.iter().for_each(|l| out.push_str(&part(l)));
    }
    if !p.stays.is_empty() {
        out.push_str("\nThis stays either way:\n");
        p.stays
            .iter()
            .for_each(|s| out.push_str(&format!("  {s}\n")));
    }
    out
}

/// How it ended. An error when something of ours is still there.
pub fn ended(choice: Choice, p: &Preview, out: &Outcome) -> Result<String> {
    if !out.failed.is_empty() {
        let all: Vec<String> = out
            .failed
            .iter()
            .map(|(at, why)| format!("  {at}: {why}"))
            .collect();
        bail!(
            "Not all of Daedalus is gone. What is left:\n{}\nPut that right and run this again, or remove it by hand.",
            all.join("\n")
        );
    }
    let mut stays = String::new();
    for (at, why) in &out.stays {
        stays.push_str(&format!("\n{at} stays: {why}."));
    }
    if choice == Choice::Everything || p.data.is_empty() {
        return Ok(format!(
            "Daedalus is gone from this computer, with all it made.{stays}"
        ));
    }
    let mut at: BTreeMap<&str, ()> = BTreeMap::new();
    for l in &p.data {
        at.extend(l.at.iter().map(|a| (a.as_str(), ())));
    }
    Ok(format!(
        "Daedalus is gone from this computer. Your data is still here, and installing Daedalus again finds it:\n  {}{stays}",
        at.into_keys().collect::<Vec<_>>().join("\n  ")
    ))
}

/// What Windows' command line is told, to remove the program's own file and
/// then its folder once it has ended. None for a path it would read as more
/// than a path.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn windows_later(file: &str) -> Option<String> {
    let (dir, _) = file.rsplit_once('\\')?;
    if file.contains(['"', '%', '&', '|', '<', '>', '^', '!']) {
        return None;
    }
    // `rd` alone removes only a folder with nothing in it.
    Some(format!(
        "/d /c \"for /l %i in (1,1,60) do @(del /f /q \"{file}\" 2>nul & \
         if not exist \"{file}\" (rd \"{dir}\" 2>nul & exit) & ping -n 2 127.0.0.1 >nul)\""
    ))
}

/// Ask on the terminal, and ask again. None: it is not to be done.
pub fn ask(said: Option<Choice>) -> Result<Option<Choice>> {
    use std::io::{IsTerminal, Write};
    if !std::io::stdin().is_terminal() {
        bail!("nobody is here to ask. To remove it without a question, say which one and that you are sure: uninstall keep-data --sure, or uninstall everything --sure");
    }
    let line = |question: &str| -> Result<String> {
        print!("{question} ");
        std::io::stdout().flush()?;
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        Ok(line.trim().to_lowercase())
    };
    println!();
    let choice = match said {
        Some(c) => c,
        None => match Choice::parse(&line("keep-data or everything? (Enter to stop)")?) {
            Some(c) => c,
            None => return Ok(None),
        },
    };
    // The one that cannot be undone is typed, not nodded at.
    let (question, word) = match choice {
        Choice::KeepData => ("Remove Daedalus and keep your data? Type yes:", "yes"),
        Choice::Everything => (
            "Remove Daedalus and your data for good? Type \"remove everything\":",
            "remove everything",
        ),
    };
    Ok((line(question)? == word).then_some(choice))
}

/// The system's own configuration put it here (NixOS), whatever config.toml
/// says or whether it can be read.
pub fn of_the_system() -> bool {
    cfg!(target_os = "linux") && Path::new("/etc/NIXOS").exists()
}
