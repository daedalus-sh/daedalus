//! Ordered upstream release evidence, independent of image, tag or build
//! identity. Gaps here never authorize an install or imply a digest match.
use std::collections::BTreeMap;
pub mod notes;
pub mod wire;

/// Names only. The edge catalog test checks the entire ordered list
/// against its reviewed container manifests, excluding service bindings.
pub fn curated_containers() -> Vec<&'static str> {
    serde_json::from_str(include_str!("release/containers.json")).expect("curated container names")
}

#[derive(Clone, Copy)]
pub struct Numeric<'a> {
    /// None accepts the common GitHub forms with or without a leading v.
    pub prefix: Option<&'a str>,
    pub segments: usize,
    pub optional_patch: bool,
    pub same_major: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct Release<'a> {
    pub tag: &'a str,
    /// The original tag, or the engine version extracted from a release title.
    pub version_tag: &'a str,
    pub link: &'a str,
    pub prerelease: bool,
    pub notes: Option<&'a str>,
}
#[derive(Debug)]
pub struct Range<'a> {
    pub installed: Option<Release<'a>>,
    /// Known newer stable releases, oldest first. May be incomplete.
    pub newer: Vec<Release<'a>>,
    /// Stable history for notes when the deployed version is unknown.
    /// Never interpret this as an upgrade list.
    pub unpositioned: Vec<Release<'a>>,
    pub latest_seen: Option<Release<'a>>,
    pub coverage: Coverage,
    pub stale: bool,
    pub running_known: bool,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Coverage {
    Partial,
    Complete,
}
impl Numeric<'_> {
    fn version(&self, raw: &str) -> Option<[u64; 4]> {
        let mut parts = [0; 4];
        if !(2..=4).contains(&self.segments) || raw.len() > 128 {
            return None;
        }
        let mut digits = raw.split('.');
        for (i, part) in parts[..self.segments].iter_mut().enumerate() {
            let Some(s) = digits.next() else {
                return (self.optional_patch && self.segments == 3 && i == 2).then_some(parts);
            };
            if !s.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *part = s.parse().ok()?;
        }
        digits.next().is_none().then_some(parts)
    }
    /// A known installed version is already normalized by its source.
    /// A channel (latest, nightly) or digest is not a running version.
    pub fn range<'a>(
        &self,
        rows: impl IntoIterator<Item = Release<'a>>,
        running: Option<&str>,
        partial: bool,
        stale: bool,
    ) -> Result<Range<'a>, &'static str> {
        let installed = running.and_then(|v| self.version(v));
        let mut sorted = BTreeMap::new();
        for row in rows {
            let numeric = match self.prefix {
                Some(prefix) => row.version_tag.strip_prefix(prefix),
                None => Some(row.version_tag.strip_prefix('v').unwrap_or(row.version_tag)),
            };
            let Some(version) = numeric.and_then(|s| self.version(s)) else {
                continue;
            };
            if self.same_major && installed.is_some_and(|n| n[0] != version[0]) {
                continue;
            }
            if sorted.insert(version, row).is_some() {
                return Err("ambiguous release version");
            }
        }
        let mut out = Range {
            installed: None,
            newer: vec![],
            latest_seen: None,
            unpositioned: vec![],
            running_known: installed.is_some(),
            stale,
            coverage: if partial {
                Coverage::Partial
            } else {
                Coverage::Complete
            },
        };
        for (v, row) in sorted {
            if installed == Some(v) {
                out.installed = Some(row)
            }
            if row.prerelease {
                continue;
            }
            out.latest_seen = Some(row);
            if installed.is_some_and(|n| v > n) {
                out.newer.push(row)
            } else if installed.is_none() {
                out.unpositioned.push(row)
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(tag: &str) -> Release<'_> {
        Release {
            tag,
            version_tag: tag,
            link: "https://example.invalid/",
            prerelease: false,
            notes: None,
        }
    }
    #[test]
    fn prerelease_notes_are_kept_without_recommending_them() {
        let rule = Numeric {
            prefix: Some("n8n@"),
            optional_patch: false,
            segments: 3,
            same_major: true,
        };
        let feed = [
            row("n8n@2.10.0"),
            row("n8n@3.0.0"),
            row("latest"),
            Release {
                prerelease: true,
                notes: Some("running notes"),
                ..row("n8n@2.8.0")
            },
            Release {
                prerelease: true,
                ..row("n8n@2.11.0")
            },
            row("n8n@2.9.0"),
        ];
        let r = rule.range(feed, Some("2.8.0"), true, false).unwrap();
        assert_eq!(r.coverage, Coverage::Partial);
        assert_eq!(r.installed.unwrap().notes, Some("running notes"));
        assert_eq!(r.latest_seen.unwrap().tag, "n8n@2.10.0");
        assert_eq!(
            r.newer.iter().map(|r| r.tag).collect::<Vec<_>>(),
            ["n8n@2.9.0", "n8n@2.10.0"]
        );
    }
    #[test]
    fn builds_unknown_running_and_ambiguous_tags() {
        let rule = Numeric {
            prefix: Some("v"),
            optional_patch: false,
            segments: 4,
            same_major: false,
        };
        let feed = [row("v4.0.19.2980"), row("v4.0.19.2979")];
        assert_eq!(
            rule.range(feed, Some("4.0.19.2979"), false, false)
                .unwrap()
                .newer
                .len(),
            1
        );
        for unknown in [
            None,
            Some("latest"),
            Some("4.0.19"),
            Some("4.0.19.+1"),
            Some("sha256:aa"),
        ] {
            let r = rule.range(feed, unknown, false, false).unwrap();
            assert!(!r.running_known);
            assert!(r.newer.is_empty());
        }
        let old = rule.range(feed, Some("4.0.19.2980"), true, true).unwrap();
        assert!(old.stale && old.running_known);
        assert_eq!(old.coverage, Coverage::Partial);
        assert!(rule
            .range([feed[0], row("v4.0.19.02980")], None, false, false)
            .is_err());
    }
}

/// Compare canonical repository digests, never a mutable tag or an image
/// config ID. Private registries and platforms must resolve identity first.
#[derive(Debug, PartialEq, Eq)]
pub enum ArtifactState {
    Unknown,
    Drift,
    Matches,
    RebuiltTag,
}
pub fn artifact(
    declared: &str,
    running: Option<&str>,
    same_tag_now: Option<&str>,
) -> ArtifactState {
    fn valid(id: &str) -> bool {
        id.rsplit_once("@sha256:").is_some_and(|(repo, hash)| {
            !repo.is_empty()
                && repo.split('/').all(|part| !matches!(part, "" | "." | ".."))
                && repo
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"/.-_:".contains(&b))
                && !repo
                    .rsplit('/')
                    .next()
                    .is_some_and(|part| part.contains(':'))
                && !repo.chars().any(char::is_whitespace)
                && hash.len() == 64
                && hash
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        })
    }
    let Some(live) = running.filter(|s| valid(s)) else {
        return ArtifactState::Unknown;
    };
    if !valid(declared) {
        return ArtifactState::Unknown;
    }
    if declared != live {
        return ArtifactState::Drift;
    }
    match same_tag_now {
        None => ArtifactState::Matches,
        Some(tag) if tag == declared => ArtifactState::Matches,
        Some(tag)
            if valid(tag)
                && tag.split_once('@').map(|s| s.0) == declared.split_once('@').map(|s| s.0) =>
        {
            ArtifactState::RebuiltTag
        }
        _ => ArtifactState::Unknown,
    }
}
#[test]
fn a_rebuilt_tag_is_not_a_version_change() {
    let pin = format!("registry.invalid/app@sha256:{}", "a".repeat(64));
    let newer = pin.replace(&"a".repeat(64), &"b".repeat(64));
    assert_eq!(
        artifact(&pin, Some(&pin), Some(&newer)),
        ArtifactState::RebuiltTag
    );
    assert_eq!(artifact(&pin, Some(&newer), None), ArtifactState::Drift);
    assert_eq!(
        artifact(&pin, Some("registry.invalid/app:latest"), None),
        ArtifactState::Unknown
    );
    assert_eq!(artifact(&pin, Some(&pin), None), ArtifactState::Matches);
}
