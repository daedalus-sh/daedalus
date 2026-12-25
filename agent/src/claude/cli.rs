//! The `claude` command: where it is and its version — probed through the
//! shared bounded shell-out (exec.rs), which kills it at a deadline and hides
//! it on Windows.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::profile::home_dir;
use crate::exec;

/// The `claude` command: the file a person picked (tools/), then where the list
/// of tools puts it and the native install does, then npm's, then
/// Homebrew's two prefixes, then PATH — the fixed places before PATH
/// because the tray's PATH is the one it was started with (Explorer's at
/// logon, launchd's system default), which misses them or predates an
/// install made since. The file names are the OS's
/// (`os::CLAUDE_CLI_NAMES`: `claude.exe`, `.cmd`, `.bat` on Windows).
pub fn find_cli() -> Option<PathBuf> {
    let picks = crate::tools::picked(&crate::tools::root());
    if let Some(p) = picks.get("claude-code").filter(|p| p.is_file()) {
        return Some(p.clone());
    }
    let names = crate::os::CLAUDE_CLI_NAMES;
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(h) = home_dir() {
        dirs.push(h.join(".local").join("bin"));
    }
    if let Some(a) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(a).join("npm"));
    }
    // A LaunchAgent's PATH is the system's four directories; Homebrew
    // (Apple silicon and Intel) lives outside it.
    for d in ["/opt/homebrew/bin", "/usr/local/bin"] {
        dirs.push(PathBuf::from(d));
    }
    if let Some(p) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&p));
    }
    dirs.into_iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

/// "2.1.276 (Claude Code)" → "2.1.276".
pub fn parse_version(line: &str) -> Option<String> {
    let v = line.split_whitespace().next()?;
    v.chars().next().filter(char::is_ascii_digit)?;
    Some(v.to_string())
}

pub fn cli_version(cli: &Path) -> Option<String> {
    let mut cmd = Command::new(cli);
    cmd.arg("--version");
    exec::first_line(cmd, Duration::from_secs(20)).and_then(|l| parse_version(&l))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_line() {
        assert_eq!(
            parse_version("2.1.276 (Claude Code)").as_deref(),
            Some("2.1.276")
        );
        assert_eq!(parse_version("Claude Code 2.1.276"), None);
        assert_eq!(parse_version(""), None);
    }
}
