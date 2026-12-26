//! This computer for the checks (node/checks/): the registry and two calls.

use std::path::Path;

use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

use super::facts;
use crate::core::paths::data_dir;
use crate::node::checks::{read, Here, Kind};

pub fn here() -> Here {
    Here {
        kind: Kind::Windows,
        arch: facts::processor().map(|a| read::arch(&a)),
        chip: read::chip(&facts::cpu_name()),
        system: read::windows_system(&facts::os_name(), &facts::os_version()),
        rootless: None,
        virtualization: None,
        memory: facts::memory_bytes(),
        memory_for_apps: None,
        disk: free_at(&data_dir()),
        home_disk: std::env::var("SystemDrive")
            .ok()
            .and_then(|d| free_at(Path::new(&format!("{d}\\")))),
        again: false,
    }
}

/// Free for who asks where `path` is, or will be.
pub fn free_at(path: &Path) -> Option<u64> {
    let there = path.ancestors().find(|p| p.exists())?;
    let mut free: u64 = 0;
    // SAFETY: a string that outlives the call, and a u64 it writes.
    let asked = unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(there.as_os_str()),
            Some(std::ptr::from_mut(&mut free)),
            None,
            None,
        )
    };
    asked.ok().map(|()| free)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The computer the tests run on, whatever it is, can be read whole.
    #[test]
    fn this_computer_is_read() {
        let h = here();
        assert!(h.arch.is_some() && h.system.is_some_and(|s| s.build.is_some()));
        assert!(h.memory.is_some() && h.disk.is_some() && h.home_disk.is_some());
    }
}
