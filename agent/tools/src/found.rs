//! The copies of a tool that are on a computer already, and which installer
//! brought each: read off where the program really is, never guessed. A copy
//! whose installer is not known for sure is `Unknown`, and nothing here
//! offers to change it.

use std::path::{Path, PathBuf};

use crate::file::{Installer, Tool};

/// Where to look: this computer's folders, handed in so a test can stand
/// elsewhere.
#[derive(Clone, Debug, Default)]
pub struct Here {
    /// `linux`, `mac` or `windows`.
    pub os: &'static str,
    pub home: PathBuf,
    /// Windows' %APPDATA% and %LOCALAPPDATA%.
    pub roaming: Option<PathBuf>,
    pub local: Option<PathBuf>,
    /// The folders every installer here uses, `usual`.
    pub usual: Vec<PathBuf>,
    /// The folders programs are started from, PATH's among them.
    pub path: Vec<PathBuf>,
}

/// How a copy came here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum How {
    /// The computer's own configuration put it there.
    Nix,
    /// `brew`, and the name it has there.
    Homebrew {
        brew: PathBuf,
        package: String,
        cask: bool,
    },
    Npm {
        npm: PathBuf,
        prefix: PathBuf,
        package: String,
    },
    Winget {
        package: String,
    },
    /// The maker's installer; it is asked to update itself.
    Maker {
        update: Vec<String>,
    },
    /// The maker's app with a window, which updates itself.
    App,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    /// Where it was found.
    pub path: PathBuf,
    /// The file it really is, through every link.
    pub real: PathBuf,
    pub how: How,
}

/// A program and its arguments, to be run as the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub program: PathBuf,
    pub args: Vec<String>,
}

impl How {
    /// Its name on the wire and the screen.
    pub fn name(&self) -> &'static str {
        match self {
            How::Nix => "nix",
            How::Homebrew { .. } => "homebrew",
            How::Npm { .. } => "npm",
            How::Winget { .. } => "winget",
            How::Maker { .. } => "maker",
            How::App => "app",
            How::Unknown => "unknown",
        }
    }
}

impl Copy {
    /// What updates it: its own installer, or None where there is no button.
    pub fn update(&self) -> Option<Run> {
        let run = |program: &Path, args: &[&str]| {
            Some(Run {
                program: program.to_path_buf(),
                args: args.iter().map(|a| (*a).to_string()).collect(),
            })
        };
        match &self.how {
            How::Nix | How::App | How::Unknown => None,
            How::Homebrew {
                brew,
                package,
                cask: false,
            } => run(brew, &["upgrade", package]),
            // `--greedy`: without it brew skips an app that updates itself.
            How::Homebrew {
                brew,
                package,
                cask: true,
            } => run(brew, &["upgrade", "--cask", "--greedy", package]),
            How::Npm {
                npm,
                prefix,
                package,
            } => run(
                npm,
                &[
                    "install",
                    "--global",
                    "--prefix",
                    &prefix.to_string_lossy(),
                    &format!("{package}@latest"),
                ],
            ),
            How::Winget { package } => run(
                Path::new("winget"),
                &[
                    "upgrade",
                    "--id",
                    package,
                    "--exact",
                    "--silent",
                    "--disable-interactivity",
                    "--accept-source-agreements",
                    "--accept-package-agreements",
                ],
            ),
            How::Maker { update } => Some(Run {
                program: self.path.clone(),
                args: update.clone(),
            }),
        }
    }
}

/// The names a command's program can have.
pub fn names(os: &str, command: &str) -> Vec<String> {
    if os == "windows" {
        ["exe", "cmd", "bat"]
            .iter()
            .map(|x| format!("{command}.{x}"))
            .collect()
    } else {
        vec![command.to_string()]
    }
}

/// The folders programs are put in for everybody on macOS and Linux, and
/// Nix's for the person whose home is `home`.
pub fn usual(home: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/home/linuxbrew/.linuxbrew/bin",
        "/run/current-system/sw/bin",
    ]
    .map(PathBuf::from)
    .into();
    if let Some(user) = home.file_name() {
        all.push(Path::new("/etc/profiles/per-user").join(user).join("bin"));
    }
    all
}

impl Here {
    /// The folders looked in, the usual ones before PATH: what starts the
    /// agent has the system's short PATH.
    fn folders(&self) -> Vec<PathBuf> {
        let mut all = vec![self.home.join(".local").join("bin")];
        if self.os == "windows" {
            all.extend(self.roaming.iter().map(|r| r.join("npm")));
            all.extend(
                self.local
                    .iter()
                    .map(|l| l.join("Microsoft").join("WinGet").join("Links")),
            );
        } else {
            all.extend(self.usual.iter().cloned());
            all.push(self.home.join(".nix-profile").join("bin"));
        }
        all.extend(self.path.iter().cloned());
        all
    }

    fn at_home(&self, p: &str) -> PathBuf {
        match p.strip_prefix("~/") {
            Some(rest) => self.home.join(rest),
            None => p.into(),
        }
    }
}

/// Every copy of `tool` here, each once: `picked` first, then the usual
/// folders, then the maker's folders and apps. `ours` is what Daedalus put
/// there itself and is left out.
pub fn copies(tool: &Tool, here: &Here, picked: Option<&Path>, ours: &Path) -> Vec<Copy> {
    let mut at: Vec<PathBuf> = picked.into_iter().map(Path::to_path_buf).collect();
    for d in here.folders() {
        at.extend(names(here.os, &tool.command).iter().map(|n| d.join(n)));
    }
    let mut out: Vec<Copy> = Vec::new();
    for path in at {
        if path == ours || !path.is_file() {
            continue;
        }
        let Ok(real) = std::fs::canonicalize(&path) else {
            continue;
        };
        let real = plain(&real);
        if real == ours || out.iter().any(|c| c.real == real) {
            continue;
        }
        let how = how(tool, here, &path, &real);
        out.push(Copy { path, real, how });
    }
    for app in tool.apps.get(here.os).into_iter().flatten() {
        let path = here.at_home(app);
        if !path.is_dir() {
            continue;
        }
        let real = path.clone();
        let how = cask(tool).unwrap_or(How::App);
        out.push(Copy { path, real, how });
    }
    out
}

/// Windows' `\\?\` form of a path, without it.
fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => rest.into(),
        _ => p.to_path_buf(),
    }
}

/// An app Homebrew keeps: its folder under Caskroom says so.
fn cask(tool: &Tool) -> Option<How> {
    let prefixes = ["/opt/homebrew", "/usr/local"];
    tool.installers.iter().find_map(|i| match i {
        Installer::HomebrewCask { package } => prefixes.iter().find_map(|p| {
            let p = Path::new(p);
            let brew = p.join("bin").join("brew");
            (p.join("Caskroom").join(package).is_dir() && brew.is_file()).then(|| How::Homebrew {
                brew,
                package: package.clone(),
                cask: true,
            })
        }),
        _ => None,
    })
}

/// Which installer brought the copy at `path`, whose file is `real`.
fn how(tool: &Tool, here: &Here, path: &Path, real: &Path) -> How {
    if real.starts_with("/nix/store") {
        return How::Nix;
    }
    let parts: Vec<String> = real
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    // The folder before `parts[i]`.
    let before = |i: usize| real.components().take(i).collect::<PathBuf>();
    let place = |name: &str| parts.iter().rposition(|p| p == name);
    for i in &tool.installers {
        match i {
            Installer::Homebrew { package } | Installer::HomebrewCask { package } => {
                let cask = matches!(i, Installer::HomebrewCask { .. });
                let shelf = if cask { "Caskroom" } else { "Cellar" };
                let Some(n) = place(shelf) else { continue };
                let brew = before(n).join("bin").join("brew");
                if parts.get(n + 1) == Some(package) && brew.is_file() {
                    return How::Homebrew {
                        brew,
                        package: package.clone(),
                        cask,
                    };
                }
            }
            Installer::Npm { package } => {
                if let Some(how) = npm(here, package, path, real) {
                    return how;
                }
            }
            Installer::Winget { package } => {
                let Some(n) = place("WinGet") else { continue };
                let mine = parts
                    .get(n + 2)
                    .is_some_and(|p| p.split('_').next() == Some(package));
                if parts.get(n + 1).is_some_and(|p| p == "Packages") && mine {
                    return How::Winget {
                        package: package.clone(),
                    };
                }
            }
            Installer::Maker { folders, update } => {
                if folders.iter().any(|f| real.starts_with(here.at_home(f))) {
                    return How::Maker {
                        update: update.clone(),
                    };
                }
            }
        }
    }
    How::Unknown
}

/// npm's own global folder, and no other's that looks like it (pnpm, bun and
/// yarn keep a `node_modules` too, elsewhere).
fn npm(here: &Here, package: &str, path: &Path, real: &Path) -> Option<How> {
    let (prefix, npm) = if here.os == "windows" {
        // A small script beside npm's `node_modules`, not a link into it.
        let dir = path.parent()?;
        dir.join("node_modules")
            .join(package)
            .is_dir()
            .then_some(())?;
        (dir.to_path_buf(), PathBuf::from("npm.cmd"))
    } else {
        let prefix = real.ancestors().find(|a| {
            real.starts_with(a.join("lib").join("node_modules").join(package))
                && !a.components().any(|c| c.as_os_str() == "node_modules")
        })?;
        let npm = prefix.join("bin").join("npm");
        npm.is_file().then_some(())?;
        (prefix.to_path_buf(), npm)
    };
    Some(How::Npm {
        npm,
        prefix,
        package: package.into(),
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::find;
    use crate::unpack::tests::folder;
    use std::fs;
    use std::os::unix::fs::symlink;

    fn put(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "x").unwrap();
    }

    fn here(os: &'static str, d: &Path) -> Here {
        Here {
            os,
            home: d.join("home"),
            roaming: Some(d.join("roaming")),
            local: Some(d.join("local")),
            usual: vec![],
            path: vec![],
        }
    }

    fn link(to: &Path, at: &Path) {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        symlink(to, at).unwrap();
    }

    #[test]
    fn homebrews_npms_the_makers_and_an_unknown_copy_at_once() {
        let d = fs::canonicalize(folder("found-many")).unwrap();
        let brew = d.join("brew");
        put(&brew.join("bin/brew"));
        put(&brew.join("Caskroom/codex/0.180.0/bin/codex"));
        link(
            &brew.join("Caskroom/codex/0.180.0/bin/codex"),
            &brew.join("bin/codex"),
        );
        let node = d.join("node");
        put(&node.join("bin/npm"));
        put(&node.join("lib/node_modules/@openai/codex/bin/codex.js"));
        link(
            &node.join("lib/node_modules/@openai/codex/bin/codex.js"),
            &node.join("bin/codex"),
        );
        put(&d.join("home/.codex/packages/standalone/current/bin/codex"));
        link(
            &d.join("home/.codex/packages/standalone/current/bin/codex"),
            &d.join("home/.local/bin/codex"),
        );
        put(&d.join("opt/codex"));
        let mut h = here("mac", &d);
        h.path = vec![
            brew.join("bin"),
            node.join("bin"),
            d.join("opt"),
            d.join("opt"),
        ];
        let all = copies(find("codex").unwrap(), &h, None, Path::new("/ours"));
        let names: Vec<_> = all.iter().map(|c| c.how.name()).collect();
        assert_eq!(names, ["maker", "homebrew", "npm", "unknown"]);
        assert_eq!(all[0].update().unwrap().args, ["update"]);
        let b = all[1].update().unwrap();
        assert_eq!(b.program, brew.join("bin/brew"));
        assert_eq!(b.args, ["upgrade", "--cask", "--greedy", "codex"]);
        let n = all[2].update().unwrap();
        assert_eq!(n.program, node.join("bin/npm"));
        assert_eq!(n.args.last().unwrap(), "@openai/codex@latest");
        assert_eq!(all[3].update(), None);
    }

    #[test]
    fn another_package_with_the_same_name_is_not_taken_for_it() {
        let d = fs::canonicalize(folder("found-alike")).unwrap();
        // pnpm's and bun's folders, a cask of another name, and a cask
        // without its brew.
        put(&d.join("a/global/5/.pnpm/x/node_modules/@openai/codex/bin/codex"));
        put(&d.join("b/install/global/node_modules/@openai/codex/bin/codex"));
        put(&d.join("c/Caskroom/codex-app/1/codex"));
        put(&d.join("c/bin/brew"));
        put(&d.join("e/Caskroom/codex/1/codex"));
        let mut h = here("mac", &d);
        h.path = vec![
            d.join("a/global/5/.pnpm/x/node_modules/@openai/codex/bin"),
            d.join("b/install/global/node_modules/@openai/codex/bin"),
            d.join("c/Caskroom/codex-app/1"),
            d.join("e/Caskroom/codex/1"),
        ];
        let all = copies(find("codex").unwrap(), &h, None, Path::new("/ours"));
        assert_eq!(all.len(), 4);
        assert!(all.iter().all(|c| c.how == How::Unknown), "{all:?}");
    }

    #[test]
    fn windows_copies_by_their_folders() {
        let d = fs::canonicalize(folder("found-windows")).unwrap();
        put(&d.join("roaming/npm/codex.cmd"));
        put(&d.join("roaming/npm/node_modules/@openai/codex/package.json"));
        let w =
            "local/Microsoft/WinGet/Packages/OpenAI.Codex_Microsoft.Winget.Source_8wekyb3d8bbwe";
        put(&d.join(w).join("codex.exe"));
        link(
            &d.join(w).join("codex.exe"),
            &d.join("local/Microsoft/WinGet/Links/codex.exe"),
        );
        let h = here("windows", &d);
        let all = copies(find("codex").unwrap(), &h, None, Path::new("/ours"));
        let names: Vec<_> = all.iter().map(|c| c.how.name()).collect();
        assert_eq!(names, ["npm", "winget"]);
        assert!(all[1]
            .update()
            .unwrap()
            .args
            .contains(&"OpenAI.Codex".into()));
    }

    #[test]
    fn a_picked_file_comes_first_and_one_that_is_gone_is_not_there() {
        let d = fs::canonicalize(folder("found-picked")).unwrap();
        let file = d.join("somewhere/my-codex");
        put(&file);
        let h = here("linux", &d);
        let tool = find("codex").unwrap();
        let all = copies(tool, &h, Some(&file), Path::new("/ours"));
        assert_eq!((all.len(), &all[0].path), (1, &file));
        assert_eq!(all[0].how, How::Unknown);
        fs::remove_file(&file).unwrap();
        assert!(copies(tool, &h, Some(&file), Path::new("/ours")).is_empty());
        // Ours is not a copy that was there.
        let ours = d.join("home/.local/bin/codex");
        put(&ours);
        assert!(copies(tool, &h, None, &ours).is_empty());
    }
}
