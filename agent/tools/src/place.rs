//! One tool put in place for the person, and kept so it can go back.
//!
//! ```text
//! <root>/<tool>/<version>/…     each version whole, in a folder of its own
//! <root>/new/<tool>/            a download and what it unpacks to
//! <root>/aside/<tool>/<n>/      a copy a person handed over, given back later
//! <root>/bin-made              <bin> was not there: how many folders it took
//! <bin>/<command>               the starter: one small file of ours
//! ```
//!
//! **The starter is the only thing that says which version runs.** It names
//! the version, the one before, and starts the program with what its file
//! wants set. It is written whole and renamed, so at any moment, a power cut
//! included, the tool is the old version or the new one, never half of one. A
//! version's folder gets its name only when all of it is on the disk. Whatever
//! a cut leaves behind is cleared by the next `tidy`.
//!
//! A file at the starter's place that is not a starter of ours is somebody
//! else's: it is moved aside only for `Mode::TakeOver`, never over another.

use std::fs;
use std::path::{Path, PathBuf};

use crate::file::Tool;
use crate::found::names;
use crate::unpack::{keep, said, unpack};
use crate::version;

/// Where a person's tools are.
#[derive(Clone, Debug)]
pub struct Spot {
    pub root: PathBuf,
    pub bin: PathBuf,
    pub windows: bool,
    /// A variable that stands for the start of `root`, for a starter on
    /// Windows: its file cannot say every name in every language.
    pub local: Option<(String, PathBuf)>,
}

/// What is at the starter's place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stands {
    Nothing,
    Ours {
        version: String,
        before: Option<String>,
    },
    /// Files that are not ours.
    Others(Vec<PathBuf>),
}

/// How far a version is; a screen says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Downloading,
    Unpacking,
    Asking,
    Keeping,
    Switching,
    Clearing,
}

/// What `place` needs from outside: the download, already checked against its
/// fingerprint when it returns, and the version question.
pub struct Hands<'a> {
    pub fetch: &'a mut dyn FnMut(&Path) -> Result<(), String>,
    pub ask: &'a dyn Fn(&Path) -> Option<String>,
    /// Whether something runs from below a folder.
    pub busy: &'a dyn Fn(&Path) -> bool,
    pub step: &'a mut dyn FnMut(Step),
}

const MARK: &str = "Put here from the list of tools:";
/// In `aside/<tool>`: the hand-over is behind us.
const DONE: &str = "done";
const BIN_MADE: &str = "bin-made";

impl Spot {
    pub fn starter(&self, tool: &Tool) -> PathBuf {
        let name = if self.windows {
            format!("{}.cmd", tool.command)
        } else {
            tool.command.clone()
        };
        self.bin.join(name)
    }

    fn folder(&self, tool: &Tool, version: &str) -> PathBuf {
        self.root.join(&tool.id).join(version)
    }

    /// The program of a version, there or not.
    pub fn program(&self, tool: &Tool, system: &str, version: &str) -> Option<PathBuf> {
        let b = tool.builds.get(system)?;
        let inside = crate::unpack::inside(&b.program(version)).ok()?;
        Some(self.folder(tool, version).join(inside))
    }

    /// The starter's text.
    fn text(
        &self,
        tool: &Tool,
        program: &Path,
        version: &str,
        before: Option<&str>,
    ) -> Result<String, String> {
        let path = program.to_str().ok_or("this folder's name is not text")?;
        if path.contains(['\n', '\r', '"']) {
            return Err("this folder's name cannot be written in a script".into());
        }
        let note = format!("{MARK} {} {version} {}", tool.id, before.unwrap_or("-"));
        Ok(if self.windows {
            let mut path = path.replace('%', "%%");
            if let Some((name, start)) = &self.local {
                if let Ok(rest) = program.strip_prefix(start) {
                    path = format!("%{name}%\\{}", rest.display()).replace('/', "\\");
                }
            }
            let set: String = (tool.env.iter())
                .map(|(k, v)| format!("set \"{k}={v}\"\r\n"))
                .collect();
            format!("@echo off\r\nrem {note}\r\nsetlocal\r\n{set}\"{path}\" %*\r\nexit /b %ERRORLEVEL%\r\n")
        } else {
            let quoted = |s: &str| format!("'{}'", s.replace('\'', r"'\''"));
            let set: String = (tool.env.iter())
                .map(|(k, v)| format!("export {k}={}\n", quoted(v)))
                .collect();
            format!("#!/bin/sh\n# {note}\n{set}exec {} \"$@\"\n", quoted(path))
        })
    }

    pub fn stands(&self, tool: &Tool) -> Stands {
        let starter = self.starter(tool);
        if let Some((version, before)) = self.read(tool, &starter) {
            return Stands::Ours { version, before };
        }
        let os = if self.windows { "windows" } else { "" };
        let others: Vec<_> = names(os, &tool.command)
            .into_iter()
            .map(|n| self.bin.join(n))
            .filter(|p| fs::symlink_metadata(p).is_ok())
            .collect();
        if others.is_empty() {
            Stands::Nothing
        } else {
            Stands::Others(others)
        }
    }

    /// The versions a starter of ours names. A plain file with our line in
    /// its place, and nothing less.
    fn read(&self, tool: &Tool, at: &Path) -> Option<(String, Option<String>)> {
        let meta = fs::symlink_metadata(at).ok()?;
        if !meta.is_file() || meta.len() > 64 << 10 {
            return None;
        }
        let text = fs::read_to_string(at).ok()?;
        let line = text.lines().nth(1)?;
        let mut words = line.split_once(MARK)?.1.split_whitespace();
        (words.next()? == tool.id).then_some(())?;
        let version = words.next().filter(|v| version::valid(v))?;
        let before = words.next()?;
        words.next().is_none().then_some(())?;
        let before = version::valid(before).then(|| before.to_string());
        Some((version.to_string(), before))
    }

    /// `version` of `tool` in place and started from now on, or everything as
    /// it was. A version that is still here is used again without a download.
    pub fn put(
        &self,
        tool: &Tool,
        system: &str,
        version: &str,
        take_over: bool,
        hands: &mut Hands,
    ) -> Result<(), String> {
        let build = tool
            .builds
            .get(system)
            .ok_or("its maker has no build for this computer")?;
        if !version::valid(version) {
            return Err("this is not a version".into());
        }
        let stands = self.stands(tool);
        let theirs = matches!(stands, Stands::Others(_));
        if theirs && (!take_over || self.handed_over(tool)) {
            return Err("another copy is there".into());
        }
        let program = self
            .program(tool, system, version)
            .ok_or("its program has no place")?;
        let answers = |p: &Path, ask: &dyn Fn(&Path) -> Option<String>| {
            p.is_file() && ask(p).as_deref() == Some(version)
        };
        if !answers(&program, hands.ask) {
            self.bring(tool, build, version, hands)?;
        }
        (hands.step)(Step::Switching);
        let before = match &stands {
            Stands::Ours { version: v, before } if v == version => before.clone(),
            Stands::Ours { version: v, .. } => Some(v.clone()),
            _ => None,
        };
        let text = self.text(tool, &program, version, before.as_deref())?;
        self.make_bin().map_err(|e| said(&e))?;
        if let Stands::Others(files) = &stands {
            self.set_aside(tool, files)?;
            (hands.step)(Step::Switching);
        }
        write_whole(&self.starter(tool), text.as_bytes()).map_err(|e| said(&e))?;
        if take_over {
            let aside = self.aside(tool);
            fs::create_dir_all(&aside)
                .and_then(|()| fs::write(aside.join(DONE), ""))
                .map_err(|e| said(&e))?;
        }
        (hands.step)(Step::Clearing);
        self.tidy(tool, hands.busy);
        Ok(())
    }

    /// A version downloaded, unpacked, asked, and only then given its name.
    fn bring(
        &self,
        tool: &Tool,
        build: &crate::file::Build,
        version: &str,
        hands: &mut Hands,
    ) -> Result<(), String> {
        let new = self.root.join("new").join(&tool.id);
        let made = (|| {
            clear(&new).map_err(|e| said(&e))?;
            fs::create_dir_all(&new).map_err(|e| said(&e))?;
            let download = new.join("download");
            (hands.step)(Step::Downloading);
            (hands.fetch)(&download)?;
            (hands.step)(Step::Unpacking);
            let whole = new.join("whole");
            fs::create_dir(&whole).map_err(|e| said(&e))?;
            unpack(&download, build.packed, &build.program(version), &whole)?;
            let _ = fs::remove_file(&download);
            (hands.step)(Step::Asking);
            let program = whole.join(crate::unpack::inside(&build.program(version))?);
            if !program.is_file() {
                return Err("its program is not in the download".into());
            }
            match (hands.ask)(&program) {
                Some(v) if v == version => {}
                Some(v) => return Err(format!("it says it is {v}, not {version}")),
                None => return Err("it does not run on this computer".into()),
            }
            (hands.step)(Step::Keeping);
            let place = self.folder(tool, version);
            if place.exists() {
                // One that no longer answers. Something may still run from it.
                if (hands.busy)(&place) {
                    return Err("the copy that is there no longer answers and is in use".into());
                }
                clear(&place).map_err(|e| said(&e))?;
            }
            let shelf = self.root.join(&tool.id);
            fs::create_dir_all(&shelf)
                .and_then(|()| fs::rename(&whole, &place))
                .and_then(|()| keep(&shelf))
                .map_err(|e| said(&e))
        })();
        let _ = clear(&new);
        made
    }

    fn aside(&self, tool: &Tool) -> PathBuf {
        self.root.join("aside").join(&tool.id)
    }

    /// A person handed the tool over and it was done: a copy that turns up at
    /// the starter's place later is a new one, and stays.
    pub fn handed_over(&self, tool: &Tool) -> bool {
        self.aside(tool).join(DONE).exists()
    }

    /// Files that are not ours, moved away and kept.
    fn set_aside(&self, tool: &Tool, files: &[PathBuf]) -> Result<(), String> {
        let n = self.asides(tool).last().map_or(1, |n| n + 1);
        let dir = self.aside(tool).join(n.to_string());
        fs::create_dir_all(&dir).map_err(|e| said(&e))?;
        for f in files {
            let name = f.file_name().unwrap_or_default();
            fs::rename(f, dir.join(name))
                .map_err(|e| format!("the copy that was there could not be moved: {}", said(&e)))?;
        }
        keep(&dir).map_err(|e| said(&e))
    }

    fn asides(&self, tool: &Tool) -> Vec<u32> {
        let mut all: Vec<u32> = fs::read_dir(self.aside(tool))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .collect();
        all.sort_unstable();
        all
    }

    /// Daedalus no longer looks after the tool here: its starter and its
    /// versions go, and the copy a person had handed over is back.
    pub fn remove(&self, tool: &Tool, busy: &dyn Fn(&Path) -> bool) -> Result<(), String> {
        if matches!(self.stands(tool), Stands::Ours { .. }) {
            fs::remove_file(self.starter(tool)).map_err(|e| said(&e))?;
        }
        if self.stands(tool) == Stands::Nothing {
            let aside = self.aside(tool);
            for n in self.asides(tool) {
                let dir = aside.join(n.to_string());
                for f in fs::read_dir(&dir).map_err(|e| said(&e))?.flatten() {
                    let back = self.bin.join(f.file_name());
                    if fs::symlink_metadata(&back).is_err() {
                        fs::rename(f.path(), back).map_err(|e| said(&e))?;
                    }
                }
                let _ = fs::remove_dir(&dir);
            }
        }
        let aside = self.aside(tool);
        let _ = fs::remove_file(aside.join(DONE));
        let _ = fs::remove_dir(aside);
        self.tidy(tool, busy);
        Ok(())
    }

    /// The folder of the starters, and a word on what it took to make it.
    fn make_bin(&self) -> std::io::Result<()> {
        let above = self.bin.ancestors().take(2);
        let new = above.filter(|d| fs::symlink_metadata(d).is_err()).count();
        if new > 0 {
            fs::write(self.root.join(BIN_MADE), new.to_string())?;
        }
        fs::create_dir_all(&self.bin)
    }

    /// Daedalus leaves the computer: every one of `tools` as `remove` does it,
    /// and the folder of the starters if it was made for them and holds nothing.
    pub fn leave(&self, tools: &[Tool]) -> Result<(), String> {
        for tool in tools {
            self.remove(tool, &|_| false)?;
        }
        let made = self.root.join(BIN_MADE);
        let new = fs::read_to_string(&made).ok().and_then(|n| n.parse().ok());
        for dir in self.bin.ancestors().take(new.unwrap_or(0).min(2)) {
            // Gone only when empty.
            let _ = fs::remove_dir(dir);
        }
        let _ = fs::remove_file(made);
        Ok(())
    }

    /// Whether anything of ours is left of a tool, or a copy to give back. One
    /// set aside whose place another took since is neither: it stays where it is.
    pub fn holds(&self, tool: &Tool) -> bool {
        let stands = self.stands(tool);
        matches!(stands, Stands::Ours { .. })
            || self.root.join(&tool.id).exists()
            || self.handed_over(tool)
            || (stands == Stands::Nothing && !self.asides(tool).is_empty())
    }

    /// Away with what a cut or an older version left: every version but the
    /// one that starts and the one before. One something runs from stays until
    /// the next look.
    pub fn tidy(&self, tool: &Tool, busy: &dyn Fn(&Path) -> bool) {
        let _ = clear(&self.root.join("new").join(&tool.id));
        let kept: Vec<String> = match self.stands(tool) {
            Stands::Ours { version, before } => {
                [Some(version), before].into_iter().flatten().collect()
            }
            _ => vec![],
        };
        let shelf = self.root.join(&tool.id);
        for e in fs::read_dir(&shelf).into_iter().flatten().flatten() {
            let old = e.file_name().to_string_lossy().into_owned();
            if !kept.contains(&old) && !busy(&e.path()) {
                let _ = clear(&e.path());
            }
        }
        // Gone only when empty.
        let _ = fs::remove_dir(&shelf);
    }
}

/// A folder of ours gone, whole: renamed first, so a cut in the middle leaves
/// nothing at its name.
fn clear(dir: &Path) -> std::io::Result<()> {
    if fs::symlink_metadata(dir).is_err() {
        return Ok(());
    }
    let mut away = dir.as_os_str().to_owned();
    away.push(".gone");
    let away = PathBuf::from(away);
    if fs::symlink_metadata(&away).is_ok() {
        fs::remove_dir_all(&away)?;
    }
    if dir.extension().is_some_and(|x| x == "gone") {
        return fs::remove_dir_all(dir);
    }
    fs::rename(dir, &away)?;
    fs::remove_dir_all(&away)
}

/// A small file, whole or not at all.
fn write_whole(at: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = at.parent().unwrap_or(Path::new("."));
    let name = at.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(".{name}.new"));
    let _ = fs::remove_file(&tmp);
    let done = (|| {
        let mut o = fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o755);
        }
        let mut f = o.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, at)?;
        keep(dir)
    })();
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

#[cfg(all(test, unix))]
#[path = "place_tests.rs"]
mod tests;
