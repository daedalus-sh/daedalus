//! Where the game keeps its recordings, on this machine.
//!
//! The game writes them into a `savegame` folder under the player's own
//! data, one folder per account:
//! - Windows (Steam and the Microsoft Store alike):
//!   `<home>\Games\Age of Empires 2 DE\<account>\savegame`.
//! - macOS (Feral's port, 2026): the Windows layout inside Feral's virtual
//!   file system, `<home>/Library/Application Support/Feral Interactive/
//!   Age Of Empires II/VFS/User/Games/Age of Empires 2 DE/<account>/savegame`
//!   (seen on a real Mac, Steam). The Windows layout under a Wine bottle or
//!   Proton prefix is found the same way.
//!
//! So this looks, rather than knows: every home on the machine, a short
//! list of roots under it, a bounded walk for a `savegame` folder whose
//! path names the game. The walk is cheap once (a few thousand directory
//! reads at most) and its answer is kept; `mod.rs` looks again only while
//! there is none.

use std::path::{Path, PathBuf};

/// Directories read by one look, across every root: a walk's whole budget.
const MAX_DIRS: usize = 20_000;
/// How deep a walk goes below a root.
const MAX_DEPTH: usize = 8;

/// The roots under one home a walk starts from: where the game is known or
/// expected to keep its data.
#[cfg(target_os = "macos")]
const ROOTS: &[&str] = &["Games", "Library/Application Support/Feral Interactive"];
#[cfg(windows)]
const ROOTS: &[&str] = &["Games"];
#[cfg(not(any(windows, target_os = "macos")))]
const ROOTS: &[&str] = &[
    "Games",
    ".steam/steam/steamapps/compatdata/813780/pfx/drive_c/users/steamuser/Games",
    ".local/share/Steam/steamapps/compatdata/813780/pfx/drive_c/users/steamuser/Games",
];

/// Roots walked once a run, when the near ones held nothing: wide, so not
/// worth reading every few minutes on a machine without the game.
#[cfg(target_os = "macos")]
const WIDE: &[&str] = &[
    "Library/Application Support",
    "Library/Containers",
    "Documents",
];
#[cfg(not(target_os = "macos"))]
const WIDE: &[&str] = &[];

/// Every home directory on the machine: the service is not the player.
fn homes() -> Vec<PathBuf> {
    #[cfg(windows)]
    let base = PathBuf::from(format!(
        "{}\\Users",
        std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
    ));
    #[cfg(target_os = "macos")]
    let base = PathBuf::from("/Users");
    #[cfg(not(any(windows, target_os = "macos")))]
    let base = PathBuf::from("/home");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&base)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            !name.starts_with('.') && !matches!(name, "Shared" | "Public" | "Default" | "All Users")
        })
        .collect();
    out.sort();
    out
}

/// Whether a path names the game: any spelling of it the ports use.
fn names_the_game(path: &Path) -> bool {
    let s = path.to_string_lossy().to_lowercase();
    s.contains("age of empires") || s.contains("aoe2")
}

fn holds_a_recording(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| is_recording(&e.path()))
}

pub fn is_recording(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("aoe2record"))
}

/// What a look found, and what it looked at.
#[derive(Default)]
pub struct Look {
    /// The `savegame` folders, each of one account.
    pub dirs: Vec<PathBuf>,
    /// The roots walked, for the client frame: where to look when it is empty.
    pub roots: Vec<String>,
    pub walked: usize,
}

/// Every `savegame` folder of the game on this machine; `wide` also walks
/// the roots it might be under on a port not seen yet.
pub fn look(wide: bool) -> Look {
    let mut look = Look::default();
    for home in homes() {
        let wide = if wide { WIDE } else { &[] };
        for root in ROOTS.iter().chain(wide) {
            let root = home.join(root);
            if !root.is_dir() {
                continue;
            }
            look.roots.push(root.to_string_lossy().into_owned());
            walk(&root, 0, &mut look);
        }
    }
    look.dirs.sort();
    look.dirs.dedup();
    look
}

fn walk(dir: &Path, depth: usize, look: &mut Look) {
    if depth > MAX_DEPTH || look.walked >= MAX_DIRS {
        return;
    }
    look.walked += 1;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        // A link is not followed: a bottle's drive_c links back to the home.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_dir() {
            continue;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name == "savegame" {
            // A folder of that name with no recording in it yet still
            // counts when its path names the game: the first game played
            // writes the first file.
            if names_the_game(&path) || holds_a_recording(&path) {
                look.dirs.push(path);
            }
            continue;
        }
        // Below a folder that names the game everything is walked; above
        // it, only as deep as a root's own layout needs.
        if names_the_game(&path) || depth < 4 {
            walk(&path, depth + 1, look);
        }
    }
}

/// One recording on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
    pub path: PathBuf,
    pub size: u64,
    /// Seconds since the file was last written.
    pub idle: u64,
}

/// The recordings in `dirs`, newest written first.
pub fn recordings(dirs: &[PathBuf]) -> Vec<Rec> {
    let now = std::time::SystemTime::now();
    let mut out: Vec<(std::time::SystemTime, Rec)> = Vec::new();
    for dir in dirs {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if !is_recording(&path) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let Ok(written) = meta.modified() else {
                continue;
            };
            let idle = now.duration_since(written).map_or(0, |d| d.as_secs());
            out.push((
                written,
                Rec {
                    path,
                    size: meta.len(),
                    idle,
                },
            ));
        }
    }
    out.sort_by_key(|b| std::cmp::Reverse(b.0));
    out.into_iter().map(|(_, r)| r).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mac_ports_folder_is_found_from_its_root() {
        let tmp = std::env::temp_dir().join(format!("aoe-mac-{}", std::process::id()));
        let root = tmp.join("Library/Application Support/Feral Interactive");
        let save = root.join(
            "Age Of Empires II/VFS/User/Games/Age of Empires 2 DE/76561190000000000/savegame",
        );
        std::fs::create_dir_all(&save).unwrap();
        let mut look = Look::default();
        walk(&root, 0, &mut look);
        assert_eq!(look.dirs, vec![save]);
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn a_savegame_folder_is_found_under_a_folder_that_names_the_game() {
        let tmp = std::env::temp_dir().join(format!("aoe-look-{}", std::process::id()));
        let save = tmp.join("a/b/Age of Empires 2 DE/7656/savegame");
        let other = tmp.join("a/Other Game/savegame");
        std::fs::create_dir_all(&save).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(save.join("MP Replay.aoe2record"), b"x").unwrap();
        std::fs::write(save.join("game.aoe2spgame"), b"x").unwrap();
        let mut look = Look::default();
        walk(&tmp, 0, &mut look);
        assert_eq!(look.dirs, vec![save.clone()]);
        let recs = recordings(&look.dirs);
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].size, 1);
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
