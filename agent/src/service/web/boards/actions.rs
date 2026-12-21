//! Actions (app/src/modules/actions/data/): Runs, Workflows and Minutes are
//! the skeletons the controller's GitHub reads fill (6.1.6). Runners is
//! answered whole (`runners.rs`): the collection and GitHub's runner lists
//! come from the feed reader, the runners this box runs from its own store.
use super::super::operations::OpError;
use super::{arr, b, n, o, s, Facts, Load, J, NULL};

pub(super) async fn load(f: &Facts, tab: &str) -> Load {
    let now = super::pages::now_ms();
    match tab {
        "runs" => Ok(runs(now)),
        "workflows" => Ok(workflows()),
        "minutes" => Ok(minutes(now)),
        "runners" => super::runners::load(f).await,
        _ => Err(OpError::Failed),
    }
}

/// `WINDOW_DAYS`.
const WINDOW_DAYS: i64 = 30;
const DAY_MS: i64 = 86_400_000;

fn utc(ms: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default()
}

/// `dayBuckets([], days, now)` and `dayMinutes(new Map(), days, now)`: one
/// empty column per UTC day, oldest first.
fn days(now: i64) -> J {
    use chrono::Datelike;
    let start = now.div_euclid(DAY_MS) * DAY_MS - (WINDOW_DAYS - 1) * DAY_MS;
    J::Arr(
        (0..WINDOW_DAYS)
            .map(|i| {
                let d = utc(start + i * DAY_MS);
                o(vec![
                    ("label", s(&format!("{}/{}", d.month(), d.day()))),
                    ("value", n(0.0)),
                    ("failed", n(0.0)),
                ])
            })
            .collect(),
    )
}

/// `anonBudget(now)` of a process that has not read GitHub anonymously.
fn budget() -> J {
    o(vec![
        ("remaining", NULL),
        ("resetAt", n(0.0)),
        ("spent", b(false)),
    ])
}

/// `loadRuns`.
fn runs(now: i64) -> J {
    o(vec![
        ("windowDays", n(WINDOW_DAYS as f64)),
        (
            "totals",
            o(vec![
                ("runs", n(0.0)),
                ("ok", n(0.0)),
                ("failed", n(0.0)),
                ("cancelled", n(0.0)),
                ("running", n(0.0)),
                ("queued", n(0.0)),
                ("p50", NULL),
                ("p95", NULL),
                ("readable", n(0.0)),
                ("watched", n(0.0)),
            ]),
        ),
        ("running", arr()),
        ("recent", arr()),
        ("failures", arr()),
        ("days", days(now)),
        ("byRepo", arr()),
        ("byWorkflow", arr()),
        ("byEvent", arr()),
        ("unreadable", arr()),
        ("publicRepos", n(0.0)),
        ("budget", budget()),
    ])
}

fn os_zero() -> J {
    o(vec![
        ("linux", n(0.0)),
        ("windows", n(0.0)),
        ("macos", n(0.0)),
        ("unknown", n(0.0)),
    ])
}

/// `assembleWorkflows([])`.
fn workflows() -> J {
    o(vec![
        ("repos", arr()),
        (
            "totals",
            o(vec![
                ("workflows", n(0.0)),
                ("scheduled", n(0.0)),
                ("dispatchable", n(0.0)),
                ("onPush", n(0.0)),
                ("onPullRequest", n(0.0)),
                ("images", os_zero()),
                ("selfHosted", n(0.0)),
                ("actions", arr()),
            ]),
        ),
    ])
}

/// `loadMinutes`.
fn minutes(now: i64) -> J {
    use chrono::Datelike;
    let d = utc(now);
    let month = d.format("%B").to_string();
    o(vec![
        ("windowDays", n(WINDOW_DAYS as f64)),
        (
            "month",
            o(vec![
                ("label", s(&format!("{month} {}", d.year()))),
                ("from", s(&format!("{:04}-{:02}-01", d.year(), d.month()))),
            ]),
        ),
        ("allowance", n(2000.0)),
        (
            "totals",
            o(vec![
                ("billed", n(0.0)),
                ("billedThisMonth", n(0.0)),
                ("raw", os_zero()),
                ("billedByOs", os_zero()),
                ("selfHosted", n(0.0)),
                ("jobs", n(0.0)),
                ("unread", n(0.0)),
                ("readableRepos", n(0.0)),
            ]),
        ),
        ("byRepo", arr()),
        ("byWorkflow", arr()),
        ("days", days(now)),
        ("saving", arr()),
        (
            "multipliers",
            o(vec![
                ("linux", n(1.0)),
                ("windows", n(2.0)),
                ("macos", n(10.0)),
                ("unknown", n(1.0)),
            ]),
        ),
    ])
}

#[cfg(test)]
pub(super) fn tests_runs(now: i64) -> J {
    runs(now)
}
#[cfg(test)]
pub(super) fn tests_minutes(now: i64) -> J {
    minutes(now)
}
