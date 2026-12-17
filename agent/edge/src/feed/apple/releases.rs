//! The pieces of `macosReleases` and `iosReleases`
//! (`app/src/lib/dashboard/{macos,ios}-releases.ts`) that read no network:
//! the running version, version order, the version feed's builds, the
//! security page's count and the list row's line. The reader's
//! `Live::apple` (`feed/live/vendors.rs`) puts them together over its own
//! fetches.
use serde_json::Value;
use std::collections::BTreeMap;

/// `splitRunning`: "26.6.1 (25G76)" or "26.6.1" into version and build.
pub(in crate::feed) fn split_running(os_version: &str) -> (String, Option<String>) {
    let b = os_version.as_bytes();
    let mut i = 0;
    let digits = |i: &mut usize| {
        let start = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        *i > start
    };
    if !digits(&mut i) {
        return (os_version.to_owned(), None);
    }
    loop {
        let mut j = i;
        if j < b.len() && b[j] == b'.' {
            j += 1;
            if digits(&mut j) {
                i = j;
                continue;
            }
        }
        break;
    }
    let version = os_version[..i].to_owned();
    let rest = os_version[i..].trim_start_matches([' ', '\t', '\n', '\r']);
    let build = rest
        .strip_prefix('(')
        .and_then(|r| r.split_once(')'))
        .map(|(b, _)| b)
        .filter(|b| !b.is_empty())
        .map(str::to_owned);
    (version, build)
}

/// JavaScript's `parseInt(s, 10) || 0` on a version part.
fn int(s: &str) -> i64 {
    let s = s.trim_start();
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, s.strip_prefix('+').unwrap_or(s)),
    };
    let n: String = rest.chars().take_while(char::is_ascii_digit).collect();
    n.parse::<i64>().map_or(0, |n| sign * n)
}

pub(in crate::feed) fn parts(v: &str) -> Vec<i64> {
    v.split('.').map(int).collect()
}

/// `compareVersions`: positive when `a` is newer.
pub(in crate::feed) fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    let (x, y) = (parts(a), parts(b));
    for i in 0..x.len().max(y.len()) {
        let d = x.get(i).unwrap_or(&0) - y.get(i).unwrap_or(&0);
        if d != 0 {
            return d.cmp(&0);
        }
    }
    std::cmp::Ordering::Equal
}

pub(in crate::feed) struct Build {
    build: String,
    devices: Vec<String>,
}
pub(in crate::feed) type Feed = BTreeMap<String, Vec<Build>>;

/// `parsePmv(text, set)`: version → its builds, each once. `None` where
/// Node's parse throws.
pub(in crate::feed) fn feed(bytes: &[u8], set: &str) -> Option<Feed> {
    let body: Value = serde_json::from_slice(bytes).ok()?;
    let mut out = Feed::new();
    let Some(rows) = body["PublicAssetSets"][set].as_array() else {
        return Some(out);
    };
    for a in rows {
        let (Some(version), Some(build)) = (a["ProductVersion"].as_str(), a["Build"].as_str())
        else {
            continue;
        };
        let list = out.entry(version.to_owned()).or_default();
        if !list.iter().any(|b| b.build == build) {
            let devices = a["SupportedDevices"]
                .as_array()
                .map(|d| {
                    d.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            list.push(Build {
                build: build.to_owned(),
                devices,
            });
        }
    }
    Some(out)
}

/// The version's builds as Node looks them up: `feedVersion` ("27.0" for a
/// bare "27") first, then the version as printed.
pub(in crate::feed) fn builds<'a>(feed: &'a Feed, version: &str) -> Option<&'a [Build]> {
    feed.get(&feed_version(version))
        .or_else(|| feed.get(version))
        .map(Vec::as_slice)
}

pub(in crate::feed) fn feed_version(version: &str) -> String {
    if version.contains('.') {
        version.to_owned()
    } else {
        format!("{version}.0")
    }
}

/// `buildFor`: the build listing the target, else the lowest-numbered one.
pub(in crate::feed) fn build_for(builds: &[&Build], target: Option<&str>) -> Option<String> {
    if let Some(t) = target {
        if let Some(b) = builds.iter().find(|b| b.devices.iter().any(|d| d == t)) {
            return Some(b.build.clone());
        }
    }
    // `parseInt(b.replace(/^\d+[A-Z]/, ''), 10) || 0`, sorted stably.
    let n = |b: &str| {
        let digits = b.bytes().take_while(u8::is_ascii_digit).count();
        let rest = match b.as_bytes()[digits..].first() {
            Some(c) if digits > 0 && c.is_ascii_uppercase() => &b[digits + 1..],
            _ => b,
        };
        int(rest)
    };
    let mut sorted: Vec<_> = builds.to_vec();
    sorted.sort_by_key(|b| n(&b.build));
    sorted.first().map(|b| b.build.clone())
}

/// `iosBuildFor`: among the builds listing the model, or else those for any
/// device of the system's family.
pub(in crate::feed) fn ios_build_for(
    builds: Option<&[Build]>,
    os: &str,
    model: Option<&str>,
) -> Option<String> {
    let builds = builds?;
    let family: &[&str] = match os {
        "ios" => &["iPhone", "iPod"],
        "ipados" => &["iPad"],
        _ => &["Watch"],
    };
    let mine: Vec<&Build> = match model {
        Some(m) => builds
            .iter()
            .filter(|b| b.devices.iter().any(|d| d == m))
            .collect(),
        None => vec![],
    };
    let pool = if mine.is_empty() {
        builds
            .iter()
            .filter(|b| {
                b.devices
                    .iter()
                    .any(|d| family.iter().any(|f| d.starts_with(f)))
            })
            .collect()
    } else {
        mine
    };
    build_for(&pool, None)
}

/// `parseSecurityPage`: the distinct CVE ids, or Apple's line that there
/// are none, or neither.
pub(in crate::feed) fn security_page(html: &str) -> (Option<usize>, Option<String>) {
    match super::security::security(html) {
        Some(n) if n > 0 => (Some(n), None),
        Some(_) => {
            let text = super::security::text(html);
            let line = "This update has no published CVE entries";
            let at = text.find(line).map_or(0, |i| i + line.len());
            let period = text[at..].starts_with('.');
            (
                Some(0),
                Some(format!("{line}{}", if period { "." } else { "" })),
            )
        }
        None => (None, None),
    }
}

/// `releaseSummary`: one line for a list row.
pub(in crate::feed) fn summary(cves: Option<usize>, note: Option<String>) -> Option<String> {
    match cves {
        Some(1) => Some("1 security fix".to_owned()),
        Some(n) if n > 0 => Some(format!("{n} security fixes")),
        _ => note,
    }
}

/// The table's rows for one system, as the security module reads them.
pub(in crate::feed) fn table(os: &str, html: &str) -> Option<Vec<Value>> {
    super::security::table(os, html)
}

pub(in crate::feed) use super::docc::{pages as notes_pages, parse as notes};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_versions_split_as_node_splits_them() {
        let s = |v: &str| split_running(v);
        assert_eq!(s("26.6.1 (25G76)"), ("26.6.1".into(), Some("25G76".into())));
        assert_eq!(s("26.6.1"), ("26.6.1".into(), None));
        assert_eq!(s("27"), ("27".into(), None));
        assert_eq!(s("27.1.(x)"), ("27.1".into(), None));
        assert_eq!(s("beta"), ("beta".into(), None));
        assert_eq!(s("26.2 ()"), ("26.2".into(), None));
    }

    #[test]
    fn builds_pick_the_target_then_the_lowest_number() {
        let f = feed(
            br#"{"PublicAssetSets":{"macOS":[
 {"ProductVersion":"26.0","Build":"25A5428","SupportedDevices":["Mac16,1"]},
 {"ProductVersion":"26.0","Build":"25A428","SupportedDevices":["Mac14,3"]},
 {"ProductVersion":"26.0","Build":"25A428","SupportedDevices":["dup"]}]}}"#,
            "macOS",
        )
        .unwrap();
        let b: Vec<&Build> = builds(&f, "26").unwrap().iter().collect();
        assert_eq!(b.len(), 2);
        assert_eq!(build_for(&b, None).as_deref(), Some("25A428"));
        assert_eq!(build_for(&b, Some("Mac16,1")).as_deref(), Some("25A5428"));
        assert_eq!(compare("26.10", "26.9"), std::cmp::Ordering::Greater);
        assert_eq!(compare("27", "27.0"), std::cmp::Ordering::Equal);
    }

    #[test]
    fn summaries_count_or_quote() {
        assert_eq!(summary(Some(1), None).as_deref(), Some("1 security fix"));
        assert_eq!(
            summary(Some(23), None).as_deref(),
            Some("23 security fixes")
        );
        assert_eq!(summary(Some(0), Some("x".into())).as_deref(), Some("x"));
        assert_eq!(
            security_page("<p>This update has no published CVE entries.</p>"),
            (
                Some(0),
                Some("This update has no published CVE entries.".into())
            )
        );
        assert_eq!(security_page("<p>nothing</p>"), (None, None));
    }
}
