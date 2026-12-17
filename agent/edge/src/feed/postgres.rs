//! PostgreSQL's own release lines, never a cross-major update recommendation.
//! This disposable check has no shared cache and never contacts the database.
use super::{bounded, entities, get, Failure};
use serde_json::{json, Value};
use std::{
    io,
    time::{Duration, Instant},
};

const INDEX: &str = "https://www.postgresql.org/versions.json";
const PAGES: usize = 4;
const ITEMS: usize = 8;

fn component(s: &str) -> Option<u8> {
    let n = s.parse::<u8>().ok()?;
    (n.to_string() == s).then_some(n)
}

// Since PostgreSQL 10 the exporter may append a third, zero component.
fn installed(reported: &str) -> Option<(u8, u8)> {
    let mut parts = reported.trim().split('.');
    let major = component(parts.next()?)?;
    let minor = component(parts.next()?)?;
    (major >= 10 && matches!(parts.next(), None | Some("0")) && parts.next().is_none())
        .then_some((major, minor))
}

fn text(html: &str) -> String {
    let mut raw = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            _ if !inside => raw.push(c),
            _ => {}
        }
    }
    entities(&raw)
        .trim_end_matches(|c: char| c == '§' || c.is_whitespace())
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn paragraphs(section: &str, bullets: bool) -> Vec<String> {
    let prefix = if bullets {
        r#"<li class="listitem">"#
    } else {
        "<p>"
    };
    section
        .split(prefix)
        .skip(1)
        .filter_map(|s| {
            let body = if bullets {
                s.trim_start().strip_prefix("<p>")?
            } else {
                s
            };
            Some(text(body.split_once("</p>")?.0))
        })
        .filter(|s| s.chars().count() > 2)
        .take(ITEMS + 1)
        .collect()
}

fn notes(version: &str, url: &str, body: &[u8]) -> Option<(Value, bool)> {
    let flat = std::str::from_utf8(body)
        .ok()?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let date = flat
        .split_once("Release date:")
        .and_then(|(_, s)| s.split_once("</strong>"))
        .and_then(|(_, s)| s.trim_start().get(..10))
        .filter(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok())
        .unwrap_or_default();
    let mut sections = Vec::new();
    let mut truncated = false;
    for chunk in flat.split(r#"<div class="sect2""#).skip(1) {
        let Some((_, content)) = chunk.split_once(r#"<h3 class="title">"#) else {
            continue;
        };
        let (heading, _) = content.split_once("</h3>")?;
        let title = text(heading);
        let name = title
            .strip_prefix("E.")
            .map_or(title.as_str(), |s| {
                s.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.')
            })
            .trim_end_matches('#')
            .trim();
        if name.is_empty() {
            continue;
        }
        let mut items = paragraphs(chunk, true);
        if items.is_empty() {
            items = paragraphs(chunk, false);
        }
        if items.is_empty() {
            continue;
        }
        truncated |= items.len() > ITEMS;
        items.truncate(ITEMS);
        sections.push(json!({"name":name,"items":items}));
    }
    if sections.is_empty() {
        return None;
    }
    // PostgreSQL can abandon a numbered minor after wrap. For example,
    // 18.6 explicitly says 18.5 was never released. Only the immediate
    // predecessor and an explicit notice in this release's preamble count.
    // A redirect, missing page or mention in a bug description proves nothing.
    let (major, minor) = installed(version)?;
    let preamble = flat.split_once(r#"<div class="sect2""#)?.0;
    let skipped = minor > 0
        && preamble.split("<p>").any(|p| {
            let prefix = format!("Note: {major}.{} was never released", minor - 1);
            p.strip_prefix(&prefix)
                .is_some_and(|tail| tail.starts_with([',', '.']))
        });
    Some((
        json!({"version":version,"url":url,"date":date,"sections":sections,"truncated":truncated}),
        skipped,
    ))
}

pub(super) fn gap(reported: &str, mut fetch: impl FnMut(&str) -> Option<Vec<u8>>) -> Option<Value> {
    let (major, running) = installed(reported)?;
    let installed = format!("{major}.{running}");
    let unknown = |note: &str| json!({"installed":installed,"latest":null,"behind":[],"releases":[],"note":note,"partial":true});
    let Some(bytes) = fetch(INDEX) else {
        return Some(unknown(
            "postgresql.org did not answer, and the version and its notes both come from there",
        ));
    };
    let rows: Vec<Value> = serde_json::from_slice(&bytes).ok()?;
    if rows.is_empty() || rows.len() > 256 {
        return None;
    }
    let mut found = None;
    for row in &rows {
        let label = row["major"].as_str()?;
        if label != major.to_string() {
            continue;
        }
        if found.is_some() {
            return None;
        }
        let current = component(row["latestMinor"].as_str()?)?;
        found = Some((current, row["supported"].as_bool()?));
    }
    let Some((current, supported)) = found else {
        return Some(unknown(&format!("postgresql.org lists no {major}.x release line, so this cluster is on a major it no longer publishes")));
    };
    let mut behind: Vec<_> = (running..current)
        .map(|n| format!("{major}.{}", n + 1))
        .collect();
    let mut releases = Vec::new();
    let mut skipped = Vec::new();
    let mut attempts = 0;
    for version in behind.iter().rev().chain([&installed]) {
        if attempts == PAGES {
            break;
        }
        if skipped.contains(version) {
            continue;
        }
        attempts += 1;
        let url = format!("https://www.postgresql.org/docs/release/{version}/");
        if let Some((release, skip_previous)) =
            fetch(&url).and_then(|body| notes(version, &url, &body))
        {
            if skip_previous {
                let (_, minor) = self::installed(version)?;
                skipped.push(format!("{major}.{}", minor.checked_sub(1)?));
            }
            releases.push(release);
        }
    }
    behind.retain(|v| !skipped.contains(v));
    let note = if !supported {
        Some(format!("PostgreSQL {major} is out of support; postgresql.org publishes no further fixes for this line"))
    } else if releases.is_empty() {
        Some("postgresql.org served the version list but not the release notes".to_owned())
    } else {
        None
    };
    // The version verdict and notes coverage are independent. A missing or
    // capped page must never erase the known distance to the latest minor.
    let partial = current < running || releases.len() != behind.len() + 1;
    Some(
        json!({"installed":installed,"latest":format!("{major}.{current}"),"behind":behind,"releases":releases,"note":note,"partial":partial}),
    )
}

pub(super) fn check(args: &[String]) -> io::Result<()> {
    let [reported] = args else {
        return Err(io::Error::other("expected one PostgreSQL version"));
    };
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut limited = false;
    let row = gap(reported, |url| {
        if limited {
            return None;
        }
        let timeout = deadline
            .checked_duration_since(Instant::now())?
            .min(Duration::from_secs(6));
        if timeout.is_zero() {
            return None;
        }
        match get(url, timeout) {
            Ok((r, _, backoff)) => {
                limited = backoff.is_some();
                bounded(r.into_reader()).ok()
            }
            Err(e) => {
                limited = matches!(e, Failure::Quota(_));
                None
            }
        }
    })
    .ok_or_else(|| io::Error::other("invalid PostgreSQL version or release index"))?;
    println!("{row}");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    const INDEX_BODY: &str = r#"[{"major":"19","latestMinor":"1","supported":true},{"major":"18","latestMinor":"6","supported":true},{"major":"12","latestMinor":"22","supported":false}]"#;
    const HTML: &str = r#"<strong>Release date:&nbsp;</strong> 2026-11-12
    <li class="listitem"><p>Ignore the overview</p></li>
    <div class="sect2"><h3 class="title">E.1.1. Migration <a>#</a></h3>
    <p>Read the <b>migration</b> instructions.</p></div>
    <div class="sect2"><h3 class="title">E.1.2. Changes</h3>
    <li class="listitem"><p>Fix &amp;lt; <a>§</a> §</p><p>Detail.</p></li></div>"#;

    #[test]
    fn only_running_line_and_newest_pages() {
        let mut urls = Vec::new();
        let row = gap(" 18.4.0 ", |url| {
            urls.push(url.to_owned());
            Some(
                if url == INDEX { INDEX_BODY } else { HTML }
                    .as_bytes()
                    .to_vec(),
            )
        })
        .unwrap();
        assert_eq!(row["installed"], "18.4");
        assert_eq!(row["latest"], "18.6");
        assert_eq!(row["partial"], false);
        assert_eq!(row["behind"], json!(["18.5", "18.6"]));
        assert_eq!(
            urls,
            [
                INDEX,
                "https://www.postgresql.org/docs/release/18.6/",
                "https://www.postgresql.org/docs/release/18.5/",
                "https://www.postgresql.org/docs/release/18.4/"
            ]
        );
        let release = &row["releases"][0];
        assert_eq!(release["date"], "2026-11-12");
        assert_eq!(
            release["sections"],
            json!([{"name":"Migration","items":["Read the migration instructions."]},{"name":"Changes","items":["Fix &lt;"]}])
        );
    }
    #[test]
    fn explicit_skipped_minor_is_not_a_pending_update() {
        let html = format!(
            "<p>Note: 18.5 was never released, due to a regression discovered post-wrap.</p>{HTML}"
        );
        let row = gap("18.4", |url| match url {
            INDEX => Some(INDEX_BODY.as_bytes().to_vec()),
            "https://www.postgresql.org/docs/release/18.6/" => Some(html.as_bytes().to_vec()),
            "https://www.postgresql.org/docs/release/18.4/" => Some(HTML.as_bytes().to_vec()),
            _ => panic!("no request for a withdrawn version"),
        })
        .unwrap();
        assert_eq!(row["behind"], json!(["18.6"]));
        assert_eq!(row["partial"], false);
        let ambiguous = gap("18.4", |url| match url {
            INDEX => Some(INDEX_BODY.as_bytes().to_vec()),
            "https://www.postgresql.org/docs/release/18.5/" => None,
            _ => Some(HTML.as_bytes().to_vec()),
        })
        .unwrap();
        assert_eq!(ambiguous["behind"], json!(["18.5", "18.6"]));
        assert_eq!(ambiguous["partial"], true);
    }
    #[test]
    fn partial_notes_preserve_minor_count_and_support_warning() {
        let mut calls = 0;
        let row = gap("12.10", |url| {
            calls += 1;
            match url {
                INDEX => Some(INDEX_BODY.as_bytes().to_vec()),
                "https://www.postgresql.org/docs/release/12.22/" => Some(HTML.as_bytes().to_vec()),
                _ => None,
            }
        })
        .unwrap();
        assert_eq!(calls, 1 + PAGES);
        assert_eq!(row["behind"].as_array().unwrap().len(), 12);
        assert_eq!(row["partial"], true);
        assert_eq!(row["releases"].as_array().unwrap().len(), 1);
        assert!(row["note"].as_str().unwrap().contains("out of support"));
        let bullet = r#"<li class="listitem"><p>Item.</p></li>"#;
        let body = format!("{HTML}{}", bullet.repeat(10));
        let (release, _) = notes("12.22", "fixture", body.as_bytes()).unwrap();
        assert_eq!(release["truncated"], true);
        assert_eq!(
            release["sections"][1]["items"].as_array().unwrap().len(),
            ITEMS
        );
    }
    #[test]
    fn unknown_is_not_current_and_provider_values_never_form_paths() {
        for bad in [
            "18", "9.6.0", "18.4.1", "18../4", "18.4?x", "18.04", "18.4.0.0",
        ] {
            assert!(gap(bad, |_| panic!()).is_none());
        }
        for malformed in ["18/4", "4.1", "4?x", "999999999"] {
            assert!(gap("18.4", |url| {
                assert_eq!(url, INDEX);
                serde_json::to_vec(
                    &json!([{"major":"18","latestMinor":malformed,"supported":true}]),
                )
                .ok()
            })
            .is_none());
        }
        for row in [
            gap("18.4", |_| None),
            gap("17.1", |_| Some(INDEX_BODY.as_bytes().to_vec())),
        ] {
            let row = row.unwrap();
            assert_eq!(row["partial"], true);
            assert!(row["latest"].is_null());
        }
        let row = gap("18.6", |url| {
            (url == INDEX).then(|| INDEX_BODY.as_bytes().to_vec())
        })
        .unwrap();
        assert_eq!(row["latest"], "18.6");
        assert!(row["behind"].as_array().unwrap().is_empty());
        assert!(row["note"].is_string());
        assert!(row["partial"].as_bool().unwrap());
    }
}
