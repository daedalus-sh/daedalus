//! Home (app/src/modules/home/data/): house, photos and files are their
//! modules' pages alone; signin and tools are the category's.
use super::super::operations::OpError;
use super::pages::{local_day, now_ms};
use super::{arr, b, empty_gap, n, o, pending_gap, s, Facts, Load, NULL};

pub(super) async fn load(f: &Facts, tab: &str) -> Load {
    match tab {
        "signin" => signin(f).await,
        // `loadTools`.
        "tools" => Ok(o(vec![
            ("version", NULL),
            ("gap", empty_gap()),
            ("status", NULL),
        ])),
        _ => Err(OpError::Failed),
    }
}

/// `loadIdp` (signin.ts): every reading is `home.signin.idp`'s and the gap
/// `home.signin.feeds`'s; the 14 days are the box's own, a day that repeats
/// across a clock change written once.
async fn signin(f: &Facts) -> Load {
    const DAYS: i64 = 14;
    let version = f.image_tag_j("pocket-id");
    let (available, declared) = f.declared_sso().await;
    let now = now_ms();
    let mut days: Vec<String> = Vec::new();
    for i in 0..DAYS {
        let day = local_day(now - (DAYS - 1 - i) * 86_400_000);
        if !days.contains(&day) {
            days.push(day);
        }
    }
    Ok(o(vec![
        ("url", s(&f.base("pocket-id").await)),
        ("version", version.clone()),
        ("gap", pending_gap(version)),
        ("clients", arr()),
        ("users", arr()),
        ("groups", arr()),
        ("devices", arr()),
        (
            "daily",
            super::super::reports::J::Arr(
                days.iter()
                    .map(|d| o(vec![("date", s(d)), ("authorizations", n(0.0))]))
                    .collect(),
            ),
        ),
        (
            "window",
            o(vec![
                ("days", n(DAYS as f64)),
                ("signIns", n(0.0)),
                ("authorizations", n(0.0)),
                ("consents", n(0.0)),
                ("people", n(0.0)),
            ]),
        ),
        ("signups", NULL),
        ("truncated", b(false)),
        (
            "nix",
            o(vec![
                ("available", b(available)),
                ("declared", n(declared as f64)),
                ("orphans", arr()),
                ("unsynced", arr()),
            ]),
        ),
    ]))
}
