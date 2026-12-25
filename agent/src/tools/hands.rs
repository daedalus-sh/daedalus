//! What the keeper does outside itself: ask a program its version, ask a
//! maker, download, and run the installer that brought a copy.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use daedalus_tools::file::Print;
use daedalus_tools::found::{Copy, Run};
use daedalus_tools::{maker, version, Tool};

use super::keep::Net;
use crate::exec::{self, Failed, Text};

const ASK_FOR: Duration = Duration::from_secs(20);
/// An installer downloads the tool, and may update itself first.
const UPDATE_FOR: Duration = Duration::from_secs(1800);

/// PATH for a program found at `at`: its own folder first (npm's programs find
/// their `node` there), then the usual ones and what this process has.
fn path_for(at: &Path) -> OsString {
    let mut dirs: Vec<PathBuf> = at.parent().map(Path::to_path_buf).into_iter().collect();
    if cfg!(unix) {
        for d in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"] {
            dirs.push(d.into());
        }
    }
    if let Some(p) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&p));
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

/// What `program` says its version is; None when it does not answer.
pub fn ask(tool: &Tool, program: &Path) -> Option<String> {
    if program.is_dir() {
        return app(program);
    }
    for _ in 0..10 {
        let mut cmd = Command::new(program);
        cmd.args(&tool.version)
            .envs(&tool.env)
            .env("PATH", path_for(program));
        if let Some(home) = crate::claude::home_dir() {
            cmd.current_dir(home);
        }
        match exec::stdout_or(cmd, ASK_FOR, Text::Lossy) {
            Ok(said) => return version::said(&said),
            // "Text file busy": written a moment ago, and a child of another
            // thread still holds the file it was written through.
            Err(Failed::Spawn(e)) if cfg!(unix) && e.contains("os error 26") => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(_) => return None,
        }
    }
    None
}

/// A Mac's app says its version in its own description.
fn app(dir: &Path) -> Option<String> {
    let mut cmd = Command::new("/usr/libexec/PlistBuddy");
    cmd.args(["-c", "Print :CFBundleShortVersionString"])
        .arg(dir.join("Contents").join("Info.plist"));
    version::said(&exec::stdout_or(cmd, ASK_FOR, Text::Lossy).ok()?)
}

/// The copy's own installer updates it, as the person. Whether it went well,
/// and the last thing it said.
pub fn installed_by(copy: &Copy) -> (bool, String) {
    let Some(Run { program, args }) = copy.update() else {
        return (false, "nothing here can update this copy".into());
    };
    let mut cmd = Command::new(&program);
    cmd.args(args)
        .env("PATH", path_for(&program))
        // Homebrew asks nothing, and says less.
        .env("NONINTERACTIVE", "1")
        .env("HOMEBREW_NO_ENV_HINTS", "1");
    match exec::both(cmd, UPDATE_FOR) {
        Some(r) => (r.ok, last_line(&r.output)),
        None => (
            false,
            "its installer did not start or did not finish".into(),
        ),
    }
}

/// The last line worth showing of what an installer printed.
pub(super) fn last_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or("It said nothing.")
        .chars()
        .take(200)
        .collect()
}

/// The makers' own addresses, over https alone.
pub struct Web;

impl Net for Web {
    fn says(&self, url: &str) -> Result<Vec<u8>, String> {
        let agent = crate::http::https_downloads();
        let answer = match agent.get(url).call() {
            Ok(a) => a,
            Err(ureq::Error::Status(404, _)) => return Err("its maker has no such version".into()),
            Err(ureq::Error::Status(code, _)) => {
                return Err(format!("its maker's page answers with an error ({code})"))
            }
            Err(ureq::Error::Transport(e)) => {
                return Err(format!("its maker could not be reached: {}", e.kind()))
            }
        };
        let mut out = Vec::new();
        answer
            .into_reader()
            .take(maker::MAX_ANSWER + 1)
            .read_to_end(&mut out)
            .map_err(|e| format!("its maker's page was cut short: {e}"))?;
        if out.len() as u64 > maker::MAX_ANSWER {
            return Err("its maker's page is too long".into());
        }
        Ok(out)
    }

    fn download(&self, url: &str, to: &Path, print: &Print) -> Result<(), String> {
        let answer = (crate::http::https_downloads().get(url).call())
            .map_err(|e| format!("the download did not start: {}", e.kind()))?;
        let sha = print.check()?;
        kept(answer.into_reader(), to, print.size, &sha)
    }
}

/// The download on the disk, or gone and why.
pub(super) fn kept(body: impl Read, to: &Path, size: u64, sha: &[u8; 32]) -> Result<(), String> {
    crate::node::update::store_verified(body, to, size, sha).map_err(|e| {
        let full = (e.chain())
            .filter_map(|c| c.downcast_ref::<std::io::Error>())
            .any(|e| e.kind() == std::io::ErrorKind::StorageFull);
        if full {
            "the disk is full".into()
        } else {
            format!("the download was refused: {}", e.root_cause())
        }
    })
}

/// The versions the copies here said, asked again only when the file changed
/// (or, for one that did not answer, after a while).
#[derive(Default)]
pub(super) struct Versions(BTreeMap<PathBuf, Said>);

struct Said {
    file: (Option<std::time::SystemTime>, u64),
    version: Option<String>,
    at: std::time::Instant,
}

const ASK_AGAIN: Duration = Duration::from_secs(600);

impl Versions {
    /// `real` is the file whose change counts, `path` what is started.
    pub fn of(&mut self, tool: &Tool, path: &Path, real: &Path) -> Option<String> {
        let described = if real.is_dir() {
            real.join("Contents").join("Info.plist")
        } else {
            real.to_path_buf()
        };
        let meta = std::fs::metadata(described).ok()?;
        let file = (meta.modified().ok(), meta.len());
        if let Some(s) = self.0.get(real) {
            let settled = s.version.is_some() || s.at.elapsed() < ASK_AGAIN;
            if s.file == file && settled {
                return s.version.clone();
            }
        }
        let version = ask(tool, path);
        let said = Said {
            file,
            version: version.clone(),
            at: std::time::Instant::now(),
        };
        self.0.insert(real.to_path_buf(), said);
        version
    }

    pub fn forget(&mut self, real: &Path) {
        self.0.remove(real);
    }
}
