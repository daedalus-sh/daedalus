//! `versionGap` and `commitsSince` (`app/src/lib/dashboard/github.ts`) as
//! Node computes them, over a page the reader already validated. These are
//! the values the browser renders, so Node's quirks are kept: a running
//! version is compared segment by segment as JavaScript numbers, and one
//! that is not a number of that shape is simply never behind.
use super::super::{Release, Source};
use daedalus_queries::release::{
    notes,
    wire::{Commit, CommitGap, ReleaseNote, Section, VersionGap},
};
use serde::Deserialize;

const MAX_RELEASES: usize = 8;

/// `String.prototype.slice(0, n)` in UTF-16 code units. A cut through a
/// surrogate pair stops before it: UTF-8 cannot carry the lone half.
pub(super) fn js_slice(s: &str, n: usize) -> &str {
    let mut units = 0;
    for (index, c) in s.char_indices() {
        units += c.len_utf16();
        if units > n {
            return &s[..index];
        }
    }
    s
}

/// ECMAScript white space and line terminators (`\s`, `trim`).
pub(super) fn js_space(c: char) -> bool {
    c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace())
}

/// `Number(string)`: StringToNumber, for the version segments `cmp` reads.
pub(super) fn js_number(s: &str) -> f64 {
    let t = s.trim_matches(js_space);
    if t.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(digits) = t.strip_prefix(prefix) {
            if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
                return f64::NAN;
            }
            return digits.chars().fold(0.0, |n, c| {
                n * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0))
            });
        }
    }
    let (sign, body) = match t.as_bytes()[0] {
        b'+' => (1.0, &t[1..]),
        b'-' => (-1.0, &t[1..]),
        _ => (1.0, t),
    };
    if body == "Infinity" {
        return sign * f64::INFINITY;
    }
    // StrUnsignedDecimalLiteral: digits, an optional fraction, an optional
    // exponent; at least one digit before the exponent.
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(i) => (&body[..i], Some(&body[i + 1..])),
        None => (body, None),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let exp_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['+', '-']).unwrap_or(e);
        !e.is_empty() && digits(e)
    });
    if !(digits(int) && digits(frac) && (int.len() + frac.len() > 0) && exp_ok) {
        return f64::NAN;
    }
    body.parse::<f64>().map_or(f64::NAN, |n| sign * n)
}

/// `cmp` in github.ts: a NaN difference is returned as it is, so it is
/// neither above nor below anything.
pub(super) fn cmp(a: &str, b: &str) -> f64 {
    let pa: Vec<f64> = a.split('.').map(js_number).collect();
    let pb: Vec<f64> = b.split('.').map(js_number).collect();
    for i in 0..pa.len().max(pb.len()) {
        let d = pa.get(i).copied().unwrap_or(0.0) - pb.get(i).copied().unwrap_or(0.0);
        if d != 0.0 {
            return d;
        }
    }
    0.0
}

pub(super) struct Forge {
    pub(super) name: String,
    pub(super) github: bool,
}

/// `forge(repo)`: `owner/name` is GitHub, `host/owner/name` a Forgejo.
pub(super) fn forge(repo: &str) -> Forge {
    let mut parts = repo.split('/');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(host), Some(_), Some(_)) => Forge {
            name: host.to_owned(),
            github: false,
        },
        _ => Forge {
            name: "GitHub".into(),
            github: true,
        },
    }
}

pub(super) fn unanswered(source: &Source, repo: &str, running: Option<&str>) -> VersionGap {
    let where_ = if source.kind == super::super::Kind::Python {
        Forge {
            name: "python.org".into(),
            github: false,
        }
    } else {
        forge(repo)
    };
    VersionGap {
        installed: running.map(str::to_owned),
        latest: None,
        behind: vec![],
        releases: vec![],
        note: Some(if where_.github {
            "GitHub did not answer — its unauthenticated rate limit is 60 requests an hour".into()
        } else {
            format!("{} did not answer", where_.name)
        }),
    }
}

pub(super) fn channel() -> VersionGap {
    VersionGap {
        installed: None,
        latest: None,
        behind: vec![],
        releases: vec![],
        note: Some("this pin names a channel, so there is no version to compare against".into()),
    }
}

fn body(md: &str) -> (Vec<Section>, bool) {
    #[derive(Deserialize)]
    struct Parsed {
        sections: Vec<Section>,
        truncated: bool,
    }
    let parsed: Parsed = serde_json::from_value(notes::parse(md)).unwrap_or(Parsed {
        sections: vec![],
        truncated: false,
    });
    (parsed.sections, parsed.truncated)
}

/// `versionGap(repo, running, opts)` over the releases `repo` answered with
/// (drafts already dropped), newest first as published. `repo` is the name
/// the row shows: a manual pin's own spelling of its upstream.
pub(super) fn version_gap(
    source: &Source,
    repo: &str,
    list: &[Release],
    running: Option<&str>,
) -> VersionGap {
    let mut installed = running.map(str::to_owned);
    let mut unplaced = false;
    if let (Some(_), Some(run)) = (source.node_by_name(""), running) {
        let bare = run.strip_prefix('v').unwrap_or(run);
        let own = list.iter().find(|r| {
            source.node_tag(&r.tag_name) == Some(bare)
                || r.tag_name == run
                || r.name.as_deref().unwrap_or("").contains(bare)
        });
        match own.and_then(|r| {
            source
                .node_by_name(r.name.as_deref().unwrap_or(""))
                .flatten()
        }) {
            Some(translated) => installed = Some(translated.to_owned()),
            None => {
                unplaced = true;
                installed = None;
            }
        }
    }
    let major = installed
        .as_deref()
        .map(|v| v.split('.').next().unwrap_or(""));
    let mut parsed: Vec<(&Release, &str)> = list
        .iter()
        .filter_map(|r| {
            let version = match source.node_by_name(r.name.as_deref().unwrap_or("")) {
                Some(by_name) => by_name,
                None => source.node_tag(&r.tag_name),
            }?;
            Some((r, version))
        })
        .filter(|(_, v)| {
            !source.same_major() || major.is_none_or(|m| v.split('.').next() == Some(m))
        })
        .collect();
    // Array.prototype.sort is stable, and a comparator answering NaN means 0.
    parsed.sort_by(|a, b| {
        let d = cmp(b.1, a.1);
        if d > 0.0 {
            std::cmp::Ordering::Greater
        } else if d < 0.0 {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Equal
        }
    });
    let stable: Vec<&(&Release, &str)> = parsed.iter().filter(|(r, _)| !r.prerelease).collect();
    let latest = stable.first().map(|(_, v)| (*v).to_owned());
    let behind: Vec<String> = match installed.as_deref() {
        None => vec![],
        Some(i) => stable
            .iter()
            .filter(|(_, v)| cmp(v, i) > 0.0)
            .map(|(_, v)| (*v).to_owned())
            .rev()
            .collect(),
    };
    let wanted: Vec<String> = match installed.as_deref() {
        Some(i) => behind.iter().cloned().chain([i.to_owned()]).collect(),
        None if source.notes_when_unknown => stable
            .iter()
            .take(MAX_RELEASES)
            .map(|(_, v)| (*v).to_owned())
            .collect(),
        None => behind.clone(),
    };
    let releases = parsed
        .iter()
        .filter(|(_, v)| wanted.iter().any(|w| w == v))
        .take(MAX_RELEASES)
        .map(|(r, v)| {
            let (sections, truncated) = body(r.body.as_deref().unwrap_or(""));
            ReleaseNote {
                version: (*v).to_owned(),
                date: js_slice(r.published_at.as_deref().unwrap_or(""), 10).to_owned(),
                // Always present: the page was validated against the repo.
                url: r.html_url.clone(),
                sections,
                truncated,
            }
        })
        .collect();
    VersionGap {
        installed,
        latest,
        behind,
        releases,
        note: unplaced.then(|| {
            format!(
                "{} is not among {repo}'s releases — cannot say how far behind",
                running.unwrap_or("")
            )
        }),
    }
}

/// The compare body, as loosely as Node reads it: every field may be
/// absent or null. A field of another type fails the decode, and the row
/// reads as unanswered.
#[derive(Deserialize)]
pub(super) struct Comparison {
    commits: Option<Vec<Row>>,
    base_commit: Option<Base>,
}
#[derive(Deserialize)]
struct Row {
    sha: Option<String>,
    html_url: Option<String>,
    commit: Option<Detail>,
}
#[derive(Deserialize)]
struct Detail {
    author: Option<Author>,
    message: Option<String>,
}
#[derive(Deserialize)]
struct Author {
    date: Option<String>,
}
#[derive(Deserialize)]
struct Base {
    commit: Option<BaseDetail>,
}
#[derive(Deserialize)]
struct BaseDetail {
    author: Option<Author>,
}

impl Comparison {
    /// Only an object: serde would otherwise read a struct from an array.
    pub(super) fn decode(bytes: &[u8]) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        if !value.is_object() {
            return None;
        }
        serde_json::from_value(value).ok()
    }
}

/// `commitsSince(repo, sha, branch)` once the comparison is known, or
/// `None` when GitHub would not answer.
pub(super) fn commit_gap(repo: &str, sha: &str, body: Option<&Comparison>) -> CommitGap {
    let Some(body) = body else {
        return CommitGap {
            running: Some(sha.to_owned()),
            built_on: None,
            behind: vec![],
            note: Some("GitHub would not answer".into()),
        };
    };
    fn date(a: &Option<Author>) -> Option<&str> {
        a.as_ref().and_then(|a| a.date.as_deref())
    }
    CommitGap {
        running: Some(sha.to_owned()),
        built_on: body
            .base_commit
            .as_ref()
            .and_then(|b| b.commit.as_ref())
            .and_then(|c| date(&c.author))
            .map(|d| js_slice(d, 10).to_owned()),
        behind: body
            .commits
            .iter()
            .flatten()
            .map(|c| {
                let sha = c.sha.as_deref().unwrap_or("");
                let detail = c.commit.as_ref();
                Commit {
                    sha: js_slice(sha, 7).to_owned(),
                    date: js_slice(detail.and_then(|d| date(&d.author)).unwrap_or(""), 10)
                        .to_owned(),
                    subject: detail
                        .and_then(|d| d.message.as_deref())
                        .unwrap_or("")
                        .split('\n')
                        .next()
                        .unwrap_or("")
                        .to_owned(),
                    url: c
                        .html_url
                        .clone()
                        .unwrap_or_else(|| format!("https://github.com/{repo}/commit/{sha}")),
                }
            })
            .collect(),
        note: None,
    }
}

pub(super) const EMPTY_COMMITS: CommitGap = CommitGap {
    running: None,
    built_on: None,
    behind: vec![],
    note: None,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_comparison_follow_javascript() {
        for (s, n) in [
            ("", 0.0),
            (" 12 ", 12.0),
            ("0x10", 16.0),
            ("1e2", 100.0),
            (".5", 0.5),
            ("5.", 5.0),
            ("+3", 3.0),
        ] {
            assert_eq!(js_number(s), n, "{s:?}");
        }
        for s in [
            "0-slim", "inf", "NaN", "infinity", ".", "e5", "1e", "-0x1", "0x", "1_0",
        ] {
            assert!(js_number(s).is_nan(), "{s:?}");
        }
        assert_eq!(js_number("-Infinity"), f64::NEG_INFINITY);
        assert!(cmp("2.1.1", "2.1") > 0.0);
        assert_eq!(cmp("2.1.0", "2.1"), 0.0);
        assert!(cmp("26.15.1", "26.15.0-slim").is_nan());
        assert!(cmp("4.0.19.2980", "4.0.19.2979") > 0.0);
        assert_eq!(js_slice("2026-11-23T07:01:00Z", 10), "2026-11-23");
        assert_eq!(js_slice("a🦀b", 2), "a");
    }
}
