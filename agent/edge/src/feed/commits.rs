//! Branch builds have commit evidence only. Divergence is never an empty gap.
use super::{bounded, get, Failure, Source};
use serde::Deserialize;
use std::{collections::BTreeSet, io, time::Duration};

#[derive(Deserialize)]
struct Comparison {
    status: String,
    ahead_by: usize,
    behind_by: usize,
    total_commits: usize,
    base_commit: Commit,
    commits: Vec<Commit>,
}

#[derive(Deserialize)]
struct Commit {
    sha: String,
    html_url: String,
    commit: Detail,
}
#[derive(Deserialize)]
struct Detail {
    author: Author,
    message: String,
}
#[derive(Deserialize)]
struct Author {
    date: String,
}

fn valid_sha(s: &str) -> bool {
    (7..=40).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn url(source: &Source, sha: &str) -> Result<String, Failure> {
    let branch = source.branch.as_deref().ok_or(Failure::Invalid)?;
    if !valid_sha(sha) || !matches!(branch, "master" | "main") || !super::valid_repo(&source.repo) {
        return Err(Failure::Invalid);
    }
    Ok(format!(
        "https://api.github.com/repos/{}/compare/{sha}...{branch}",
        source.repo
    ))
}

fn decode(repo: &str, sha: &str, bytes: &[u8]) -> Result<Comparison, Failure> {
    let mut result: Comparison = serde_json::from_slice(bytes).map_err(|_| Failure::Invalid)?;
    if !valid_sha(sha)
        || !result.base_commit.sha.starts_with(sha)
        || result.behind_by != 0
        || result.ahead_by != result.total_commits
        || result.commits.len() > 250
        || result.commits.len() > result.total_commits
        || !matches!(
            (result.status.as_str(), result.total_commits),
            ("identical", 0) | ("ahead", 1..)
        )
    {
        return Err(Failure::Invalid);
    }
    let mut seen = BTreeSet::new();
    for row in std::iter::once(&mut result.base_commit).chain(&mut result.commits) {
        if row.sha.len() != 40
            || !valid_sha(&row.sha)
            || !seen.insert(row.sha.clone())
            || row.html_url != format!("https://github.com/{repo}/commit/{}", row.sha)
            || !row.commit.author.date.get(..10).is_some_and(|date| {
                date.bytes().enumerate().all(|(index, byte)| match index {
                    4 | 7 => byte == b'-',
                    _ => byte.is_ascii_digit(),
                })
            })
        {
            return Err(Failure::Invalid);
        }
        row.commit.author.date.truncate(10);
        row.commit
            .message
            .truncate(row.commit.message.lines().next().unwrap_or_default().len());
    }
    Ok(result)
}

/// Keep the UI's seven-character labels distinct from the full revision used
/// to verify the response. An unavailable comparison never means "current".
pub(super) fn project(
    src: &Source,
    running: Option<&str>,
    body: &serde_json::Value,
    more: bool,
) -> io::Result<(serde_json::Value, bool)> {
    use serde_json::json;
    let mut out = json!({"running":running, "builtOn":null, "behind":[], "note":null});
    let Some(sha) = running else {
        return Ok((out, false));
    };
    if url(src, sha).is_err() {
        return Err(io::Error::other("invalid branch binding"));
    }
    if body.is_null() {
        out["note"] = json!("GitHub would not answer");
        return Ok((out, false));
    }
    let gap = decode(&src.repo, sha, &serde_json::to_vec(body)?)
        .map_err(|_| io::Error::other("invalid commit comparison"))?;
    let partial = more || gap.total_commits != gap.commits.len();
    out["builtOn"] = json!(gap.base_commit.commit.author.date);
    out["behind"] = serde_json::Value::Array(gap.commits.into_iter().map(|r| json!({
        "sha":r.sha[..7],"date":r.commit.author.date,"url":r.html_url,"subject":r.commit.message
    })).collect());
    Ok((out, partial))
}

pub(super) fn check(source: &Source, sha: &str) -> io::Result<()> {
    let read = || {
        let (response, more, _) = get(&url(source, sha)?, Duration::from_secs(6))?;
        let gap = decode(&source.repo, sha, &bounded(response.into_reader())?)?;
        let partial = more || gap.commits.len() != gap.total_commits;
        println!(
            "{} built={} newer={} returned={} partial={partial}",
            source.repo,
            gap.base_commit.commit.author.date,
            gap.total_commits,
            gap.commits.len()
        );
        Ok::<_, Failure>(())
    };
    read().map_err(|e| io::Error::other(format!("commit check failed: {e:?}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn only_selected_branches_and_observed_commits() {
        for id in ["gluetun", "gluetun-argus", "searxng"] {
            let binding = super::super::source(id).unwrap();
            assert!(binding.fetch().is_err());
            assert!(url(&binding, "0123456")
                .unwrap()
                .ends_with("/compare/0123456...master"));
            for bad in ["", "main", "abcdef?", "../HEAD", "0123456...main"] {
                assert!(url(&binding, bad).is_err());
            }
        }
        assert!(url(&super::super::source("alloy").unwrap(), "abcdef0").is_err());
    }
    #[test]
    fn preserve_subject_and_reject_mixed_histories() {
        let row = |sha: String| json!({"html_url":format!("https://github.com/team/repo/commit/{sha}"),"sha":sha,"commit":{"author":{"date":"2026-01-02T11:22:33Z"},"message":"Subject\n\nBody"}});
        let data = json!({"base_commit":row("a".repeat(40)),"commits":[row("b".repeat(40))],"status":"ahead","ahead_by":2,"behind_by":0,"total_commits":2});
        let read = |v: &serde_json::Value| decode("team/repo", "aaaaaaa", v.to_string().as_bytes());
        let gap = read(&data).unwrap();
        assert_eq!(gap.commits[0].commit.message, "Subject");
        assert_eq!(gap.base_commit.commit.author.date, "2026-01-02");
        assert!(gap.total_commits > gap.commits.len());
        for (key, value) in [
            ("status", json!("diverged")),
            ("behind_by", json!(1)),
            ("base_commit", row("c".repeat(40))),
            ("commits", json!([row("a".repeat(40))])),
        ] {
            let mut changed = data.clone();
            changed[key] = value;
            assert!(read(&changed).is_err());
        }
    }
}
