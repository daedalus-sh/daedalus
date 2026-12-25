//! What the systems answer, taken apart: text in, facts out, and None for what
//! is not in it. The readers themselves are `os/*/here.rs`.

use super::{Arch, System};
use crate::telemetry::parse::linux_sys;

/// The processor's name without what its maker adds for a lawyer.
pub fn chip(name: &str) -> Option<String> {
    let name = name.split(" @ ").next().unwrap_or(name);
    let plain = name
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("(tm)", "");
    let words = plain.split_whitespace().filter(|w| *w != "CPU");
    Some(words.collect::<Vec<_>>().join(" ")).filter(|n| !n.is_empty())
}

pub fn arch(word: &str) -> Arch {
    match word.trim().to_ascii_lowercase().as_str() {
        "x86_64" | "amd64" => Arch::X64,
        "aarch64" | "arm64" => Arch::Arm64,
        _ => Arch::Other,
    }
}

/// `sysctl hw.optional.arm64 kern.hv_support hw.memsize machdep.cpu.brand_string`:
/// `NAME: VALUE` for each it knows. An Intel Mac does not know the first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MacChip {
    pub arch: Option<Arch>,
    pub chip: Option<String>,
    pub memory: Option<u64>,
    pub virtualization: Option<bool>,
}

pub fn mac_chip(sysctl: &str) -> MacChip {
    let of = |name: &str| {
        let mut all = sysctl.lines().filter_map(|l| l.split_once(':'));
        all.find(|(k, _)| k.trim() == name).map(|(_, v)| v.trim())
    };
    let brand = of("machdep.cpu.brand_string").unwrap_or_default();
    MacChip {
        arch: match of("hw.optional.arm64") {
            Some("1") => Some(Arch::Arm64),
            _ if brand.contains("Intel") => Some(Arch::X64),
            _ => None,
        },
        chip: chip(brand),
        memory: of("hw.memsize").and_then(|v| v.parse().ok()),
        virtualization: match of("kern.hv_support") {
            Some("1") => Some(true),
            Some("0") => Some(false),
            _ => None,
        },
    }
}

/// `sw_vers`.
pub fn mac_system(sw_vers: &str) -> Option<System> {
    let of = |name: &str| {
        let mut all = sw_vers.lines().filter_map(|l| l.split_once(':'));
        all.find(|(k, _)| k.trim() == name).map(|(_, v)| v.trim())
    };
    let version = of("ProductVersion").filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))?;
    Some(System {
        name: "macOS".into(),
        version: version.into(),
        ..System::default()
    })
}

/// /etc/os-release.
pub fn linux_system(os_release: &str) -> Option<System> {
    let r = linux_sys::os_release(os_release);
    let (name, version) = linux_sys::os_name_version(&r);
    let ids = [r.get("ID"), r.get("ID_LIKE")];
    let ids = ids.into_iter().flatten().flat_map(|l| l.split_whitespace());
    (!name.is_empty()).then(|| System {
        name,
        version,
        build: None,
        like: ids.map(str::to_lowercase).collect(),
    })
}

/// `podman --version`: "podman version 4.3.1".
pub fn podman(said: &str) -> Option<(u32, u32)> {
    let version = said.trim().strip_prefix("podman version ")?;
    let mut n = version.split('.');
    Some((n.next()?.parse().ok()?, n.next()?.parse().ok()?))
}

/// Windows' name and version as its status shows them: "Windows 11 Pro" and
/// "24H2 (26100.1742)".
pub fn windows_system(name: &str, version: &str) -> Option<System> {
    let (shown, build) = match version.split_once(" (") {
        Some((shown, build)) => (shown, build.trim_end_matches(')')),
        None => ("", version),
    };
    let build = build.split('.').next()?.trim().parse().ok()?;
    (!name.is_empty()).then(|| System {
        name: name.into(),
        version: shown.into(),
        build: Some(build),
        like: Vec::new(),
    })
}
