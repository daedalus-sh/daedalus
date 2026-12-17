//! Project the small Markdown subset consumed by the changelog board.
//! Output is for text nodes only. It is not HTML. Each replacement scans
//! forward, including unmatched links and delimiters in untrusted notes.
use serde_json::{json, Value};

const LIMIT: usize = 4 * 1024 * 1024;
const ITEMS: usize = 8;
const SECTIONS: usize = 6;

fn space(c: char) -> bool {
    // ECMAScript whitespace differs from Unicode White_Space on these two.
    c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace())
}

fn word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

// An unmatched ']' fails every nested opener before it. Skip them together
// to avoid rescanning the suffix of long runs of '['.
fn unlink(mut s: &str, image: bool) -> String {
    let marker = if image { "![" } else { "[" };
    let mut out = String::new();
    while let Some((before, rest)) = s.split_once(marker) {
        out.push_str(before);
        let Some((label, tail)) = rest.split_once(']') else {
            out.push_str(marker);
            s = rest;
            break;
        };
        if let Some(url) = tail.strip_prefix('(') {
            if let Some((_, after)) = url.split_once(')') {
                if !image {
                    out.push_str(label);
                }
                s = after;
                continue;
            }
            // No closing parenthesis anywhere in the remainder.
            out.push_str(marker);
            s = rest;
            break;
        }
        out.push_str(marker);
        out.push_str(label);
        out.push(']');
        s = tail;
    }
    out.push_str(s);
    out
}

// The first '<' consumes everything up to the next '>', including nested
// '<' characters. Retained '<' can only occur in '<>' or a final unmatched
// suffix, so no additional removal pass is needed.
fn strip_tags(mut s: &str) -> String {
    let mut out = String::new();
    while let Some((before, rest)) = s.split_once('<') {
        out.push_str(before);
        let Some((tag, tail)) = rest.split_once('>') else {
            out.push('<');
            s = rest;
            break;
        };
        if tag.is_empty() {
            out.push_str("<>");
        }
        s = tail;
    }
    out.push_str(s);
    out
}

fn ticks(s: &str) -> usize {
    s.bytes().take(3).take_while(|b| *b == b'\x60').count()
}

fn code(mut s: &str) -> String {
    let mut out = String::new();
    while let Some(start) = s.find('\x60') {
        out.push_str(&s[..start]);
        let open = ticks(&s[start..]);
        let rest = &s[start + open..];
        let Some(close) = rest.find('\x60') else {
            // Two or three trailing ticks pair with one another.
            if open == 1 {
                out.push('\x60');
            }
            s = rest;
            break;
        };
        out.push_str(&rest[..close]);
        s = &rest[close + ticks(&rest[close..])..];
    }
    out.push_str(s);
    out
}

// Strong uses exactly two stars. Emphasis uses one underscore at each
// non-word boundary so version tags and snake_case identifiers survive.
fn emphasis(s: &str, strong: bool) -> String {
    let mark = if strong { "**" } else { "_" };
    let mut out = String::new();
    let mut cursor = 0;
    while let Some(offset) = s[cursor..].find(mark) {
        let start = cursor + offset;
        out.push_str(&s[cursor..start]);
        let rest = &s[start + mark.len()..];
        let Some(end) = rest.find(if strong { '*' } else { '_' }) else {
            cursor = start;
            break;
        };
        let matches = if strong {
            rest[end..].starts_with(mark)
        } else {
            end != 0
                && (start == 0 || !word(s.as_bytes()[start - 1]))
                && !rest.as_bytes().get(end + 1).is_some_and(|b| word(*b))
        };
        if matches {
            out.push_str(&rest[..end]);
            cursor = start + mark.len() * 2 + end;
        } else {
            // Allow the second star of a failed match to start a pair.
            out.push(if strong { '*' } else { '_' });
            cursor = start + 1;
        }
    }
    out.push_str(&s[cursor..]);
    out
}

fn without_attribution(s: &str) -> Option<&str> {
    let (s, url) = s.rsplit_once(space)?;
    let (s, keyword) = s.trim_end_matches(space).rsplit_once(space)?;
    let (s, who) = s.trim_end_matches(space).rsplit_once(space)?;
    let (prefix, by) = s.trim_end_matches(space).rsplit_once(space)?;
    let username = who.strip_prefix('@')?;
    (!url.is_empty()
        && keyword.eq_ignore_ascii_case("in")
        && by.eq_ignore_ascii_case("by")
        && !username.is_empty()
        && username.bytes().all(|b| word(b) || b == b'-'))
    .then_some(prefix)
}

fn clean(s: &str) -> String {
    let plain = strip_tags(&unlink(&unlink(s, true), false));
    let styled = emphasis(&emphasis(&code(&plain), true), false);
    let text = without_attribution(&styled).unwrap_or(&styled);
    let mut out = String::new();
    for part in text.split(space).filter(|p| !p.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
    }
    out
}

fn after_marker(rest: &str) -> Option<&str> {
    let text = rest.trim_start_matches(space);
    (text.len() < rest.len() && !text.is_empty() && !text.contains(['\r', '\u{2028}', '\u{2029}']))
        .then_some(text)
}
fn bullet(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() != line.len() {
        after_marker(rest.strip_prefix(['.', ')'])?)
    } else {
        after_marker(line.strip_prefix(['-', '*', '+'])?)
    }
}

// Node uses UTF-16 indices. A split surrogate cannot be represented in
// UTF-8, so stop before the character in that one boundary case.
fn clip(mut s: String, max: usize, ellipsis: bool) -> String {
    let mut units = 0;
    for (index, c) in s.char_indices() {
        units += c.len_utf16();
        if units > max {
            s.truncate(index);
            if ellipsis {
                s.push('…');
            }
            break;
        }
    }
    s
}

pub fn parse(md: &str) -> Value {
    let mut truncated = md.len() > LIMIT;
    let mut sections = Vec::new();
    let mut name = String::from("Summary");
    let mut items = Vec::new();
    let mut skip = false;
    let md = &md[..md.floor_char_boundary(LIMIT)];
    for raw in md.split('\n') {
        let line = raw.trim_matches(space);
        if line.is_empty() {
            continue;
        }
        let rest = line.trim_start_matches('#');
        if let Some(title) =
            after_marker(rest).filter(|_| (2..=4).contains(&(line.len() - rest.len())))
        {
            if !items.is_empty() {
                sections.push(json!({"name":name, "items":items}));
                items.clear();
            }
            name = clip(clean(title), 60, false);
            let lower = name.to_ascii_lowercase();
            skip = ["contributors", "full changelog", "sponsors"]
                .iter()
                .any(|needle| lower.contains(needle));
            continue;
        }
        if skip {
            continue;
        }
        let text = match bullet(line) {
            Some(text) => text,
            None if sections.is_empty() && name == "Summary" => line,
            None => continue,
        };
        let item = clean(text);
        const FOOTER: &str = "full changelog";
        if item.encode_utf16().take(3).count() < 3
            || (item
                .get(..FOOTER.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(FOOTER))
                && !item.as_bytes().get(FOOTER.len()).is_some_and(|b| word(*b)))
        {
            continue;
        }
        if sections.len() == SECTIONS {
            truncated = true;
            break;
        }
        if items.len() == ITEMS {
            truncated = true;
            // A ninth item means the rest of this section cannot be shown.
            skip = true;
            continue;
        }
        items.push(clip(item, 400, true));
    }
    if !items.is_empty() {
        sections.push(json!({"name":name,"items":items}));
    }
    json!({"sections":sections,"truncated":truncated})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_lead_and_bullets_but_ignores_boilerplate() {
        let md = "A [short](https://example.test) **intro**\r\n![badge](url)\n\
                  ## **Changes**\n- Fix <b>one</b> by @dev-1 in https://example.test/1\n\
                  2) Update \x60some_id\x60 and _paths_\n+ a_b_c\t  stays\n\
                  prose under headings is skipped\n## New Contributors\n- ignored\n\
                  ### sponsors\n- ignored\n#### More\n* _OK_!\n* Full Changelog: url\n";
        assert_eq!(
            parse(md),
            json!({"sections":[
            {"name":"Summary","items":["A short intro"]},
            {"name":"Changes","items":["Fix one","Update some_id and paths","a_b_c stays"]},
            {"name":"More","items":["OK!"]}
        ],"truncated":false})
        );
    }

    #[test]
    fn removes_images_first_without_decoding_entities_or_stripping_identifiers() {
        assert_eq!(clean("[![alt](badge)](target) **A** &amp; B"), "A &amp; B");
        assert_eq!(clean("a<<x> b<> <unfinished"), "a b<> <unfinished");
        assert_eq!(
            clean("use _one_ with data_key_name and __literal__"),
            "use one with data_key_name and __literal__"
        );
        assert_eq!(clean("fix by @abc in url <br>"), "fix by @abc in url");
        assert_eq!(
            clean("value \x60\x60\x60a b\x60 and \x60orphan"),
            "value a b and \x60orphan"
        );
        assert_eq!(clean("x BY @a_b IN ref"), "x");
    }

    #[test]
    fn limits_are_per_section_and_utf16() {
        let md = format!(
            "## {}\n{}{}",
            "🚀".repeat(31),
            format!("- {}a\n", "🚀".repeat(200)).repeat(9),
            "## Next\n- item\n".repeat(6)
        );
        let row = parse(&md);
        assert_eq!(row["truncated"], true);
        assert_eq!(row["sections"].as_array().unwrap().len(), 6);
        let first = &row["sections"][0];
        assert_eq!(first["name"], "🚀".repeat(30));
        assert_eq!(first["items"].as_array().unwrap().len(), 8);
        assert_eq!(first["items"][0], format!("{}…", "🚀".repeat(200)));
        assert_eq!(
            parse(&"## Contributors\n- ignored\n".repeat(9)),
            json!({"sections":[],"truncated":false})
        );
    }

    #[test]
    fn malformed_delimiters_and_size_limit() {
        let open = "[".repeat(100_000);
        assert_eq!(clean(&open), open);
        assert_eq!(clean("![[[oops](unterminated"), "![[[oops](unterminated");
        assert_eq!(
            parse(&" ".repeat(LIMIT + 1)),
            json!({"sections":[],"truncated":true})
        );
    }
}
