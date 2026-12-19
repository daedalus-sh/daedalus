//! What a build's GitHub report says (app/src/lib/build-report-text.ts and
//! lib/github-app.ts `checkRunOutput`): the check run named `daedalus`, its
//! title, summary and fenced log, and the Deployment status a deploy earns.
//! Core decides the words; edge posts them.
use crate::builds::{BuildState, Publish};
use crate::queue::BuildRow;
use serde::{Deserialize, Serialize};

pub const CHECK_RUN_NAME: &str = "daedalus";
pub const CHECK_RUN_TEXT_MAX_BYTES: usize = 65_535;
pub const SUMMARY_MAX_BYTES: usize = 60_000;
pub const TEXT_MAX_BYTES: usize = 64_000;
pub const TEXT_OMITTED_PREFIX: &str = "… earlier lines omitted\n";
pub const SUMMARY_TRUNCATED_SUFFIX: &str = "\n… truncated";
pub const TITLE_MAX_CHARS: usize = 200;

const ESC: char = '\u{1b}';
const BEL: char = '\u{07}';
const CSI8: char = '\u{9b}';

/// lib/ansi.ts `stripAnsi`: CSI (7- and 8-bit), OSC, and any other two-byte
/// escape, tried in that order at each position as the regex alternation is.
pub fn strip_ansi(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let csi = |mut j: usize| -> Option<usize> {
        while j < c.len() && ('0'..='?').contains(&c[j]) {
            j += 1;
        }
        while j < c.len() && (' '..='/').contains(&c[j]) {
            j += 1;
        }
        (j < c.len() && ('@'..='~').contains(&c[j])).then_some(j + 1)
    };
    while i < c.len() {
        let end = if c[i] == ESC && c.get(i + 1) == Some(&'[') {
            csi(i + 2)
        } else if c[i] == CSI8 {
            csi(i + 1)
        } else {
            None
        }
        .or_else(|| {
            if c[i] != ESC || c.get(i + 1) != Some(&']') {
                return None;
            }
            let mut j = i + 2;
            while j < c.len() && c[j] != BEL && c[j] != ESC {
                j += 1;
            }
            match c.get(j) {
                Some(&BEL) => Some(j + 1),
                Some(&ESC) if c.get(j + 1) == Some(&'\\') => Some(j + 2),
                _ => None,
            }
        })
        .or_else(|| {
            (c[i] == ESC && c.get(i + 1).is_some_and(|n| ('@'..='_').contains(n))).then_some(i + 2)
        });
        match end {
            Some(e) => i = e,
            None => {
                out.push(c[i]);
                i += 1;
            }
        }
    }
    out
}

fn is_continuation(b: Option<&u8>) -> bool {
    b.is_some_and(|b| b & 0xc0 == 0x80)
}

fn head_bytes(b: &[u8], max: usize) -> String {
    let mut end = max.min(b.len());
    while end > 0 && is_continuation(b.get(end)) {
        end -= 1;
    }
    String::from_utf8_lossy(&b[..end]).into_owned()
}

fn tail_lines(b: &[u8], max: usize) -> String {
    let mut start = b.len().saturating_sub(max);
    if start == 0 || b[start - 1] != b'\n' {
        let nl = b[start..]
            .iter()
            .position(|x| *x == b'\n')
            .map(|p| p + start);
        match nl {
            Some(nl) if nl + 1 < b.len() => start = nl + 1,
            _ => {
                while start < b.len() && is_continuation(b.get(start)) {
                    start += 1
                }
            }
        }
    }
    String::from_utf8_lossy(&b[start..]).into_owned()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckRunOutput {
    pub title: String,
    pub summary: String,
    pub text: String,
}

/// A check run's `output`, fitted to GitHub's limits by UTF-8 bytes; the log
/// keeps its tail, where a build says why it failed.
pub fn check_run_output(title: &str, summary: &str, log_tail: &str) -> CheckRunOutput {
    let summary = strip_ansi(summary);
    let summary = if summary.len() <= SUMMARY_MAX_BYTES {
        summary
    } else {
        head_bytes(
            summary.as_bytes(),
            SUMMARY_MAX_BYTES - SUMMARY_TRUNCATED_SUFFIX.len(),
        ) + SUMMARY_TRUNCATED_SUFFIX
    };
    let text = strip_ansi(log_tail);
    let text = if text.len() <= TEXT_MAX_BYTES {
        text
    } else {
        TEXT_OMITTED_PREFIX.to_owned()
            + &tail_lines(text.as_bytes(), TEXT_MAX_BYTES - TEXT_OMITTED_PREFIX.len())
    };
    CheckRunOutput {
        title: strip_ansi(title),
        summary,
        text,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Delivery {
    Deploy,
    Candidate,
    Pinned,
}

/// The app facts deciding whether a succeeded build is deployed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppFacts {
    pub deploy_enable: bool,
    pub source_mode: String,
    pub image: Option<String>,
}

pub fn delivery_of(publish: Publish, app: Option<&AppFacts>) -> Delivery {
    if publish == Publish::Candidate {
        return Delivery::Candidate;
    }
    match app {
        Some(a) if a.deploy_enable && a.source_mode != "local" => {
            if a.image.as_deref().is_some_and(|i| i.contains("@sha256:")) {
                Delivery::Pinned
            } else {
                Delivery::Deploy
            }
        }
        _ => Delivery::Pinned,
    }
}

pub fn sha7(sha: &str) -> String {
    sha.chars().take(7).collect()
}

fn longest_run(s: &str, ch: char) -> usize {
    let (mut best, mut run) = (0, 0);
    for c in s.chars() {
        run = if c == ch { run + 1 } else { 0 };
        best = best.max(run);
    }
    best
}

/// Inline code that survives backticks in the value.
pub fn code(s: &str) -> String {
    let fence = "`".repeat(longest_run(s, '`') + 1);
    let pad = if s.starts_with('`') || s.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{s}{pad}{fence}")
}

/// One Markdown table cell.
pub fn cell(s: &str) -> String {
    let piped = s.replace('|', "\\|");
    piped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Drop at least `n` bytes from the front, on a whole line when there is one.
pub fn drop_head(s: &str, n: usize) -> String {
    let b = s.as_bytes();
    let mut start = n.min(b.len());
    match b[start..].iter().position(|x| *x == b'\n') {
        Some(p) => start += p + 1,
        None => {
            while start < b.len() && is_continuation(b.get(start)) {
                start += 1
            }
        }
    }
    String::from_utf8_lossy(&b[start..]).into_owned()
}

/// The log as a code block no backtick inside can close, within GitHub's
/// byte limit; a pathological run of backticks costs earlier lines.
pub fn fence_log(log: &str) -> String {
    let mut body = log.strip_suffix('\n').unwrap_or(log).to_owned();
    for _ in 0..16 {
        let fence = "`".repeat(3.max(longest_run(&body, '`') + 1));
        let block = format!("{fence}\n{body}\n{fence}");
        if block.len() <= CHECK_RUN_TEXT_MAX_BYTES {
            return block;
        }
        let over = block.len() - CHECK_RUN_TEXT_MAX_BYTES;
        body = drop_head(&body, over);
    }
    format!("```\n{}\n```", drop_head(&body.replace('`', "'"), 16))
}

fn phase_of(row: &BuildRow) -> &str {
    if row.phase.is_empty() {
        row.state.word()
    } else {
        &row.phase
    }
}

/// The check run's title, before the clamp. `box_host` is the site's hostname.
pub fn title_text(row: &BuildRow, box_host: &str, delivery: Option<Delivery>) -> String {
    match row.state {
        BuildState::Succeeded => match delivery {
            None | Some(Delivery::Deploy) => format!("Built on {box_host}"),
            Some(d) => format!(
                "Built on {box_host}, not deployed ({})",
                serde_json::to_value(d)
                    .expect("word")
                    .as_str()
                    .expect("word")
            ),
        },
        BuildState::Failed => match &row.error {
            None => format!("Build failed on {box_host}"),
            Some(e) => format!("Build failed on {box_host}: {e}"),
        },
        BuildState::Cancelled => match &row.error {
            None => "Build cancelled".into(),
            Some(e) => format!("Build {e}"),
        },
        BuildState::Superseded => match row.phase.strip_prefix("superseded by ") {
            Some(rest) => format!("Superseded by {rest}"),
            None => "Build superseded".into(),
        },
        _ => format!("Building on {box_host} — {}", phase_of(row)),
    }
}

/// core/github-checks.ts `clampChars`: at most `max` UTF-16 units, with an
/// ellipsis in the last when cut.
pub fn clamp_chars(s: &str, max: usize) -> String {
    if s.encode_utf16().count() <= max {
        return s.to_owned();
    }
    let mut out = String::new();
    let mut units = 0;
    for ch in s.chars() {
        if units + ch.len_utf16() > max - 1 {
            break;
        }
        units += ch.len_utf16();
        out.push(ch);
    }
    out + "…"
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Conclusion {
    Success,
    Failure,
    Cancelled,
}

pub fn conclusion(state: BuildState) -> Option<Conclusion> {
    match state {
        BuildState::Succeeded => Some(Conclusion::Success),
        BuildState::Failed => Some(Conclusion::Failure),
        BuildState::Cancelled | BuildState::Superseded => Some(Conclusion::Cancelled),
        _ => None,
    }
}

/// A deploy journal row, newest first, as the matcher reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeployLike {
    pub digest: String,
    pub revision: Option<String>,
    pub result: String,
    pub http_code: Option<String>,
    pub started_at: i64,
}

/// The deploy of this build: the pushed digest, else the image's revision,
/// among deploys that started after the build did.
pub fn match_deploy<'a>(
    deploys: &'a [DeployLike],
    digest: Option<&str>,
    sha: &str,
    started_at: Option<i64>,
    created_at: i64,
) -> Option<&'a DeployLike> {
    let since = started_at.unwrap_or(created_at);
    let recent: Vec<&DeployLike> = deploys.iter().filter(|d| d.started_at >= since).collect();
    digest
        .and_then(|g| recent.iter().find(|d| d.digest == g))
        .or_else(|| recent.iter().find(|d| d.revision.as_deref() == Some(sha)))
        .copied()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployStatus {
    pub state: String,
    pub description: String,
}

pub fn deploy_status(d: &DeployLike) -> DeployStatus {
    let code = d.http_code.as_deref().filter(|c| !c.is_empty());
    if d.result == "ok" {
        let description = if d.http_code.as_deref() == Some("unverified") {
            "Deployed. Not health-checked: the app has no ingress.".to_owned()
        } else {
            match code {
                Some(c) => format!("Deployed and answering (HTTP {c})."),
                None => "Deployed and answering.".to_owned(),
            }
        };
        return DeployStatus {
            state: "success".into(),
            description,
        };
    }
    let last = code
        .map(|c| format!(" (last HTTP {c})"))
        .unwrap_or_default();
    DeployStatus {
        state: "failure".into(),
        description: format!(
            "Deployed, but the health check failed{last}. The new image is still running."
        ),
    }
}

/// `Number.prototype.toFixed`, ties away from zero as the spec's "larger n".
fn to_fixed(x: f64, digits: i32) -> String {
    let scale = 10f64.powi(digits);
    let scaled = x * scale;
    let rounded = if (scaled - scaled.trunc()).abs() == 0.5 {
        scaled.trunc() + scaled.signum()
    } else {
        scaled.round()
    };
    format!("{:.*}", digits as usize, rounded / scale)
}

/// lib/format.ts `bytes`.
pub fn bytes(v: f64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let (mut n, mut u) = (v, 0);
    while n >= 1024.0 && u < UNITS.len() - 1 {
        n /= 1024.0;
        u += 1;
    }
    format!(
        "{} {}",
        to_fixed(n, if n >= 10.0 || u == 0 { 0 } else { 1 }),
        UNITS[u]
    )
}

/// lib/format.ts `ms`.
pub fn ms_text(v: f64) -> String {
    if v < 1000.0 {
        return format!("{} ms", to_fixed(v, 0));
    }
    if v < 60_000.0 {
        return format!("{} s", to_fixed(v / 1000.0, 1));
    }
    let total = (v / 1000.0 + 0.5).floor() as i64;
    format!("{}m {}s", total / 60, total % 60)
}

fn pushed_tags(
    publish: Publish,
    sha: &str,
    facts: Option<&serde_json::Value>,
) -> (Vec<String>, bool) {
    let actual: Vec<String> = facts
        .and_then(|f| f.pointer("/image/tags"))
        .and_then(|t| t.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if !actual.is_empty() {
        return (actual, true);
    }
    let tags = match publish {
        Publish::Candidate => vec![format!("candidate-{sha}")],
        Publish::Live => vec![format!("sha-{sha}"), "latest".into()],
    };
    (tags, false)
}

/// The check run's Markdown summary, including Railpack's detection.
pub fn summary(row: &BuildRow, delivery: Option<Delivery>) -> String {
    let mut l = Vec::new();
    let strategy = row.resolved_strategy.unwrap_or(row.strategy);
    l.push(format!(
        "- Commit {}, requested by {}",
        code(&sha7(&row.sha)),
        row.requested_by.word()
    ));
    let auto = row.strategy == crate::builds::Strategy::Auto && row.resolved_strategy.is_some();
    l.push(format!(
        "- Strategy: {}{}",
        strategy.word(),
        if auto { " (auto)" } else { "" }
    ));
    l.push(format!("- Publish: {}", row.publish.word()));
    match (row.state, delivery) {
        (BuildState::Succeeded, Some(Delivery::Deploy)) => {
            l.push("- Result: built, deploying".into())
        }
        (BuildState::Succeeded, Some(d)) => l.push(format!(
            "- Result: built, not deployed ({})",
            serde_json::to_value(d)
                .expect("word")
                .as_str()
                .expect("word")
        )),
        (BuildState::Failed, _) => l.push(match &row.error {
            None => "- Result: failed".into(),
            Some(e) => format!("- Result: failed: {e}"),
        }),
        (BuildState::Cancelled | BuildState::Superseded, _) => {
            l.push(format!("- Result: {}", phase_of(row)))
        }
        _ => {}
    }
    let d = crate::detect::detection_from_status(&row.detected).value();
    let mut parts = Vec::new();
    for k in ["provider", "framework"] {
        if let Some(v) = d[k].as_str() {
            parts.push(v.to_owned())
        }
    }
    for (k, name) in [("node", "Node"), ("pnpm", "pnpm")] {
        if let (Some(v), Some(source)) = (d[k]["version"].as_str(), d[k]["source"].as_str()) {
            parts.push(format!("{name} {v} ({source})"))
        }
    }
    if let Some(s) = d["startCommand"].as_str() {
        parts.push(format!("start {}", code(s)))
    }
    if let Some(s) = d["railpackVersion"].as_str() {
        parts.push(format!("Railpack {s}"))
    }
    if !parts.is_empty() {
        l.push(format!("- Detected: {}", parts.join(" · ")))
    }
    if let Some(a) = d["aptPackages"].as_array().filter(|a| !a.is_empty()) {
        l.push(format!(
            "- Runtime apt packages: {}",
            a.iter()
                .filter_map(|x| x.as_str().map(code))
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }
    if let Some(c) = &row.checks {
        let ran = if c.ran.is_empty() {
            "none".to_owned()
        } else {
            c.ran.iter().map(|r| code(r)).collect::<Vec<_>>().join(", ")
        };
        let failed = c
            .failed
            .as_ref()
            .map(|f| format!("; failed: {}", code(f)))
            .unwrap_or_default();
        l.push(format!("- Checks: {ran}{failed}"));
    }
    if !row.timings.is_empty() {
        let parts: Vec<(String, f64)> = row
            .timings
            .iter()
            .map(|(k, v)| (k.clone(), v.as_f64().unwrap_or(0.0)))
            .collect();
        let total: f64 = parts.iter().map(|(_, v)| v).sum();
        let each: Vec<String> = parts
            .iter()
            .map(|(k, v)| format!("{k} {}", ms_text(*v)))
            .collect();
        l.push(format!(
            "- Timings: {} · total {}",
            each.join(" · "),
            ms_text(total)
        ));
    }
    if let Some(digest) = &row.digest {
        l.push(format!(
            "- Image: {}",
            code(row.image_ref.as_deref().unwrap_or(digest))
        ));
        if row
            .image_ref
            .as_deref()
            .is_some_and(|r| !r.contains(digest.as_str()))
        {
            l.push(format!("- Digest: {}", code(digest)));
        }
        let (tags, actual) = pushed_tags(row.publish, &row.sha, row.facts.as_ref());
        l.push(format!(
            "- Tags{}: {}",
            if actual { "" } else { " (expected)" },
            tags.iter().map(|t| code(t)).collect::<Vec<_>>().join(", ")
        ));
    }
    if let Some(size) = row.size_bytes {
        l.push(format!("- Pull size: {}", bytes(size)));
    }
    if let Some(run) = row
        .facts
        .as_ref()
        .and_then(|f| f.get("run"))
        .filter(|r| r.is_object())
    {
        let mut parts = Vec::new();
        if let Some(r) = run.get("runner").and_then(|v| v.as_str()) {
            parts.push(format!("runner {r}"));
        }
        if let Some(total) = run.get("stepsTotal").and_then(|v| v.as_f64()) {
            let cached = run
                .get("stepsCached")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            parts.push(format!("{}/{} steps cached", num(cached), num(total)));
        }
        if let Some(b) = run.get("cacheImported").and_then(|v| v.as_bool()) {
            parts.push(format!("cache {}", if b { "imported" } else { "cold" }));
        }
        if run.get("cacheExported").and_then(|v| v.as_bool()) == Some(true) {
            parts.push("cache exported".into());
        }
        if !parts.is_empty() {
            l.push(format!("- Builder: {}", parts.join(" · ")));
        }
    }
    if let Some(a) = d["packages"].as_array().filter(|a| !a.is_empty()) {
        l.extend(
            [
                "",
                "**Tools**",
                "",
                "| tool | version | requested | source |",
                "| --- | --- | --- | --- |",
            ]
            .map(String::from),
        );
        for x in a.iter().take(20) {
            let fields = ["name", "version", "requested", "source"]
                .map(|k| cell(x[k].as_str().unwrap_or("—")));
            l.push(format!("| {} |", fields.join(" | ")));
        }
    }
    if let Some(logs) = d["logs"].as_array() {
        for (i, x) in logs
            .iter()
            .filter(|x| {
                matches!(
                    x["level"]
                        .as_str()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .as_str(),
                    "warn" | "suggestion" | "deprecation" | "error"
                )
            })
            .take(20)
            .enumerate()
        {
            if i == 0 {
                l.extend(["", "**Railpack said**", ""].map(String::from));
            }
            let docs = x["docsPath"]
                .as_str()
                .map(|p| format!(" ({p})"))
                .unwrap_or_default();
            l.push(format!(
                "- {}: {}{docs}",
                x["level"].as_str().unwrap_or(""),
                x["message"].as_str().unwrap_or("")
            ));
        }
    }
    if let Some(w) = row
        .warnings
        .as_ref()
        .and_then(|w| w.as_array())
        .filter(|w| !w.is_empty())
    {
        l.push(String::new());
        l.push("**Warnings**".into());
        l.push(String::new());
        for x in w {
            l.push(format!(
                "- {}",
                x.get("message").and_then(|m| m.as_str()).unwrap_or("")
            ));
        }
    }
    l.join("\n")
}

/// `String(n)` for a whole or fractional count.
fn num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e21 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// The build page a report links to.
pub fn build_url(control_plane: Option<&str>, app: &str, id: &str) -> Option<String> {
    let enc = |s: &str| -> String {
        s.bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect()
    };
    control_plane.map(|h| format!("https://{h}/apps/{}/builds/{}", enc(app), enc(id)))
}
