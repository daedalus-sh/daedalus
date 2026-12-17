//! Read-only evidence for comparing installer selection with the controller.
//! Only the GitHub API is contacted. A matching asset is never downloaded,
//! written to a node policy, or treated as authority to update.
use super::{bounded, get, Failure};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    io,
    time::{Duration, Instant},
};

const RUNNER: &str = "actions/runner";
const LEMONADE: &str = "lemonade-sdk/lemonade";
const PAGE: usize = 30;
type PageRead = Result<(Vec<u8>, bool, Option<u64>), Failure>;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

enum Target<'a> {
    Runner(&'static str, &'static str, &'static str),
    Windows,
    Mac,
    Fedora(&'a str, &'static str),
    Debian(&'static str),
}

fn numeric(v: &str, calendar: bool) -> Option<[u64; 3]> {
    let mut parts = v.split('.');
    let mut numbers = [0; 3];
    for (i, n) in numbers.iter_mut().enumerate() {
        let part = parts.next()?;
        if !part.bytes().all(|b| b.is_ascii_digit())
            || (calendar && ((i == 0 && part.len() != 4) || (i == 1 && part.len() > 2)))
        {
            return None;
        }
        *n = part.parse().ok()?;
    }
    parts.next().is_none().then_some(numbers)
}

impl<'a> Target<'a> {
    fn parse(args: &'a [String]) -> Option<(Self, Option<&'a str>)> {
        let [provider, os, arch, extra @ ..] = args else {
            return None;
        };
        let (cpu, deb, rpm) = match arch.as_str() {
            "arm64" | "aarch64" => ("arm64", "arm64", "aarch64"),
            "x86_64" | "amd64" => ("x64", "amd64", "x86_64"),
            _ => return None,
        };
        if provider == "runner" && extra.is_empty() {
            let (platform, ext) = match os.as_str() {
                "windows" => ("win", "zip"),
                "macos" => ("osx", "tar.gz"),
                "linux" => ("linux", "tar.gz"),
                _ => return None,
            };
            return Some((Self::Runner(platform, cpu, ext), None));
        }
        if provider != "lemonade" {
            return None;
        }
        let (details, wanted) = match extra {
            [rest @ .., flag, ver] if flag == "--version" && ver.len() <= 64 => {
                let raw = ver.trim();
                let v = raw.strip_prefix(['v', 'V']).unwrap_or(raw);
                numeric(v, true)?;
                (rest, Some(v))
            }
            _ => (extra, None),
        };
        let target = match (os.as_str(), details) {
            ("windows", []) => Self::Windows,
            ("macos", []) => Self::Mac,
            ("linux", [distro, release]) if distro.len() <= 100 && release.len() <= 64 => {
                let distro = distro.to_ascii_lowercase();
                if distro.contains("fedora") {
                    let major = release.split('.').next()?;
                    if major.is_empty() || !major.bytes().all(|b| b.is_ascii_digit()) {
                        return None;
                    }
                    Self::Fedora(major, rpm)
                } else if distro.contains("ubuntu") || distro.contains("debian") {
                    Self::Debian(deb)
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        Some((target, wanted))
    }

    fn repo(&self) -> &'static str {
        if matches!(self, Self::Runner(..)) {
            RUNNER
        } else {
            LEMONADE
        }
    }

    fn accepts(&self, v: &str, name: &str) -> bool {
        if name.len() > 255 {
            return false;
        }
        match self {
            Self::Runner(os, cpu, ext) => name == format!("actions-runner-{os}-{cpu}-{v}.{ext}"),
            Self::Windows => name == "lemonade.msi",
            Self::Mac => name == format!("Lemonade-{v}-Darwin.pkg"),
            Self::Fedora(major, cpu) => name == format!("lemonade-server-{v}-fc{major}.{cpu}.rpm"),
            Self::Debian(cpu) => name
                .strip_prefix(&format!("lemonade-server_{v}-"))
                .and_then(|s| s.strip_suffix(&format!("_{cpu}.deb")))
                .and_then(|s| {
                    s.strip_prefix("debian")
                        .or_else(|| s.strip_prefix("ubuntu"))
                })
                .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit())),
        }
    }

    fn candidate(&self, row: &Release, partial: bool) -> Option<Value> {
        let tag = &row.tag_name;
        let version = tag.strip_prefix('v')?;
        numeric(version, self.repo() == LEMONADE)?;
        let mut assets = row.assets.iter().filter(|a| self.accepts(version, &a.name));
        let asset = assets.next()?;
        let limit = if self.repo() == RUNNER {
            1 << 30
        } else {
            2 << 30
        };
        let (alg, sha) = asset.digest.as_deref()?.split_once(':')?;
        if assets.next().is_some()
            || !(1..=limit).contains(&asset.size)
            || asset.browser_download_url
                != format!(
                    "https://github.com/{}/releases/download/{tag}/{}",
                    self.repo(),
                    asset.name
                )
            || !alg.eq_ignore_ascii_case("sha256")
            || sha.len() != 64
            || !sha.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return None;
        }
        Some(
            json!({"repo":self.repo(),"version":tag,"url":asset.browser_download_url,
            "size":asset.size,"sha256":sha.to_ascii_lowercase(),"partial":partial}),
        )
    }
}

// Node uses publication order for the runner and calendar order for Lemonade.
// Inspect at most the same 60 releases. Never follow a Link header URL or
// silently use an older release if the selected installer has no digest.
fn resolve(
    target: &Target<'_>,
    wanted: Option<&str>,
    mut read: impl FnMut(&str) -> PageRead,
) -> Result<Value, Failure> {
    let mut selected = None;
    let mut seen = BTreeSet::new();
    let mut partial = false;
    for page in 1..=2 {
        let url = format!(
            "https://api.github.com/repos/{}/releases?per_page={PAGE}&page={page}",
            target.repo()
        );
        let (bytes, more, backoff) = read(&url)?;
        let releases: Vec<Release> =
            serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)?;
        if releases.len() > PAGE {
            return Err(Failure::Invalid);
        }
        partial = more || releases.len() == PAGE;
        for row in releases {
            if row.tag_name.is_empty()
                || row.tag_name.len() > 256
                || row.assets.len() > 256
                || !seen.insert(row.tag_name.clone())
            {
                return Err(Failure::Invalid);
            }
            if row.draft || row.prerelease {
                continue;
            }
            if target.repo() == RUNNER {
                return target.candidate(&row, partial).ok_or(Failure::Invalid);
            }
            let Some(v) = row.tag_name.strip_prefix('v') else {
                continue;
            };
            let Some(key) = numeric(v, true) else {
                continue;
            };
            if row.tag_name.len() > 64 || wanted.is_some_and(|w| w != v) {
                continue;
            }
            if selected.as_ref().is_none_or(|(last, _)| key > *last) {
                selected = Some((key, row));
            }
        }
        if !partial || backoff.is_some() || (wanted.is_some() && selected.is_some()) {
            break;
        }
    }
    let (_, row) = selected.ok_or(Failure::Unavailable)?;
    target.candidate(&row, partial).ok_or(Failure::Invalid)
}

/// `resolveRunnerRelease` / `resolveLemonadeRelease` for the live reader: the
/// pin `{version, url, size, sha256}`, or `None` where Node answers `ok: false`.
pub(super) fn select(
    q: &daedalus_queries::release::wire::InstallerQuery,
    read: impl FnMut(&str) -> PageRead,
) -> Option<Value> {
    use daedalus_queries::release::wire::InstallerKind;
    let mut args = vec![
        match q.provider {
            InstallerKind::Runner => "runner",
            InstallerKind::Lemonade => "lemonade",
        }
        .to_owned(),
        q.os.clone(),
        q.arch.clone(),
    ];
    if q.provider == InstallerKind::Lemonade && q.os == "linux" {
        args.extend([q.os_name.clone(), q.os_version.clone()]);
    }
    if let Some(v) = &q.version {
        args.extend(["--version".to_owned(), v.clone()]);
    }
    let (target, wanted) = Target::parse(&args)?;
    let mut pin = resolve(&target, wanted, read).ok()?;
    let pin = pin.as_object_mut()?;
    pin.remove("repo");
    pin.remove("partial");
    Some(Value::Object(std::mem::take(pin)))
}

pub(super) fn check(args: &[String]) -> io::Result<()> {
    let (target, wanted) = Target::parse(args).ok_or_else(|| {
        io::Error::other("expected runner|lemonade OS ARCH [DISTRO RELEASE] [--version VERSION]")
    })?;
    let deadline = Instant::now() + Duration::from_secs(15);
    let result = resolve(&target, wanted, |url| {
        let left = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or(Failure::Unavailable)?;
        let (response, more, backoff) = get(url, left.min(Duration::from_secs(6)))?;
        Ok((bounded(response.into_reader())?, more, backoff))
    })
    .map_err(|e| io::Error::other(format!("installer metadata unavailable: {e:?}")))?;
    println!("{result}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(repo: &str, tag: &str, name: &str) -> Value {
        json!({"tag_name":tag,"draft":false,"prerelease":false,"assets":[{"name":name,
            "size":42,"digest":format!("sha256:{}","A".repeat(64)),
            "browser_download_url":format!("https://github.com/{repo}/releases/download/{tag}/{name}")}]})
    }
    fn project(args: &str, rows: Value) -> Option<Value> {
        let input: Vec<_> = args.split_whitespace().map(str::to_owned).collect();
        let (target, wanted) = Target::parse(&input)?;
        resolve(&target, wanted, |_| {
            Ok((rows.to_string().into_bytes(), false, None))
        })
        .ok()
    }
    #[test]
    fn matched_release_and_platform_are_exact() {
        for (args, repo, tag, file) in [
            (
                "runner macos aarch64",
                RUNNER,
                "v2.330.0",
                "actions-runner-osx-arm64-2.330.0.tar.gz",
            ),
            (
                "runner windows amd64",
                RUNNER,
                "v2.330.0",
                "actions-runner-win-x64-2.330.0.zip",
            ),
            (
                "lemonade linux x86_64 Ubuntu 24.04",
                LEMONADE,
                "v2026.40.0",
                "lemonade-server_2026.40.0-debian13_amd64.deb",
            ),
            (
                "lemonade linux arm64 Fedora 44",
                LEMONADE,
                "v2026.40.0",
                "lemonade-server-2026.40.0-fc44.aarch64.rpm",
            ),
            (
                "lemonade macos arm64",
                LEMONADE,
                "v2026.40.0",
                "Lemonade-2026.40.0-Darwin.pkg",
            ),
        ] {
            let hit = project(args, json!([row(repo, tag, file)])).unwrap();
            assert_eq!(hit["sha256"], "a".repeat(64));
            assert_eq!(hit["version"], tag);
        }
        assert!(project(
            "lemonade linux arm64 Fedora 43",
            json!([row(
                LEMONADE,
                "v2026.40.0",
                "lemonade-server-2026.40.0-fc44.aarch64.rpm"
            )])
        )
        .is_none());
    }

    #[test]
    fn calendar_order_explicit_version_and_no_fallback_on_invalid_asset() {
        let args = "lemonade windows x86_64";
        let old = row(LEMONADE, "v2026.9.0", "lemonade.msi");
        let new = row(LEMONADE, "v2026.40.0", "lemonade.msi");
        let mut draft = row(LEMONADE, "v2026.41.0", "lemonade.msi");
        draft["draft"] = json!(true);
        assert_eq!(
            project(args, json!([old, new, draft])).unwrap()["version"],
            "v2026.40.0"
        );
        assert_eq!(
            project(&format!("{args} --version 2026.9.0"), json!([old, new])).unwrap()["version"],
            "v2026.9.0"
        );
        for (key, bad) in [
            ("size", json!(0)),
            ("size", json!(2147483649_u64)),
            ("digest", Value::Null),
            ("digest", json!("sha256:bad")),
            (
                "browser_download_url",
                json!("https://example.org/lemonade.msi"),
            ),
        ] {
            let mut broken = new.clone();
            broken["assets"][0][key] = bad;
            assert!(project(args, json!([old, broken])).is_none());
        }
        let mut duplicate = new.clone();
        duplicate["assets"]
            .as_array_mut()
            .unwrap()
            .push(new["assets"][0].clone());
        assert!(project(args, json!([duplicate])).is_none());
    }

    #[test]
    fn pagination_stops_on_quota_and_rejects_overlap() {
        let bytes = json!([row(LEMONADE, "v2026.40.0", "lemonade.msi")])
            .to_string()
            .into_bytes();
        let result = resolve(&Target::Windows, None, |url| {
            assert_eq!(
                url,
                "https://api.github.com/repos/lemonade-sdk/lemonade/releases?per_page=30&page=1"
            );
            Ok((bytes.clone(), true, Some(60)))
        })
        .unwrap();
        assert_eq!(result["partial"], true);
        assert_eq!(
            resolve(&Target::Windows, None, |_| Ok((bytes.clone(), true, None))),
            Err(Failure::Invalid)
        );
    }
}
