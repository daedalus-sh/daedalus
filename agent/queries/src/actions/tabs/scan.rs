//! `scanWorkflow` and `cronWords` (`actions/data/parse.ts`), to the letter:
//! the same lines, the same regular expressions read by hand (no regex
//! engine here), so a workflow file says here what it says to Node. Where
//! Node's expressions backtrack, these do too.
use serde_json::{json, Value};

/// JavaScript's `\s`: Unicode White_Space but NEL, and the byte-order mark.
fn ws(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}
/// A line terminator, as `^`, `$` and `.` see one under the `m` flag.
fn terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}
pub(super) fn js_trim(s: &str) -> &str {
    s.trim_matches(ws)
}
fn quote(c: char) -> bool {
    c == '\'' || c == '"'
}
/// `s.replace(/^['"]|['"]$/g, '')`.
fn unquote(s: &str) -> &str {
    let s = s.strip_prefix(quote).unwrap_or(s);
    s.strip_suffix(quote).unwrap_or(s)
}
/// `listItems`.
fn list_items(s: &str) -> Vec<String> {
    let s = s.strip_prefix('[').unwrap_or(s);
    let s = s.strip_suffix(']').unwrap_or(s);
    s.split(',')
        .map(|x| unquote(js_trim(x)).to_owned())
        .filter(|x| !x.is_empty())
        .collect()
}

/// The text as chars, with every position `^` matches at under `m`.
struct Text {
    c: Vec<char>,
}
impl Text {
    fn new(s: &str) -> Self {
        Self {
            c: s.chars().collect(),
        }
    }
    fn starts(&self) -> impl Iterator<Item = usize> + '_ {
        (0..=self.c.len()).filter(|&i| i == 0 || terminator(self.c[i - 1]))
    }
    fn skip_ws(&self, mut i: usize) -> usize {
        while i < self.c.len() && ws(self.c[i]) {
            i += 1;
        }
        i
    }
    fn literal(&self, i: usize, lit: &str) -> Option<usize> {
        let l: Vec<char> = lit.chars().collect();
        (self.c.get(i..i + l.len()) == Some(&l[..])).then_some(i + l.len())
    }
    /// `^\s*-?\s*<key>:` from `p`: the position after the colon.
    fn key(&self, p: usize, key: &str, dash: bool) -> Option<usize> {
        let mut i = self.skip_ws(p);
        if dash && self.c.get(i) == Some(&'-') {
            // `-?` taken; if the key does not follow, not taking it cannot
            // help: the key does not start with `-` or a space.
            i = self.skip_ws(i + 1);
        }
        self.literal(i, key)
    }
    fn string(&self, a: usize, b: usize) -> String {
        self.c[a..b].iter().collect()
    }
    /// Every non-overlapping match of `m(start)`, leftmost first, as
    /// `matchAll` finds them: (end, capture).
    fn all(&self, m: impl Fn(usize) -> Option<(usize, String)>) -> Vec<String> {
        let mut out = Vec::new();
        let mut from = 0;
        let starts: Vec<usize> = self.starts().collect();
        for p in starts {
            if p < from {
                continue;
            }
            if let Some((end, cap)) = m(p) {
                out.push(cap);
                from = end.max(p + 1);
            }
        }
        out
    }
}

/// `scanWorkflow(text)`: `{name, triggers, crons, runsOn, uses, jobs}`.
pub fn scan_workflow(text: &str) -> Value {
    // A trailing `\r` is part of `\r?\n` only before a `\n`.
    let lines: Vec<String> = {
        let n = text.split('\n').count();
        text.split('\n')
            .enumerate()
            .map(|(i, l)| {
                if i + 1 < n {
                    l.strip_suffix('\r').unwrap_or(l).to_owned()
                } else {
                    l.to_owned()
                }
            })
            .collect()
    };
    let blank_or_comment =
        |l: &str| js_trim(l).is_empty() || l.trim_start_matches(ws).starts_with('#');
    let indented = |l: &str| l.chars().next().is_some_and(ws);

    // /^name:\s*\S/
    let name = lines
        .iter()
        .find(|l| {
            l.strip_prefix("name:")
                .is_some_and(|r| r.trim_start_matches(ws).chars().next().is_some())
        })
        .map(|l| js_trim(l["name:".len()..].trim_start_matches(ws)).to_owned());

    let mut triggers: Vec<String> = Vec::new();
    let on_key = |l: &str| -> Option<usize> {
        ["on:", "'on':", "\"on\":"]
            .iter()
            .find(|k| l.starts_with(**k))
            .map(|k| k.len())
    };
    if let Some(at) = lines.iter().position(|l| on_key(l).is_some()) {
        let l = &lines[at];
        let inline = js_trim(l[on_key(l).unwrap_or(0)..].trim_start_matches(ws));
        if !inline.is_empty() {
            triggers.extend(list_items(inline));
        } else {
            for l in &lines[at + 1..] {
                if blank_or_comment(l) {
                    continue;
                }
                if !indented(l) {
                    break;
                }
                // /^ {2}(?:- )?([a-z_]+):?/ and not /^ {3}/
                let Some(rest) = l.strip_prefix("  ") else {
                    continue;
                };
                if rest.starts_with(' ') {
                    continue;
                }
                let word = |s: &str| -> String {
                    s.chars()
                        .take_while(|c| c.is_ascii_lowercase() || *c == '_')
                        .collect()
                };
                let mut w = rest.strip_prefix("- ").map(word).unwrap_or_default();
                if w.is_empty() {
                    w = word(rest);
                }
                if !w.is_empty() {
                    triggers.push(w);
                }
            }
        }
    }

    let t = Text::new(text);
    let len = t.c.len();
    // /^\s*-?\s*cron:\s*['"]?([^'"\n#]+)['"]?/gm
    let cron_char = |c: char| !quote(c) && c != '\n' && c != '#';
    let crons: Vec<String> = t
        .all(|p| {
            let colon = t.key(p, "cron:", true)?;
            let greedy = t.skip_ws(colon);
            for k in (colon..=greedy).rev() {
                for take_quote in [true, false] {
                    let mut i = k;
                    if take_quote {
                        if i < len && quote(t.c[i]) {
                            i += 1;
                        } else {
                            continue;
                        }
                    }
                    let mut j = i;
                    while j < len && cron_char(t.c[j]) {
                        j += 1;
                    }
                    if j > i {
                        let end = if j < len && quote(t.c[j]) { j + 1 } else { j };
                        return Some((end, t.string(i, j)));
                    }
                }
            }
            None
        })
        .into_iter()
        .map(|c| js_trim(&c).to_owned())
        .collect();

    // /^\s*os:\s*(\[[^\]]*\])/gm
    let matrix: Vec<String> = t
        .all(|p| {
            let colon = t.literal(t.skip_ws(p), "os:")?;
            let i = t.skip_ws(colon);
            if t.c.get(i) != Some(&'[') {
                return None;
            }
            let close = (i + 1..len).find(|&j| t.c[j] == ']')?;
            Some((close + 1, t.string(i, close + 1)))
        })
        .iter()
        .flat_map(|s| list_items(s))
        .collect();

    // /^\s*runs-on:\s*(.+)$/gm
    let runs_on: Vec<String> = t
        .all(|p| {
            let colon = t.literal(t.skip_ws(p), "runs-on:")?;
            let greedy = t.skip_ws(colon);
            let k = (colon..=greedy)
                .rev()
                .find(|&k| k < len && !terminator(t.c[k]))?;
            let mut j = k;
            while j < len && !terminator(t.c[j]) {
                j += 1;
            }
            Some((j, t.string(k, j)))
        })
        .into_iter()
        .flat_map(|m| {
            let v = js_trim(&m).to_owned();
            if v.starts_with('[') {
                vec![list_items(&v).join(", ")]
            } else if v.contains("${{") {
                if matrix.is_empty() {
                    vec![v]
                } else {
                    matrix.clone()
                }
            } else {
                vec![unquote(&v).to_owned()]
            }
        })
        .collect();

    // /^\s*-?\s*uses:\s*['"]?([^@\s'"]+)/gm
    let use_char = |c: char| c != '@' && !ws(c) && !quote(c);
    let mut uses: Vec<String> = Vec::new();
    for u in t.all(|p| {
        let colon = t.key(p, "uses:", true)?;
        let mut i = t.skip_ws(colon);
        if i < len && quote(t.c[i]) {
            i += 1;
        }
        let mut j = i;
        while j < len && use_char(t.c[j]) {
            j += 1;
        }
        (j > i).then(|| (j, t.string(i, j)))
    }) {
        if u.starts_with("./") || u.starts_with("docker://") {
            continue;
        }
        let short = u.split('/').take(2).collect::<Vec<_>>().join("/");
        if !uses.contains(&short) {
            uses.push(short);
        }
    }

    let mut jobs = 0_u64;
    if let Some(at) = lines.iter().position(|l| l.starts_with("jobs:")) {
        for l in &lines[at + 1..] {
            if blank_or_comment(l) {
                continue;
            }
            if !indented(l) {
                break;
            }
            // /^ {2}[A-Za-z0-9_-]+:/
            if let Some(rest) = l.strip_prefix("  ") {
                let n = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .count();
                if n > 0 && rest.chars().nth(n) == Some(':') {
                    jobs += 1;
                }
            }
        }
    }

    json!({"name": name, "triggers": triggers, "crons": crons, "runsOn": runs_on, "uses": uses, "jobs": jobs})
}

/// `cronWords(cron)`.
pub fn cron_words(cron: &str) -> String {
    let parts: Vec<&str> = js_trim(cron).split(ws).filter(|s| !s.is_empty()).collect();
    // `"".split(/\s+/)` is `[""]`: a minute, no hour.
    let (Some(min), Some(hour)) = (parts.first().copied(), parts.get(1).copied()) else {
        return cron.to_owned();
    };
    let (dom, mon, dow) = (
        parts.get(2).copied(),
        parts.get(3).copied(),
        parts.get(4).copied(),
    );
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let pad = |s: &str| format!("{s:0>2}");
    let hhmm = |h: &str, m: &str| format!("{}:{} UTC", pad(h), pad(m));
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    if digits(min) && digits(hour) && dom == Some("*") && mon == Some("*") {
        if dow == Some("*") {
            return format!("daily at {}", hhmm(hour, min));
        }
        if let Some(d) = dow.filter(|d| d.len() == 1 && digits(d)) {
            let day = d
                .parse::<usize>()
                .ok()
                .and_then(|n| DAYS.get(n).copied())
                .unwrap_or(d);
            return format!("{day} at {}", hhmm(hour, min));
        }
    }
    if min == "0" && hour.starts_with("*/") && dom == Some("*") {
        return format!("every {} hours", &hour[2..]);
    }
    if min.starts_with("*/") && hour == "*" {
        return format!("every {} minutes", &min[2..]);
    }
    cron.to_owned()
}
