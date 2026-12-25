//! This computer for the checks (node/checks/): files of /proc and /etc, one
//! call for each disk, and `podman --version` once for each podman there is.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use super::read;
use crate::exec::{self, locate, Text};
use crate::node::checks::{self, read as text, Here, Kind, Rootless};
use crate::node::containers::BASE;
use crate::telemetry::parse::linux_sys::{cpuinfo, meminfo};
use crate::util::LockExt;

pub fn here() -> Here {
    let memory = read("/proc/meminfo").map(|t| meminfo(&t));
    let of = |name: &str| memory.as_ref().and_then(|m| m.get(name).copied());
    let release = read("/etc/os-release").or_else(|| read("/usr/lib/os-release"));
    Here {
        kind: Kind::Linux,
        arch: Some(text::arch(std::env::consts::ARCH)),
        chip: read("/proc/cpuinfo")
            .and_then(|t| cpuinfo(&t).model)
            .and_then(|n| text::chip(&n)),
        system: release.and_then(|t| text::linux_system(&t)),
        rootless: Some(Rootless {
            systemd: Path::new("/run/systemd/system").is_dir(),
            cgroups2: Path::new("/sys/fs/cgroup/cgroup.controllers").is_file(),
            podman: locate("podman").map(podman),
            newuidmap: locate("newuidmap").is_some() && locate("newgidmap").is_some(),
        }),
        virtualization: None,
        memory: of("MemTotal"),
        memory_for_apps: of("MemAvailable"),
        disk: free_at(Path::new(BASE)),
        home_disk: free_at(Path::new("/home")),
        again: false,
    }
}

/// The version of the podman at `path`, asked once: again only when another
/// one is there.
fn podman(path: PathBuf) -> Option<(u32, u32)> {
    type Known = (PathBuf, Option<SystemTime>, (u32, u32));
    static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
    let real = std::fs::canonicalize(&path).unwrap_or(path);
    let changed = std::fs::metadata(&real).and_then(|m| m.modified()).ok();
    let mut known = KNOWN.lock_ok();
    if let Some((p, c, version)) = known.as_ref() {
        if *p == real && *c == changed {
            return Some(*version);
        }
    }
    let mut cmd = std::process::Command::new(&real);
    cmd.arg("--version");
    let said = exec::stdout_or(cmd, Duration::from_secs(5), Text::Lossy).ok()?;
    let version = text::podman(&said)?;
    *known = Some((real, changed, version));
    Some(version)
}

/// Free for others than root where `path` is, or will be.
pub fn free_at(path: &Path) -> Option<u64> {
    let there = path.ancestors().find(|p| p.exists())?;
    super::telemetry::statvfs(there.to_str()?).map(|(_, _, free)| free)
}

/// `what`, and how to install what podman takes on this distribution.
pub fn fix(what: &str) -> String {
    let system = read("/etc/os-release").and_then(|t| text::linux_system(&t));
    checks::fix(what, &system.map_or_else(Vec::new, |s| s.like))
}
