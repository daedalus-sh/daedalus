//! Apps › AI › Claude, Shotter and T3 Code (ui/src/lib/dashboard/claude.ts,
//! shotter.ts, t3code.ts): the controller's Remote Control report and
//! roster, the shot runner's ledger on disk, and T3 Code's status file.
use super::super::machines;
use super::super::reports::{self, date_parse, J};
use super::gaming::answer;
use super::{arr, b, field, items, n, o, pending_gap, s, text, Facts, Load, NULL};
use crate::api::wire::ApiRequest;
use std::path::{Path, PathBuf};

fn get(v: &J, k: &str) -> J {
    field(v, k).cloned().unwrap_or(NULL)
}
fn now_ms() -> f64 {
    super::pages::now_ms() as f64
}

// ── claude ─────────────────────────────────────────────────────────────────

/// A controller call as the client sees it: the answer, or the error's
/// code and message (`ControllerError`), or no answer at all.
enum Called {
    Answer(J),
    Code(String, String),
    Failed,
}
async fn called(request: ApiRequest) -> Called {
    match machines::call(request).await {
        Ok(Ok(raw)) => reports::parse(raw.get()).map_or(Called::Failed, Called::Answer),
        Ok(Err(e)) => match serde_json::to_value(e.code)
            .ok()
            .and_then(|c| c.as_str().map(str::to_owned))
        {
            Some(code) => Called::Code(code, e.msg),
            None => Called::Failed,
        },
        Err(_) => Called::Failed,
    }
}
const NO_ANSWER: &str = "the controller could not answer this request";

/// `readControllerClaude`: the report, or the state and why there is none.
async fn read_claude() -> (Option<J>, &'static str, J) {
    match called(ApiRequest::ClaudeStatus).await {
        Called::Answer(st) => match field(&st, "report") {
            Some(J::Null) | None => {
                if matches!(field(&st, "wanted"), Some(J::Bool(true))) {
                    (
                        None,
                        "no-report",
                        s("the controller runs Remote Control, and no report from it is fresh"),
                    )
                } else {
                    (
                        None,
                        "not-run",
                        s("Remote Control is off in the controller\u{2019}s policy"),
                    )
                }
            }
            Some(report) => (Some(report.clone()), "", NULL),
        },
        Called::Code(code, _) if code == "unsupported" => (
            None,
            "not-run",
            s("Remote Control not run by the controller"),
        ),
        Called::Code(_, message) => (
            None,
            "unreachable",
            s(&format!("the controller did not answer: {message}")),
        ),
        Called::Failed => (
            None,
            "unreachable",
            s(&format!("the controller did not answer: {NO_ANSWER}")),
        ),
    }
}

/// `readRoster`: the roster, or why there is none.
async fn read_roster() -> (Option<J>, J) {
    match called(ApiRequest::ClaudeRoster).await {
        Called::Answer(r) => match field(&r, "roster") {
            Some(J::Null) | None => (
                None,
                s("the controller\u{2019}s Claude session has not reported a roster yet"),
            ),
            Some(roster) => (Some(roster.clone()), NULL),
        },
        Called::Code(_, message) => (None, s(&message)),
        Called::Failed => (None, s(NO_ANSWER)),
    }
}

/// `epochMs`.
fn epoch_ms(v: Option<&J>) -> J {
    match v {
        Some(J::Str(u)) => String::from_utf16(u)
            .ok()
            .and_then(|t| date_parse(&t))
            .map_or(NULL, n),
        _ => NULL,
    }
}

/// `withStats`: each session with its live process's figures.
fn with_stats(sessions: &[J], stats: &[J]) -> J {
    J::Arr(
        sessions
            .iter()
            .map(|session| {
                let alive = truthy(field(session, "alive"));
                let pid = field(session, "pid");
                // `new Map(stats.map(…))`: the last stat for a pid wins.
                let st = if alive {
                    stats.iter().rev().find(|st| field(st, "pid") == pid)
                } else {
                    None
                };
                let clocks: Vec<f64> = [
                    field(session, "last_activity_at"),
                    st.and_then(|st| field(st, "bridge_at")),
                ]
                .into_iter()
                .filter_map(|c| match c {
                    Some(J::Num(x)) => Some(*x),
                    _ => None,
                })
                .collect();
                let last = if clocks.is_empty() {
                    NULL
                } else {
                    n(clocks.iter().copied().fold(f64::NEG_INFINITY, f64::max))
                };
                let stat = |k: &str| st.and_then(|st| field(st, k)).cloned().unwrap_or(NULL);
                let J::Obj(mut fields) = session.clone() else {
                    return session.clone();
                };
                let mut set = |k: &str, v: J| {
                    let key: Vec<u16> = k.encode_utf16().collect();
                    match fields.iter_mut().find(|(f, _)| *f == key) {
                        Some((_, held)) => *held = v,
                        None => fields.push((key, v)),
                    }
                };
                set("last_activity_at", last);
                set("cpu_ms", stat("cpu_ms"));
                set("rss_bytes", stat("rss_bytes"));
                set("log_bytes", stat("log_bytes"));
                J::Obj(fields)
            })
            .collect(),
    )
}

/// `mergeFacts`.
fn merge_facts(report: Option<&J>, state: &str, detail: J, roster: Option<&J>) -> J {
    let server = match report {
        None => o(vec![
            (
                "state",
                s(if state.is_empty() {
                    "unreachable"
                } else {
                    state
                }),
            ),
            ("detail", detail),
            ("pid", NULL),
            ("startedAt", NULL),
            ("restarts", NULL),
            ("memoryBytes", NULL),
            ("cpuNsec", NULL),
        ]),
        Some(r) => {
            let of_server = |k: &str| {
                roster
                    .and_then(|ro| field(ro, "server"))
                    .and_then(|sv| field(sv, k))
                    .filter(|v| !matches!(v, J::Null))
                    .cloned()
                    .unwrap_or(NULL)
            };
            o(vec![
                ("state", get(r, "state")),
                ("detail", get(r, "detail")),
                ("pid", get(r, "pid")),
                ("startedAt", epoch_ms(field(r, "started_at"))),
                ("restarts", get(r, "restarts")),
                ("memoryBytes", of_server("memory_bytes")),
                ("cpuNsec", of_server("cpu_nsec")),
            ])
        }
    };
    let present = |k: &str| {
        report
            .and_then(|r| field(r, k))
            .filter(|v| !matches!(v, J::Null))
    };
    let remote = present("server").cloned().unwrap_or_else(|| {
        o(vec![
            ("version", NULL),
            ("spawn_mode", NULL),
            ("max_sessions", NULL),
            ("environment_id", NULL),
        ])
    });
    let sessions = with_stats(
        items(present("sessions")),
        items(
            roster
                .and_then(|r| field(r, "session_stats"))
                .filter(|v| !matches!(v, J::Null)),
        ),
    );
    let credentials = present("credentials").cloned().unwrap_or_else(|| {
        o(vec![
            ("present", b(false)),
            ("store", NULL),
            ("subscription_type", NULL),
            ("rate_limit_tier", NULL),
            ("expires_at", NULL),
            ("refresh_expires_at", NULL),
            ("scopes", arr()),
        ])
    });
    let settings = present("settings")
        .cloned()
        .unwrap_or_else(|| o(vec![("model", NULL), ("effort_level", NULL)]));
    o(vec![
        ("server", server),
        ("remote", remote),
        ("sessions", sessions),
        ("roster", roster.cloned().unwrap_or(NULL)),
        ("credentials", credentials),
        ("settings", settings),
        (
            "cli",
            o(vec![(
                "version",
                present("cli_version").cloned().unwrap_or(NULL),
            )]),
        ),
    ])
}

/// `loadClaude`.
pub(super) async fn claude() -> Load {
    let ((report, state, detail), (roster, missing)) = tokio::join!(read_claude(), read_roster());
    let facts = merge_facts(report.as_ref(), state, detail, roster.as_ref());
    let remote_version = field(&facts, "remote")
        .and_then(|r| field(r, "version"))
        .filter(|v| !matches!(v, J::Null))
        .cloned();
    let installed = remote_version.unwrap_or_else(|| {
        field(&facts, "cli")
            .and_then(|c| field(c, "version"))
            .cloned()
            .unwrap_or(NULL)
    });
    let errors = roster
        .as_ref()
        .and_then(|r| field(r, "errors"))
        .filter(|v| !matches!(v, J::Null))
        .cloned()
        .unwrap_or_else(arr);
    Ok(o(vec![
        ("facts", facts),
        ("reporting", b(report.is_some())),
        ("rosterMissing", missing),
        ("rosterErrors", errors),
        ("logState", s("pending")),
        ("events", arr()),
        ("drops", n(0.0)),
        ("gap", pending_gap(installed)),
    ]))
}

// ── shotter ────────────────────────────────────────────────────────────────

const RUNS_SHOWN: usize = 20;
const LOG_LINES: usize = 30;
const COUNTS: [&str; 6] = [
    "consoleError",
    "consoleWarning",
    "pageError",
    "requestFailed",
    "http4xx",
    "http5xx",
];

/// `optional(d, fallback)` over one key: absent is the fallback, anything
/// else must decode.
fn opt_key(v: &J, k: &str, fallback: J, ok: impl Fn(&J) -> bool) -> Option<J> {
    match field(v, k) {
        None => Some(fallback),
        Some(x) if ok(x) => Some(x.clone()),
        Some(_) => None,
    }
}
fn finite(v: &J) -> bool {
    matches!(v, J::Num(x) if x.is_finite())
}
fn is_obj(v: &J) -> bool {
    matches!(v, J::Obj(_))
}
fn iso_ms(v: &J) -> J {
    epoch_ms(Some(v))
}

/// `runShape`, then the run the page draws.
fn run_of(v: &J) -> Option<J> {
    if !is_obj(v) {
        return None;
    }
    let id = match field(v, "id") {
        Some(id @ J::Str(_)) => id.clone(),
        _ => return None,
    };
    let label = opt_key(v, "label", s(""), |x| matches!(x, J::Str(_)))?;
    let ok = opt_key(v, "ok", b(false), |x| matches!(x, J::Bool(_)))?;
    let started = opt_key(v, "startedAt", NULL, |x| matches!(x, J::Null | J::Str(_)))?;
    let duration = opt_key(v, "durationMs", NULL, |x| matches!(x, J::Null) || finite(x))?;
    let shots = opt_key(v, "shots", n(0.0), finite)?;
    let counts = match field(v, "counts") {
        None => o(COUNTS.iter().map(|k| (*k, n(0.0))).collect()),
        Some(c) if is_obj(c) => {
            let mut out = Vec::new();
            for k in COUNTS {
                out.push((k, opt_key(c, k, n(0.0), finite)?));
            }
            o(out)
        }
        Some(_) => return None,
    };
    Some(o(vec![
        ("id", id),
        ("label", label),
        ("ok", ok),
        ("at", iso_ms(&started)),
        ("durationMs", duration),
        ("shots", shots),
        ("counts", counts),
    ]))
}

/// `''.trim() === ''` in JavaScript's sense of white space.
fn blank(line: &str) -> bool {
    line.chars().all(js_space)
}

async fn ledger(root: &Path) -> Vec<J> {
    let Ok(bytes) = tokio::fs::read(root.join("history.jsonl")).await else {
        return Vec::new();
    };
    let raw = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = raw.split('\n').collect();
    let from = lines.len().saturating_sub(RUNS_SHOWN + 1);
    let mut runs: Vec<J> = lines[from..]
        .iter()
        .filter(|l| !blank(l))
        .filter_map(|l| reports::parse(l).as_ref().and_then(run_of))
        .collect();
    let keep = runs.len().saturating_sub(RUNS_SHOWN);
    runs.drain(..keep);
    runs.reverse();
    runs
}

/// `dirBytes`: every file's size under `dir`, or null when it cannot be read.
fn dir_bytes(dir: &Path) -> Option<f64> {
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).ok()? {
            let e = e.ok()?;
            let kind = e.file_type().ok()?;
            if kind.is_dir() {
                stack.push(e.path());
            } else if kind.is_file() {
                total += std::fs::metadata(e.path()).ok()?.len();
            }
        }
    }
    Some(total as f64)
}

/// `RUN_ID`.
fn run_id(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() > 16
        && b[..8].iter().all(u8::is_ascii_digit)
        && b[8] == b'-'
        && b[9..15].iter().all(u8::is_ascii_digit)
        && b[15] == b'-'
        && b[16..]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// JavaScript's default sort: by UTF-16 code units.
fn js_sort(v: &mut [String]) {
    v.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
}

fn latest_run(runs: &Path) -> J {
    let Ok(entries) = std::fs::read_dir(runs) else {
        return NULL;
    };
    let mut ids: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| run_id(n))
        .collect();
    js_sort(&mut ids);
    let Some(id) = ids.pop() else {
        return NULL;
    };
    let dir = runs.join(&id);
    let Ok(files) = std::fs::read_dir(&dir) else {
        return NULL;
    };
    let mut shots: Vec<String> = files
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|f| f.ends_with(".png"))
        .collect();
    js_sort(&mut shots);
    let log: Vec<J> = match std::fs::read(dir.join("log.txt")) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            let lines: Vec<&str> = text.split('\n').filter(|l| !blank(l)).collect();
            let from = lines.len().saturating_sub(LOG_LINES);
            lines[from..].iter().map(|l| s(l)).collect()
        }
        Err(_) => Vec::new(),
    };
    o(vec![
        ("id", s(&id)),
        ("shots", J::Arr(shots.iter().map(|x| s(x)).collect())),
        ("log", J::Arr(log)),
    ])
}

/// `statsShape`, or the zero stats.
async fn stats(root: &Path) -> (J, J, J) {
    let zero = (n(0.0), n(0.0), NULL);
    let Ok(bytes) = tokio::fs::read(root.join("stats.json")).await else {
        return zero;
    };
    let Some(v) = reports::parse(&String::from_utf8_lossy(&bytes)).filter(is_obj) else {
        return zero;
    };
    let decoded = (|| {
        Some((
            opt_key(&v, "totalRuns", n(0.0), finite)?,
            opt_key(&v, "failedRuns", n(0.0), finite)?,
            opt_key(&v, "updatedAt", NULL, |x| matches!(x, J::Null | J::Str(_)))?,
        ))
    })();
    decoded.unwrap_or(zero)
}

fn shotter_dir() -> Option<PathBuf> {
    std::env::var_os("DAEDALUS_DEPLOY_SHOTTER").map(PathBuf::from)
}

/// `loadShotter`.
async fn shotter() -> J {
    let root = shotter_dir();
    let readable = match &root {
        Some(r) => std::fs::read_dir(r).is_ok(),
        None => false,
    };
    let (Some(root), true) = (root, readable) else {
        return o(vec![
            ("available", b(false)),
            ("totalRuns", n(0.0)),
            ("failedRuns", n(0.0)),
            ("updatedAt", NULL),
            ("runs", arr()),
            ("archived", n(0.0)),
            ("runsBytes", NULL),
            ("latest", NULL),
        ]);
    };
    let runs_dir = root.join("runs");
    let (total, failed, updated) = stats(&root).await;
    let runs = ledger(&root).await;
    let (latest, bytes, archived) = {
        let dir = runs_dir.clone();
        tokio::task::spawn_blocking(move || {
            let archived = std::fs::read_dir(&dir).map_or(0, Iterator::count);
            (latest_run(&dir), dir_bytes(&dir), archived)
        })
        .await
        .unwrap_or((NULL, None, 0))
    };
    o(vec![
        ("available", b(true)),
        ("totalRuns", total),
        ("failedRuns", failed),
        ("updatedAt", iso_ms(&updated)),
        ("runs", J::Arr(runs)),
        ("archived", n(archived as f64)),
        ("runsBytes", bytes.map_or(NULL, n)),
        ("latest", latest),
    ])
}

/// `loadShotterTab`.
pub(super) async fn shotter_tab(f: &Facts) -> Load {
    Ok(o(vec![
        ("shotter", shotter().await),
        (
            "shotterGap",
            pending_gap(f.env_j("SHOTTER_PLAYWRIGHT_VERSION")),
        ),
    ]))
}

// ── t3code ─────────────────────────────────────────────────────────────────

/// `loadT3Code`.
pub(super) async fn t3code(f: &Facts) -> Load {
    let path = std::env::var_os("DAEDALUS_T3CODE_STATUS_FILE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let bytes = match &path {
        Some(p) => super::super::operations::read_bounded(p, reports::MAX_FILE).await,
        None => None,
    };
    let now = now_ms();
    let reading = reports::t3::reading(bytes.as_deref(), now);
    let version_status = answer(f, super::super::mcp::browser::version_status_entry).await?;
    let (committed, desired) =
        super::super::site::roster("modules.hiddenProjects", "t3code").await?;
    let status = field(&reading, "status").filter(|v| !matches!(v, J::Null));
    let installed = f
        .env("T3CODE_VERSION")
        .map(|v| s(&v))
        .or_else(|| {
            status
                .and_then(|st| text(field(st, "installedVersion")))
                .filter(|v| !v.is_empty())
                .map(|v| s(&v))
        })
        .unwrap_or(NULL);
    let server_version = status
        .and_then(|st| field(st, "server"))
        .and_then(|sv| field(sv, "version"))
        .filter(|v| !matches!(v, J::Null))
        .cloned();
    let gap = pending_gap(server_version.unwrap_or_else(|| installed.clone()));
    let strings = |v: Vec<serde_json::Value>| {
        J::Arr(
            v.iter()
                .map(|x| reports::parse(&x.to_string()).unwrap_or(NULL))
                .collect(),
        )
    };
    Ok(o(vec![
        ("url", s(&f.base("t3code").await)),
        ("installed", installed),
        ("reading", reading),
        ("gap", gap),
        ("versionStatus", version_status),
        (
            "restartConfirm",
            s(&reports::t3::restart_confirm(bytes.as_deref(), now)),
        ),
        (
            "hidden",
            o(vec![
                ("committed", strings(committed)),
                ("desired", strings(desired)),
            ]),
        ),
    ]))
}

/// JavaScript's truthiness.
fn truthy(v: Option<&J>) -> bool {
    match v {
        None | Some(J::Null) | Some(J::Bool(false)) => false,
        Some(J::Num(x)) => *x != 0.0 && !x.is_nan(),
        Some(J::Str(u)) => !u.is_empty(),
        _ => true,
    }
}
/// What `String.prototype.trim` removes.
fn js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

#[cfg(test)]
pub(super) mod tests_api {
    use super::*;
    pub(in super::super) fn merge(
        report: Option<&J>,
        state: &str,
        detail: J,
        roster: Option<&J>,
    ) -> J {
        merge_facts(report, state, detail, roster)
    }
    pub(in super::super) fn run_id(name: &str) -> bool {
        super::run_id(name)
    }
    pub(in super::super) fn run(v: &J) -> Option<J> {
        run_of(v)
    }
    pub(in super::super) fn blank(line: &str) -> bool {
        super::blank(line)
    }
    pub(in super::super) async fn ledger(root: &Path) -> Vec<J> {
        super::ledger(root).await
    }
    pub(in super::super) fn latest(runs: &Path) -> J {
        latest_run(runs)
    }
    pub(in super::super) fn bytes(dir: &Path) -> Option<f64> {
        dir_bytes(dir)
    }
}
