//! `nixosRelease` (`app/src/core/settings/nixos.ts`) and the pure half it
//! renders through (`app/src/lib/nixos.ts`), as Node computes them: the
//! same three upstreams, the same notes, the same sentences. The operator
//! check in `feed/nixos.rs` reads the newer calendar API and refuses more;
//! this is the value the page has always shown.
use super::gap::{js_slice, js_space};
use chrono::{DateTime, Duration as Days, NaiveDate, SecondsFormat, Utc};
use daedalus_queries::release::wire::{
    Channel, Head, NixosCycle, NixosRelease, ReleaseNote, Section, Support,
};
use serde_json::Value;

pub(super) const CYCLES: &str = "https://endoflife.date/api/nixos.json";
const NIXPKGS: &str = "NixOS/nixpkgs";
const NOTES_DIR: &str = "nixos/doc/manual/release-notes";
const MAX_NOTES_ITEMS: usize = 12;
const ITEM_CHARS: usize = 400;

/// What the reader fetched, through its cache. `cycles` is `Err` where
/// Node's loader throws (an element of the calendar that is `null`).
pub(super) trait Upstream {
    fn cycles(&self) -> Result<Option<Vec<NixosCycle>>, ()>;
    fn head(&self, branch: &str) -> Option<Head>;
    fn newer(&self, base: &str, head: &str) -> Option<u64>;
    fn notes(&self, release: &str, file: &str) -> Option<(Vec<Section>, bool)>;
}

pub(super) fn branch_url(branch: &str) -> String {
    format!("https://api.github.com/repos/{NIXPKGS}/branches/{branch}")
}
pub(super) fn compare_url(base: &str, head: &str) -> String {
    format!("https://api.github.com/repos/{NIXPKGS}/compare/{base}...{head}?per_page=1")
}
pub(super) fn notes_url(release: &str, file: &str) -> String {
    format!("https://raw.githubusercontent.com/{NIXPKGS}/nixos-{release}/{NOTES_DIR}/{file}")
}

/// A path segment Node would interpolate as it is. Anything else is never
/// asked for, and reads as an upstream that did not answer.
pub(super) fn segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        && !s.contains("..")
}

/// `cycles()`'s projection of `/api/nixos.json`.
pub(super) fn parse_cycles(bytes: &[u8]) -> Result<Option<Vec<NixosCycle>>, ()> {
    let Ok(Value::Array(rows)) = serde_json::from_slice::<Value>(bytes) else {
        return Ok(None);
    };
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
    let mut out = Vec::new();
    for row in &rows {
        // `c.cycle` on null throws in Node; every other value reads as text.
        if row.is_null() {
            return Err(());
        }
        let cycle = text(row, "cycle");
        if cycle.is_empty() {
            continue;
        }
        out.push(NixosCycle {
            cycle,
            codename: text(row, "codename"),
            release_date: text(row, "releaseDate"),
            eol: text(row, "eol"),
        });
    }
    Ok(Some(out))
}

/// `branchHead`'s projection of `/branches/<branch>`.
pub(super) fn parse_head(bytes: &[u8]) -> Option<Head> {
    let body: Value = serde_json::from_slice(bytes).ok()?;
    let commit = body.get("commit")?;
    let sha = commit.get("sha")?.as_str()?;
    let date = commit
        .get("commit")
        .and_then(|c| c.get("committer"))
        .and_then(|c| c.get("date"))
        .and_then(Value::as_str)
        .unwrap_or("");
    Some(Head {
        sha: sha.to_owned(),
        date: js_slice(date, 10).to_owned(),
    })
}

/// `newerCommits`' projection: `ahead_by` when it is a number. A count no
/// integer can hold reads as unanswered.
pub(super) fn parse_newer(bytes: &[u8]) -> Option<u64> {
    let body: Value = serde_json::from_slice(bytes).ok()?;
    body.get("ahead_by")?.as_u64()
}

/// `notesFile('26.05')` → `rl-2605.section.md`.
fn notes_file(release: &str) -> Option<String> {
    let b = release.as_bytes();
    (b.len() == 5 && b[2] == b'.' && [0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit()))
        .then(|| format!("rl-{}{}.section.md", &release[..2], &release[3..]))
}

/// `Date.parse(\`${day}T00:00:00Z\`)` as V8 reads it, in whole days: the
/// ECMAScript date forms `YYYY`, `YYYY-MM` and `YYYY-MM-DD` (and their
/// six-digit `±YYYYYY` years), any day 1..31 running into the next month.
fn epoch_day(day: &str) -> Option<i64> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (year, rest) = match day.as_bytes().first()? {
        b'+' | b'-' => {
            let field = day.get(1..7)?;
            if !digits(field) || (day.starts_with('-') && field == "000000") {
                return None;
            }
            let y: i64 = field.parse().ok()?;
            (if day.starts_with('-') { -y } else { y }, &day[7..])
        }
        _ => {
            let field = day.get(..4)?;
            if !digits(field) {
                return None;
            }
            (field.parse().ok()?, &day[4..])
        }
    };
    let two = |s: &str| -> Option<u32> {
        let field = s.strip_prefix('-')?;
        (field.len() == 2 && digits(field)).then(|| field.parse().ok())?
    };
    let (month, date) = match rest.len() {
        0 => (1, 1),
        3 => (two(rest)?, 1),
        6 => (two(&rest[..3])?, two(&rest[3..])?),
        _ => return None,
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&date) {
        return None;
    }
    let first = NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, month, 1)?;
    let day = first.checked_add_signed(Days::days(i64::from(date) - 1))?;
    Some(
        day.signed_duration_since(NaiveDate::from_ymd_opt(1970, 1, 1)?)
            .num_days(),
    )
}

/// `supportOf(eol, today)`.
fn support_of(eol: &str, today: &str) -> Option<Support> {
    let days = epoch_day(eol)? - epoch_day(today)?;
    let state = if days < 0 {
        "ended"
    } else if days <= 45 {
        "ending"
    } else {
        "supported"
    };
    Some(Support {
        state: state.into(),
        eol: eol.to_owned(),
        days,
    })
}

/// JavaScript's string order: UTF-16 code units.
fn js_lt_eq(a: &str, b: &str) -> bool {
    a.encode_utf16().cmp(b.encode_utf16()) != std::cmp::Ordering::Greater
}

/// `latestCycle(cycles, today)`: the newest release already out, the first
/// listed on a tie.
fn latest_cycle(cycles: &[NixosCycle], today: &str) -> Option<NixosCycle> {
    let mut out: Vec<&NixosCycle> = cycles
        .iter()
        .filter(|c| !c.release_date.is_empty() && js_lt_eq(&c.release_date, today))
        .collect();
    out.sort_by(|a, b| {
        b.release_date
            .encode_utf16()
            .cmp(a.release_date.encode_utf16())
    });
    out.first().map(|c| (*c).clone())
}

pub(super) fn assemble(
    release: &str,
    revision: Option<&str>,
    now: DateTime<Utc>,
    up: &dyn Upstream,
) -> Result<NixosRelease, ()> {
    let checked_at = now.to_rfc3339_opts(SecondsFormat::Millis, true);
    let today = js_slice(&checked_at, 10).to_owned();
    if release.is_empty() {
        return Ok(NixosRelease::export_missing(checked_at));
    }
    let branch = format!("nixos-{release}");
    let known = up.cycles()?;
    let head = up.head(&branch);
    let running = known
        .as_ref()
        .and_then(|k| k.iter().find(|c| c.cycle == release).cloned());
    let latest = known.as_deref().and_then(|k| latest_cycle(k, &today));
    let newer = match (&head, revision) {
        (Some(h), Some(base)) if base == h.sha => Some(0),
        (Some(h), Some(base)) => up.newer(base, &h.sha),
        _ => None,
    };
    let wanted: Vec<&str> = match &latest {
        Some(l) if l.cycle != release => vec![l.cycle.as_str(), release],
        _ => vec![release],
    };
    let notes: Vec<ReleaseNote> = wanted
        .iter()
        .filter_map(|r| {
            let file = notes_file(r)?;
            let (sections, truncated) = up.notes(r, &file)?;
            Some(ReleaseNote {
                version: (*r).to_owned(),
                date: known
                    .as_ref()
                    .and_then(|k| k.iter().find(|c| c.cycle == *r))
                    .map(|c| c.release_date.clone())
                    .unwrap_or_default(),
                url: format!("https://github.com/{NIXPKGS}/blob/nixos-{r}/{NOTES_DIR}/{file}"),
                sections,
                truncated,
            })
        })
        .collect();
    let missing: Vec<String> = [
        known
            .is_none()
            .then(|| "endoflife.date did not answer, so the support dates are missing".to_owned()),
        head.is_none()
            .then(|| format!("GitHub did not answer for {branch}")),
        (notes.len() < wanted.len()).then(|| "some release notes could not be read".to_owned()),
    ]
    .into_iter()
    .flatten()
    .collect();
    Ok(NixosRelease {
        checked_at,
        support: running.as_ref().and_then(|r| support_of(&r.eol, &today)),
        running,
        latest_support: latest.as_ref().and_then(|l| support_of(&l.eol, &today)),
        latest,
        channel: Channel {
            branch,
            head,
            newer,
        },
        notes,
        note: (!missing.is_empty()).then(|| missing.join("; ")),
    })
}

// ── parseNixosNotes ───────────────────────────────────────────────────────

/// `untilStable(s, /<!--[\s\S]*?(?:--!?>|$)/g)`.
fn strip_comments(s: &str) -> String {
    let mut out = s.to_owned();
    loop {
        let mut next = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some(start) = rest.find("<!--") {
            next.push_str(&rest[..start]);
            let body = &rest[start + 4..];
            // The lazy body ends at the first `-->` or `--!>`, else at the end.
            let end = (0..=body.len())
                .filter(|&i| body.is_char_boundary(i))
                .find_map(|i| {
                    let tail = &body[i..];
                    if tail.starts_with("-->") {
                        Some(i + 3)
                    } else if tail.starts_with("--!>") {
                        Some(i + 4)
                    } else {
                        None
                    }
                })
                .unwrap_or(body.len());
            rest = &body[end..];
        }
        next.push_str(rest);
        if next == out {
            return out;
        }
        out = next;
    }
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// One global pass of `pattern` → `$1`, where `at(s, i)` answers the match
/// starting at byte `i` as (end, group start, group end).
fn replace(s: &str, at: impl Fn(&str, usize) -> Option<(usize, usize, usize)>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let mut copied = 0;
    while i < s.len() {
        if let Some((end, g0, g1)) = at(s, i) {
            out.push_str(&s[copied..i]);
            out.push_str(&s[g0..g1]);
            i = end;
            copied = end;
        } else {
            i += s[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out.push_str(&s[copied..]);
    out
}

/// The manual's inline markdown as plain text (`plain` in lib/nixos.ts).
fn plain(s: &str) -> String {
    let s = strip_comments(s);
    // \[\]\(#opt-([^)]+)\)
    let s = replace(&s, |s, i| {
        let rest = s[i..].strip_prefix("[](#opt-")?;
        let close = rest.find(')')?;
        (close > 0).then(|| (i + 8 + close + 1, i + 8, i + 8 + close))
    });
    // \[([^\]]*)\]\([^)]*\)
    let s = replace(&s, |s, i| {
        let rest = s[i..].strip_prefix('[')?;
        let label = rest.find(']')?;
        let after = rest[label + 1..].strip_prefix('(')?;
        let close = after.find(')')?;
        let end = i + 1 + label + 2 + close + 1;
        Some((end, i + 1, i + 1 + label))
    });
    // `([^`]*)`
    let s = replace(&s, |s, i| {
        let rest = s[i..].strip_prefix('`')?;
        let close = rest.find('`')?;
        Some((i + 1 + close + 1, i + 1, i + 1 + close))
    });
    // \*\*([^*]*)\*\*
    let s = replace(&s, |s, i| {
        let rest = s[i..].strip_prefix("**")?;
        let inner = rest.find('*').unwrap_or(rest.len());
        rest[inner..]
            .starts_with("**")
            .then(|| (i + 2 + inner + 2, i + 2, i + 2 + inner))
    });
    // (?<!\w)_([^_]+)_(?!\w), its lookbehind reading the original string.
    let s = replace(&s, |s, i| {
        if s[..i].chars().next_back().is_some_and(word) {
            return None;
        }
        let rest = s[i..].strip_prefix('_')?;
        let close = rest.find('_')?;
        if close == 0 || rest[close + 1..].chars().next().is_some_and(word) {
            return None;
        }
        Some((i + 1 + close + 1, i + 1, i + 1 + close))
    });
    // \s+ → ' ', then trim.
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in s.chars() {
        if js_space(c) {
            gap = true;
        } else {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        }
    }
    out
}

/// `leadOnly`: a first paragraph that ends by introducing a code block
/// loses the introduction when a whole sentence precedes it.
fn lead_only(text: String) -> String {
    if !text.ends_with([',', ':']) {
        return text;
    }
    // /\s+[^.]*[,:]$/ at its leftmost start: the first whitespace run after
    // which no '.' remains. The text is already collapsed to single spaces.
    let cut = text
        .char_indices()
        .filter(|(i, c)| js_space(*c) && !text[*i..].contains('.'))
        .map(|(i, _)| i)
        .next()
        .map(|i| {
            // The run starts at its first whitespace character.
            let start = text[..i]
                .char_indices()
                .rev()
                .take_while(|(_, c)| js_space(*c))
                .last()
                .map_or(i, |(j, _)| j);
            text[..start].to_owned()
        });
    match cut {
        Some(cut) if cut != text && cut.ends_with('.') => cut,
        _ => text,
    }
}

/// `/^##\s+(.+?)\s*(\{#[^}]*\})?\s*$/`: the heading's name, or `None`.
fn heading(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("##")?;
    let terminator = |c: char| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
    // Whether `\s*(\{#[^}]*\})?\s*$` matches the whole of `tail`.
    let suffix = |tail: &str| {
        let t = tail.trim_start_matches(js_space);
        if t.is_empty() {
            return true;
        }
        t.strip_prefix("{#")
            .and_then(|a| a.find('}').map(|close| &a[close + 1..]))
            .is_some_and(|after| after.chars().all(js_space))
    };
    let run: Vec<usize> = rest
        .char_indices()
        .take_while(|(_, c)| js_space(*c))
        .map(|(i, c)| i + c.len_utf8())
        .collect();
    // \s+ is greedy: try the longest run first, then shorter ones.
    for &start in run.iter().rev() {
        let body = &rest[start..];
        let mut end = 0;
        for c in body.chars() {
            if terminator(c) {
                break;
            }
            end += c.len_utf8();
            if suffix(&body[end..]) {
                return Some(&body[..end]);
            }
        }
    }
    None
}

/// `/^\s+\S/` and `/^\s+[-*+]\s/`.
fn indented(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(js_space);
    (rest.len() < line.len() && !rest.is_empty()).then_some(rest)
}

fn push_item(section: &mut Option<(String, Vec<String>)>, item: &mut Option<Vec<String>>) {
    if let (Some((_, items)), Some(lines)) = (section.as_mut(), item.as_ref()) {
        let text = lead_only(plain(&lines.join(" ")));
        if !text.is_empty() {
            let units: usize = text.encode_utf16().count();
            items.push(if units > ITEM_CHARS {
                format!("{}…", js_slice(&text, ITEM_CHARS))
            } else {
                text
            });
        }
    }
    *item = None;
}

/// `parseNixosNotes(md)`.
pub(super) fn parse_notes(md: &str) -> (Vec<Section>, bool) {
    let mut sections = Vec::new();
    let mut truncated = false;
    let mut section: Option<(String, Vec<String>)> = None;
    let mut item: Option<Vec<String>> = None;
    let mut fenced = false;
    let end_section = |section: &mut Option<(String, Vec<String>)>,
                       item: &mut Option<Vec<String>>,
                       sections: &mut Vec<Section>,
                       truncated: &mut bool| {
        push_item(section, item);
        if let Some((name, items)) = section.take() {
            if !items.is_empty() {
                if items.len() > MAX_NOTES_ITEMS {
                    *truncated = true;
                }
                sections.push(Section {
                    name,
                    items: items.into_iter().take(MAX_NOTES_ITEMS).collect(),
                });
            }
        }
    };
    for line in md.split('\n') {
        if line.trim_start_matches(js_space).starts_with("```") {
            push_item(&mut section, &mut item);
            fenced = !fenced;
            continue;
        }
        if fenced || line.trim_start_matches(js_space).starts_with("<!--") || line.starts_with("# ")
        {
            continue;
        }
        if let Some(name) = heading(line) {
            end_section(&mut section, &mut item, &mut sections, &mut truncated);
            section = Some((plain(name), Vec::new()));
        } else if let Some(start) = line.strip_prefix("- ") {
            push_item(&mut section, &mut item);
            item = Some(vec![start.to_owned()]);
        } else if line.trim_matches(js_space).is_empty()
            || indented(line).is_some_and(|r| {
                r.starts_with(['-', '*', '+']) && r[1..].chars().next().is_some_and(js_space)
            })
        {
            push_item(&mut section, &mut item);
        } else if let (Some(lines), Some(_)) = (item.as_mut(), indented(line)) {
            lines.push(line.trim_matches(js_space).to_owned());
        }
    }
    end_section(&mut section, &mut item, &mut sections, &mut truncated);
    (sections, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_parse_as_v8_does() {
        assert_eq!(epoch_day("1970-01-01"), Some(0));
        // February 30th is March 2nd; month 13 and day 0 are not dates.
        assert_eq!(epoch_day("2026-02-30"), epoch_day("2026-03-02"));
        assert_eq!(epoch_day("+002026-06-30"), epoch_day("2026-06-30"));
        assert_eq!(epoch_day("2026"), epoch_day("2026-01-01"));
        assert_eq!(epoch_day("2026-06"), epoch_day("2026-06-01"));
        assert_eq!(epoch_day("-000001-01-01"), Some(-719_893));
        for bad in [
            "",
            "false",
            "2026-13-01",
            "2026-06-00",
            "2026-6-30",
            "2026-06-30 ",
            "-000000-01-01",
        ] {
            assert_eq!(epoch_day(bad), None, "{bad:?}");
        }
        assert_eq!(
            support_of("2026-12-31", "2026-11-16").unwrap().state,
            "ending"
        );
        assert_eq!(support_of("2026-06-30", "2026-07-01").unwrap().days, -1);
    }

    #[test]
    fn headings_and_plain_text() {
        assert_eq!(
            heading("## Highlights {#sec-highlights}"),
            Some("Highlights")
        );
        assert_eq!(heading("##   Spaced  "), Some("Spaced"));
        assert_eq!(heading("### Deeper"), None);
        assert_eq!(heading("##x"), None);
        assert_eq!(heading("## a {#x} b"), Some("a {#x} b"));
        assert_eq!(heading("##  "), Some(" "));
        assert_eq!(
            plain("[](#opt-services.foo.enable) and [the `x`](https://e.org) **bold** _it_ a_b_c"),
            "services.foo.enable and the x bold it a_b_c"
        );
        assert_eq!(plain("***a**"), "*a");
        assert_eq!(plain("<!-- open"), "");
        assert_eq!(
            lead_only("The file was added. For example,".into()),
            "The file was added."
        );
        assert_eq!(lead_only("a.b c,".into()), "a.b c,");
    }
}
