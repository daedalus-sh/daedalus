//! This Mac for the checks (node/checks/): `sysctl` and `sw_vers`, once, and
//! one call for the disk.

use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use crate::core::paths::data_dir;
use crate::exec::{self, Text};
use crate::node::checks::read::{mac_chip, mac_system, MacChip};
use crate::node::checks::{Here, Kind, System, MB};

/// None of it changes before a restart.
fn mac() -> (MacChip, Option<System>) {
    static KNOWN: OnceLock<(MacChip, Option<System>)> = OnceLock::new();
    if let Some(known) = KNOWN.get() {
        return known.clone();
    }
    let said = |program: &str, args: &[&str]| {
        let mut cmd = Command::new(program);
        cmd.args(args);
        // It exits with an error for a name it does not know, after the others.
        let ran = exec::stdout_any(cmd, Duration::from_secs(5), Text::Lossy);
        ran.map(|(_, out)| out).unwrap_or_default()
    };
    let names = [
        "hw.optional.arm64",
        "kern.hv_support",
        "hw.memsize",
        "machdep.cpu.brand_string",
    ];
    let now = (
        mac_chip(&said("/usr/sbin/sysctl", &names)),
        mac_system(&said("/usr/bin/sw_vers", &[])),
    );
    if now.0.arch.is_some() && now.0.memory.is_some() && now.1.is_some() {
        let _ = KNOWN.set(now.clone());
    }
    now
}

pub fn here() -> Here {
    let (chip, system) = mac();
    let linux = data_dir().join("linux");
    Here {
        kind: Kind::Mac,
        arch: chip.arch,
        chip: chip.chip,
        system,
        rootless: None,
        virtualization: chip.virtualization,
        memory: chip.memory,
        memory_for_apps: chip.memory.map(|m| super::linux::memory_mb(m) * MB),
        disk: free_at(&linux),
        home_disk: free_at(Path::new("/Users")),
        again: linux.join("own/data.img").exists(),
    }
}

/// Free where `path` is, or will be.
pub fn free_at(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let there = path.ancestors().find(|p| p.exists())?;
    let c = std::ffi::CString::new(there.as_os_str().as_bytes()).ok()?;
    // SAFETY: `c` ends in a zero and `fs` is a plain struct the call fills.
    unsafe {
        let mut fs: libc::statfs = std::mem::zeroed();
        (libc::statfs(c.as_ptr(), &mut fs) == 0)
            .then(|| fs.f_bavail.saturating_mul(u64::from(fs.f_bsize)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Mac the tests run on, whatever it is, can be read whole.
    #[test]
    fn this_mac_is_read() {
        let h = here();
        assert!(h.arch.is_some() && h.chip.is_some() && h.system.is_some());
        assert!(h.memory.is_some() && h.disk.is_some() && h.home_disk.is_some());
        assert!(h.virtualization.is_some());
        assert_eq!(free_at(Path::new("/Users/not-there/x")).is_some(), true);
    }
}
