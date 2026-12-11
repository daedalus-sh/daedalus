//! What this process itself takes from the machine: its CPU time, its
//! resident memory and its threads, read from the OS. The service answers
//! its own in `dashboard`, the menu bar app reads its own; the window turns
//! two CPU readings into a percentage.

use serde::{Deserialize, Serialize};

/// One process's use, now.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub pid: u32,
    /// User and system CPU time since the process started.
    pub cpu_secs: f64,
    /// Resident memory (the working set on Windows).
    pub memory_bytes: Option<u64>,
    pub threads: Option<u32>,
}

/// This process's use now.
pub fn now() -> Usage {
    let mut u = Usage {
        pid: std::process::id(),
        ..Usage::default()
    };
    read(&mut u);
    u
}

#[cfg(unix)]
fn cpu_secs() -> f64 {
    // SAFETY: getrusage fills the struct it is handed.
    let mut r: libc::rusage = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut r) } != 0 {
        return 0.0;
    }
    let t = |tv: libc::timeval| tv.tv_sec as f64 + tv.tv_usec as f64 / 1e6;
    t(r.ru_utime) + t(r.ru_stime)
}

#[cfg(target_os = "macos")]
fn read(u: &mut Usage) {
    u.cpu_secs = cpu_secs();
    // SAFETY: proc_pidinfo writes at most the size it is given into the
    // zeroed struct; a short answer leaves the fields at zero.
    let mut info: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
    let got = unsafe {
        libc::proc_pidinfo(
            u.pid as libc::c_int,
            libc::PROC_PIDTASKINFO,
            0,
            (&mut info as *mut libc::proc_taskinfo).cast(),
            size,
        )
    };
    if got == size {
        u.memory_bytes = Some(info.pti_resident_size);
        u.threads = Some(info.pti_threadnum as u32);
    }
}

#[cfg(target_os = "linux")]
fn read(u: &mut Usage) {
    u.cpu_secs = cpu_secs();
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            let mut parts = line.split_whitespace();
            match parts.next() {
                Some("VmRSS:") => {
                    u.memory_bytes = parts
                        .next()
                        .and_then(|k| k.parse::<u64>().ok())
                        .map(|k| k * 1024);
                }
                Some("Threads:") => u.threads = parts.next().and_then(|n| n.parse().ok()),
                _ => {}
            }
        }
    }
}

#[cfg(windows)]
fn read(u: &mut Usage) {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let ft = |f: FILETIME| {
        ((u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)) as f64 / 1e7
    };
    // SAFETY: the pseudo-handle of this process needs no closing; each call
    // fills the structs it is handed.
    unsafe {
        let me = GetCurrentProcess();
        let (mut c, mut e, mut k, mut user) = Default::default();
        if GetProcessTimes(me, &mut c, &mut e, &mut k, &mut user).is_ok() {
            u.cpu_secs = ft(k) + ft(user);
        }
        let mut m = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        if GetProcessMemoryInfo(me, &mut m, m.cb).is_ok() {
            u.memory_bytes = Some(m.WorkingSetSize as u64);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_process_reads_some_cpu_and_memory() {
        let mut x = 0u64;
        for i in 0..2_000_000u64 {
            x = x.wrapping_add(i * i);
        }
        assert!(x > 0);
        let u = super::now();
        assert_eq!(u.pid, std::process::id());
        assert!(u.cpu_secs > 0.0);
        assert!(u.memory_bytes.unwrap_or(0) > 0);
    }
}
