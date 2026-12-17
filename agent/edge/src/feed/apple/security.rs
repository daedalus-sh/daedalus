//! The English Apple security release table and individual security pages.
//! A missing table or unrecognized advisory cannot establish zero updates.
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const MAX_PAGE: usize = 4 * 1024 * 1024;
const MAX_ROWS: usize = 512;

pub(super) fn text(html: &str) -> String {
    let mut plain = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => {
                tag = false;
                plain.push(' ');
            }
            _ if !tag => plain.push(c),
            _ => {}
        }
    }
    let decoded = plain
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&#39;", "’")
        .replace("&rsquo;", "’");
    let mut out = String::new();
    for word in decoded.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn date(raw: &str) -> Option<String> {
    let mut parts = raw.split_whitespace();
    let day = parts.next()?;
    let month = parts.next()?.to_ascii_lowercase();
    let year = parts.next()?;
    if parts.next().is_some()
        || day.len() > 2
        || year.len() != 4
        || !day.bytes().chain(year.bytes()).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let months = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let mon = months
        .iter()
        .position(|&m| m == month || (m == "sep" && month == "sept"))?;
    NaiveDate::from_ymd_opt(year.parse().ok()?, mon as u32 + 1, day.parse().ok()?)
        .map(|d| d.to_string())
}

// Read only the flat tags used in the table. The returned pieces are the
// opening attributes, contents and text around the element.
fn element<'a>(
    html: &'a str,
    start: &str,
    end: &str,
) -> Option<(&'a str, &'a str, &'a str, &'a str)> {
    let (at, _) = html.match_indices(start).find(|(i, _)| {
        html[*i + start.len()..].starts_with(|c: char| c == '>' || c.is_ascii_whitespace())
    })?;
    let (attrs, body) = html[at + start.len()..].split_once('>')?;
    let (inner, after) = body.split_once(end)?;
    Some((attrs, inner, &html[..at], after))
}

fn link(attrs: &str) -> Option<&str> {
    let href = attrs
        .split_ascii_whitespace()
        .find_map(|a| a.strip_prefix("href=\""))?
        .strip_suffix('"')?;
    let article = href.strip_prefix("https://support.apple.com/en-us/")?;
    (article.len() == 6 && article.bytes().all(|b| b.is_ascii_digit())).then_some(href)
}

fn release<'a>(os: &str, title: &'a str) -> Option<(Option<&'a str>, &'a str)> {
    let (name, version) = if os == "macos" {
        let (name, version) = title.strip_prefix("macOS ")?.rsplit_once(' ')?;
        if !(2..=64).contains(&name.len())
            || !name.as_bytes()[0].is_ascii_uppercase()
            || !name.bytes().all(|b| b.is_ascii_alphabetic() || b == b' ')
        {
            return None;
        }
        (Some(name), version)
    } else {
        let product = match os {
            "ios" => "iOS",
            "ipados" => "iPadOS",
            "watchos" => "watchOS",
            _ => return None,
        };
        let mut words = title.split_whitespace();
        if !matches!(words.next()?, "iOS" | "iPadOS" | "watchOS")
            || !words.next()?.as_bytes()[0].is_ascii_digit()
        {
            return None;
        }
        let mut words = title.split_whitespace();
        words.find(|&word| word == product)?;
        (None, words.next()?)
    };
    (version.len() <= 24
        && version
            .split('.')
            .all(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())))
    .then_some((name, version))
}

pub(super) fn table(os: &str, html: &str) -> Option<Vec<Value>> {
    if html.len() > MAX_PAGE {
        return None;
    }
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    let mut rest = html;
    while let Some((_, row, _, after)) = element(rest, "<tr", "</tr>") {
        rest = after;
        let Some((_, head, _, tail)) = element(row, "<td", "</td>") else {
            continue;
        };
        let Some((_, _, _, tail)) = element(tail, "<td", "</td>") else {
            continue;
        };
        let Some((_, when, _, _)) = element(tail, "<td", "</td>") else {
            continue;
        };
        let (title, url, note) =
            if let Some((attrs, title, before, after)) = element(head, "<a", "</a>") {
                (text(title), link(attrs), text(&format!("{before} {after}")))
            } else if let Some((_, title, before, after)) = element(head, "<p", "</p>") {
                (text(title), None, text(&format!("{before} {after}")))
            } else {
                (text(head), None, String::new())
            };
        let Some((name, version)) = release(os, &title) else {
            continue;
        };
        if os != "macos" && !seen.insert(version.to_owned()) {
            continue;
        }
        if rows.len() == MAX_ROWS || note.len() > 1024 {
            return None;
        }
        let mut item = json!({"version":version, "date":date(&text(when)), "url":url,
            "note":(!note.is_empty()).then_some(note)});
        if let Some(name) = name {
            item["name"] = json!(name);
        }
        rows.push(item);
    }
    (!rows.is_empty()).then_some(rows)
}

pub(super) fn security(html: &str) -> Option<usize> {
    if html.len() > MAX_PAGE {
        return None;
    }
    let plain = text(html);
    let mut ids = BTreeSet::new();
    for suffix in plain.split("CVE-").skip(1) {
        let Some((year, tail)) = suffix.split_once('-') else {
            continue;
        };
        if year.len() != 4 || !year.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        if digits >= 4 {
            ids.insert(&suffix[..5 + digits]);
            if ids.len() > 4096 {
                return None;
            }
        }
    }
    (!ids.is_empty() || plain.contains("This update has no published CVE entries"))
        .then_some(ids.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(head: &str) -> String {
        format!("<tr class=\"r\"><td>{head}</td><td>iOS 88</td><td><p>3 Sept 2026</p></td></tr>")
    }

    #[test]
    fn combined_and_individual_rows_preserve_order_and_notes() {
        let first = row(
            r#"<p><a href="https://support.apple.com/en-us/149715" class="gb-anchor">iOS 27.2.1 and iPadOS 27.2</a></p>"#,
        );
        let html = first.clone()
            + &first
            + &row("<p>iOS 27.1</p><div>This update has no published CVE entries.</div>")
            + &row("watchOS 27")
            + &row("Background Security Improvements for iOS 27")
            + &row("<p>macOS Golden&nbsp;Gate 27</p>")
            + &row("Safari 27");
        let ios = table("ios", &html).unwrap();
        assert_eq!(ios.len(), 2);
        assert_eq!(
            ios[0],
            json!({"version":"27.2.1","date":"2026-09-03","url":"https://support.apple.com/en-us/149715","note":null})
        );
        assert_eq!(ios[1]["note"], "This update has no published CVE entries.");
        assert_eq!(table("ipados", &html).unwrap()[0]["version"], "27.2");
        assert_eq!(table("watchos", &html).unwrap()[0]["version"], "27");
        assert_eq!(table("macos", &html).unwrap()[0]["name"], "Golden Gate");
        assert!(table("tvos", &html).is_none());
    }
    #[test]
    fn links_are_only_fixed_apple_articles() {
        for href in [
            "https://support.apple.com.evil/en-us/123456",
            "http://support.apple.com/en-us/123456",
            "https://support.apple.com/en-us/123456?x",
            "https://support.apple.com/en-us/12345/",
            "https://support.apple.com/en-us/1234567",
        ] {
            let html = row(&format!(r#"<a href="{href}">macOS Tahoe 26.7</a>"#));
            assert!(table("macos", &html).unwrap()[0]["url"].is_null());
        }
        assert_eq!(date("29 Feb 2024").as_deref(), Some("2024-02-29"));
        assert_eq!(date("29 Feb 2026"), None);
        assert!(table("ios", "<html>Access denied</html>").is_none());
        assert!(table("macos", &row("macOS Tahoe 26.7").repeat(MAX_ROWS + 1)).is_none());
    }
    #[test]
    fn count_distinct_ids_and_distinguish_absent_evidence() {
        assert_eq!(
            security("<p>CVE-2026-1234 CVE-2026-1234</p>CVE-2026-99999: test"),
            Some(2)
        );
        assert_eq!(
            security("<p>This update has no published CVE entries.</p>"),
            Some(0)
        );
        assert_eq!(
            security("<a title=\"CVE-2026-0000\">CVE-2026-123</a>"),
            None
        );
        assert_eq!(security("CVE-💻-2026"), None);
        assert_eq!(security(&"x".repeat(MAX_PAGE + 1)), None);
    }
}
