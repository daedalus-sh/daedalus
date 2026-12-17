//! Operator-only NixOS support, channel distance and manual release notes.
//! Only release numbers and full locked commit IDs can select a request.
use super::{bounded, get};
use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use serde_json::{json, Value};
use std::{
    io,
    time::{Duration, Instant, SystemTime},
};

const CYCLES: &str = "https://endoflife.date/api/v1/products/nixos";
const REPO: &str = "NixOS/nixpkgs";
const API: &str = "https://api.github.com/repos/NixOS/nixpkgs";

fn release(s: &str) -> bool {
    matches!(
        s.as_bytes(),
        [b'0'..=b'9', b'0'..=b'9', b'.', b'0'..=b'9', b'0'..=b'9']
    )
}
fn sha(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn day(s: &str) -> Option<NaiveDate> {
    if s.len() == 10 {
        s.parse().ok()
    } else {
        None
    }
}
fn support(cycle: Option<&Value>, today: NaiveDate) -> Option<Value> {
    let eol = cycle?["eol"].as_str()?;
    let days = (day(eol)? - today).num_days();
    let state = match days {
        ..0 => "ended",
        0..=45 => "ending",
        _ => "supported",
    };
    Some(json!({"state":state,"eol":eol,"days":days}))
}
fn cycles(body: &Value) -> Option<Vec<Value>> {
    let rows = body["result"]["releases"].as_array()?;
    if rows.len() > 512 {
        return None;
    }
    let mut list = Vec::new();
    for row in rows {
        let cycle = row["name"].as_str()?;
        if !release(cycle) {
            continue;
        }
        let date = |key: &str| row[key].as_str().filter(|s| day(s).is_some()).unwrap_or("");
        let codename = row["codename"].as_str().unwrap_or("");
        if codename.len() > 128 || list.iter().any(|r: &Value| r["cycle"] == cycle) {
            return None;
        }
        list.push(json!({"cycle":cycle,"codename":codename,"releaseDate":date("releaseDate"),"eol":date("eolFrom")}));
    }
    (!list.is_empty()).then_some(list)
}

fn head(body: &Value, branch: &str) -> Option<Value> {
    let commit = &body["commit"];
    let hash = commit["sha"].as_str()?;
    if body["name"] != branch || !sha(hash) {
        return None;
    }
    let date = commit["commit"]["committer"]["date"]
        .as_str()
        .and_then(|s| s.get(..10))
        .filter(|s| day(s).is_some())
        .unwrap_or("");
    Some(json!({"sha":hash,"date":date}))
}

fn distance(body: &Value, base: &str) -> Option<u64> {
    // A divergent pin is unknown, even when GitHub says ahead_by=0.
    let n = body["ahead_by"].as_u64()?;
    (body["base_commit"]["sha"] == base
        && body["status"] == "ahead"
        && body["behind_by"] == 0
        && n > 0
        && n <= 9_007_199_254_740_991)
        .then_some(n)
}

// Manual markdown rendered as text. No URLs from within the notes are used.
fn uncomment(md: &str) -> String {
    let mut out = String::new();
    let mut comment = false;
    let mut tail = String::new();
    for c in md.chars() {
        if comment {
            tail.push(c);
            if tail.ends_with("-->") || tail.ends_with("--!>") {
                comment = false;
                tail.clear();
            } else if tail.len() > 4 {
                tail.remove(0);
            }
        } else {
            out.push(c);
            if out.ends_with("<!--") {
                out.truncate(out.len() - 4);
                comment = true;
            }
        }
    }
    out
}

fn plain(s: &str) -> String {
    let mut rest = s;
    let mut out = String::new();
    while let Some((prefix, inside)) = rest.split_once('[') {
        out.push_str(prefix);
        let Some((label, after)) = inside.split_once(']') else {
            out.push('[');
            rest = inside;
            break;
        };
        if let Some((target, end)) = after.strip_prefix('(').and_then(|s| s.split_once(')')) {
            out.push_str(if label.is_empty() {
                target.strip_prefix("#opt-").unwrap_or("")
            } else {
                label
            });
            rest = end;
        } else {
            out.push('[');
            out.push_str(label);
            out.push(']');
            rest = after;
        }
    }
    out.push_str(rest);
    let mut stripped = String::new();
    let text = out.replace('`', "").replace("**", "");
    let mut rest = text.as_str();
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    while let Some((prefix, inside)) = rest.split_once('_') {
        stripped.push_str(prefix);
        if !prefix.ends_with(word) {
            if let Some((name, after)) = inside.split_once('_') {
                if !name.is_empty() && !after.starts_with(word) {
                    stripped.push_str(name);
                    rest = after;
                    continue;
                }
            }
        }
        stripped.push('_');
        rest = inside;
    }
    stripped.push_str(rest);
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn notes(md: &str, version: &str, date: &str, url: &str) -> Option<Value> {
    let mut sections = Vec::new();
    let mut name = String::new();
    let mut items = Vec::new();
    let mut item = String::new();
    let mut truncated = false;
    let mut fenced = false;
    let md = uncomment(md);
    for line in md.lines().chain(["## End"]) {
        let trimmed = line.trim_start();
        let fence = trimmed.starts_with("```");
        if fenced && !fence || line.starts_with("# ") {
            continue;
        }
        let heading = line
            .strip_prefix("##")
            .filter(|s| s.starts_with(char::is_whitespace));
        let bullet = line.strip_prefix("- ");
        let nested = trimmed
            .strip_prefix(['-', '*', '+'])
            .is_some_and(|s| s.starts_with(char::is_whitespace));
        if fence || heading.is_some() || bullet.is_some() || trimmed.is_empty() || nested {
            if !item.is_empty() {
                let text = plain(&item);
                item.clear();
                let mut lead = text.as_str();
                if lead.ends_with([',', ':']) {
                    if let Some((sentence, tail)) = lead.rsplit_once(". ") {
                        if !tail.contains('.') {
                            lead = &lead[..sentence.len() + 1];
                        }
                    }
                }
                if !name.is_empty() && !lead.is_empty() {
                    if items.len() == 12 {
                        truncated = true;
                    } else if let Some((end, _)) = lead.char_indices().nth(400) {
                        items.push(format!("{}…", &lead[..end]));
                    } else {
                        items.push(lead.to_owned());
                    }
                }
            }
            if fence {
                fenced = !fenced;
            } else if let Some(h) = heading {
                if !items.is_empty() {
                    if sections.len() >= 64 {
                        return None;
                    }
                    sections.push(json!({"name":name,"items":items}));
                    items.clear();
                }
                if h.len() > 512 {
                    return None;
                }
                name = plain(h.split_once("{#").map_or(h, |(s, _)| s));
            } else if let Some(start) = bullet {
                item.push_str(start);
            }
        } else if !item.is_empty() && trimmed.len() < line.len() {
            item.push(' ');
            item.push_str(trimmed.trim_end());
        }
        if item.len() > 32 * 1024 {
            return None;
        }
    }
    (!fenced && !sections.is_empty()).then(|| {
        json!({
            "version":version, "date":date, "url":url, "sections":sections, "truncated":truncated
        })
    })
}

fn assemble(
    running_version: &str,
    revision: Option<&str>,
    now: DateTime<Utc>,
    mut fetch: impl FnMut(&str) -> Option<Vec<u8>>,
) -> io::Result<Value> {
    if !release(running_version) || revision.is_some_and(|r| !sha(r)) {
        return Err(io::Error::other(
            "expected NixOS release and optional full locked revision",
        ));
    }
    let today = now.date_naive();
    let mut missing = Vec::new();
    let mut read = |url: &str| serde_json::from_slice::<Value>(&fetch(url)?).ok();
    let known = read(CYCLES).and_then(|v| cycles(&v)).unwrap_or_default();
    if known.is_empty() {
        missing.push("endoflife.date did not answer, so the support dates are missing".to_owned());
    }
    let find = |version: &str| known.iter().find(|v| v["cycle"] == version);
    let running = find(running_version);
    if running.is_none() && !known.is_empty() {
        missing.push("The support calendar does not list this running release".to_owned());
    }
    let latest = known
        .iter()
        .filter_map(|v| Some((day(v["releaseDate"].as_str()?)?, v)))
        // A stale calendar cannot recommend an older line. Validated
        // release names have fixed-width YY.MM components.
        .filter(|(date, row)| {
            *date <= today && row["cycle"].as_str().is_some_and(|v| v >= running_version)
        })
        .max_by_key(|(date, _)| *date)
        .map(|(_, v)| v);
    let branch = format!("nixos-{running_version}");
    let head = read(&format!("{API}/branches/{branch}")).and_then(|b| head(&b, &branch));
    let newer = match (revision, head.as_ref().and_then(|h| h["sha"].as_str())) {
        (Some(base), Some(target)) if base == target => Some(0),
        (Some(base), Some(target)) => read(&format!("{API}/compare/{base}...{target}?per_page=1"))
            .and_then(|v| distance(&v, base)),
        _ => None,
    };
    if head.is_none() {
        missing.push(format!("GitHub did not answer for {branch}"));
    } else if revision.is_some() && newer.is_none() {
        missing.push("the locked revision could not be compared to the channel".to_owned());
    }
    let mut wanted = vec![running_version];
    if let Some(other) = latest
        .and_then(|v| v["cycle"].as_str())
        .filter(|v| *v != running_version)
    {
        wanted.insert(0, other);
    }
    let mut rows = Vec::new();
    for version in &wanted {
        let path = format!(
            "nixos-{version}/nixos/doc/manual/release-notes/rl-{}.section.md",
            version.replace('.', "")
        );
        let raw = format!("https://raw.githubusercontent.com/{REPO}/{path}");
        let url = format!("https://github.com/{REPO}/blob/{path}");
        let date = find(version)
            .and_then(|v| v["releaseDate"].as_str())
            .unwrap_or("");
        if let Some(row) = fetch(&raw)
            .and_then(|bytes| notes(std::str::from_utf8(&bytes).ok()?, version, date, &url))
        {
            rows.push(row);
        }
    }
    if rows.len() < wanted.len() {
        missing.push("some release notes could not be read".to_owned());
    }
    Ok(json!({
        "checkedAt":now.to_rfc3339_opts(SecondsFormat::Millis,true),
        "running":running,"support":support(running,today),"latest":latest,"latestSupport":support(latest,today),
        "channel":{"branch":branch,"head":head,"newer":newer},
        "notes":rows, "note":(!missing.is_empty()).then(||missing.join("; "))
    }))
}

pub(super) fn check(args: &[String]) -> io::Result<()> {
    let (version, revision) = match args {
        [version] => (version, None),
        [version, hash] => (version, Some(hash.as_str())),
        _ => {
            return Err(io::Error::other(
                "expected NixOS release and optional revision",
            ))
        }
    };
    let deadline = Instant::now() + Duration::from_secs(15);
    let row = assemble(version, revision, SystemTime::now().into(), |url| {
        let left = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())?;
        let (response, _, _) = get(url, left.min(Duration::from_secs(6))).ok()?;
        bounded(response.into_reader()).ok()
    })?;
    println!("{row}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const MANUAL:&str = "# Release\n## Highlights {#anchor}\n<!-- hidden\n- ignore -->\n- The `system.nix` file was added\n  as an alternative. For example,\n  ```nix\n- ignored\n  ```\n- [App](https://wrong.example) enables [](#opt-abc.def).\n  - nested\n\n## Empty\n";
    const NOW: &str = "2026-09-11T00:00:00Z";
    #[test]
    fn release_notes_only_keep_first_paragraphs() {
        let row = notes(MANUAL, "26.05", "", "").unwrap();
        assert_eq!(
            row["sections"],
            json!([{"name":"Highlights","items":["The system.nix file was added as an alternative.","App enables abc.def."]}])
        );
        let row = notes(
            &format!("## Changes\n{}", "- More\n".repeat(13)),
            "26.05",
            "",
            "",
        )
        .unwrap();
        assert_eq!(row["truncated"], true);
        assert_eq!(row["sections"][0]["items"].as_array().unwrap().len(), 12);
        assert!(notes("<html>invalid</html>", "", "", "").is_none());
        assert_eq!(plain("**New** _thing_ x_y_z"), "New thing x_y_z");
    }
    #[test]
    fn use_published_cycles_and_compare_only_verified_channel_history() {
        let hash = "a".repeat(40);
        let newer = "b".repeat(40);
        let dates = json!({"result":{"releases":[
            {"name":"26.11","releaseDate":"2026-11-30","eolFrom":false},
            {"name":"25.11","releaseDate":"2025-11-30","eolFrom":"2026-06-30"},
            {"name":"26.05","releaseDate":"2026-05-30","eolFrom":"2026-12-31"},
            {"name":"26.11/attack","releaseDate":"2026-09-10"}
        ]}});
        let stale = assemble("27.05", None, NOW.parse().unwrap(), |url| {
            if url == CYCLES {
                return serde_json::to_vec(&dates).ok();
            }
            assert!(!url.contains("26.05"));
            None
        })
        .unwrap();
        assert!(stale["latest"].is_null() && stale["note"].as_str().unwrap().contains("calendar"));
        let branch = json!({"name":"nixos-25.11","commit":{"sha":newer,"commit":{"committer":{"date":NOW}}}});
        let mut cmp =
            json!({"base_commit":{"sha":hash},"status":"ahead","behind_by":0,"ahead_by":7});
        let mut requests = Vec::new();
        let row = assemble("25.11", Some(&hash), NOW.parse().unwrap(), |url| {
            requests.push(url.to_owned());
            if url == CYCLES {
                return serde_json::to_vec(&dates).ok();
            }
            if url == format!("{API}/branches/nixos-25.11") {
                return serde_json::to_vec(&branch).ok();
            }
            if url == format!("{API}/compare/{hash}...{newer}?per_page=1") {
                return serde_json::to_vec(&cmp).ok();
            }
            Some(MANUAL.as_bytes().to_vec())
        })
        .unwrap();
        assert_eq!(requests.len(), 5);
        assert!(requests[3].ends_with("/rl-2605.section.md"));
        assert!(requests[4].ends_with("/rl-2511.section.md"));
        assert_eq!(row["latest"]["cycle"], "26.05");
        assert_eq!(row["support"]["days"], -73);
        assert_eq!(row["latestSupport"]["days"], 111);
        assert_eq!(row["channel"]["newer"], 7);
        assert_eq!(row["note"], Value::Null);
        cmp["status"] = json!("diverged");
        assert_eq!(distance(&cmp, &hash), None);
        let today = day("2026-09-11").unwrap();
        assert_eq!(
            support(Some(&json!({"eol":"2026-10-26"})), today).unwrap()["state"],
            "ending"
        );
        assert!(support(Some(&json!({"eol":""})), today).is_none());
    }
    #[test]
    fn missing_sources_stay_unknown_and_invalid_paths_are_never_read() {
        let now = NOW.parse().unwrap();
        let row = assemble("26.05", None, now, |_| None).unwrap();
        assert!(
            row["note"].is_string() && row["latest"].is_null() && row["channel"]["newer"].is_null()
        );
        for bad in ["26.05/extra", "26.05#", "26.0a", "unstable"] {
            assert!(assemble(bad, None, now, |_| panic!()).is_err());
        }
        assert!(assemble("26.05", Some("../"), now, |_| panic!()).is_err());
    }
}
