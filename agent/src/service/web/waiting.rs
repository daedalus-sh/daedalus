//! What waits for the owner (7.7): a restart that is owed, a computer that
//! asks to join, updates, changes nobody applied, a key that ends and a setup
//! nobody finished. None of it is a fault; what is broken is the verdict's.
use super::ends::{self, Ending, Ends};
use super::infrastructure::catalog;
use super::operations::{ignored, output, Context, OpError, Reply};
use super::reports::{self, stringify, J};
use super::runs::{now, Owner, Ownership};
use super::{mcp, verdict};
use serde::Serialize;
use serde_json::Value;
use std::{fs, future::Future, pin::Pin};

const DAY: i64 = 24 * 3600;
/// How long before its end a key the owner renews is worth a word.
const AHEAD: i64 = 60 * DAY;
/// What renews by itself waits for nobody, until it is this late.
const LATE: i64 = 21 * DAY;

#[derive(Serialize, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WaitingList {
    /// Seconds since 1970.
    pub checked_at: i64,
    /// The most pressing first.
    pub things: Vec<Waiting>,
    /// What could not be asked, so something of it may wait unseen.
    pub unread: Vec<WaitingKind>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    pub kind: WaitingKind,
    pub name: String,
    pub says: String,
    pub owner: Option<Owner>,
    /// The computer's id.
    pub id: Option<String>,
    /// How many there are, for updates and changes.
    pub count: Option<u32>,
    /// Each of them by name.
    pub names: Vec<String>,
    /// When it ends, for a key.
    pub ends_at: Option<i64>,
    /// What stops if nobody does anything.
    pub stops: Option<String>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum WaitingKind {
    Restart,
    Computer,
    Updates,
    Changes,
    Ends,
    Setup,
}

fn waits(kind: WaitingKind, name: impl Into<String>, says: impl Into<String>) -> Waiting {
    Waiting {
        kind,
        name: name.into(),
        says: says.into(),
        owner: None,
        id: None,
        count: None,
        names: vec![],
        ends_at: None,
        stops: None,
    }
}

/// `a, b and 3 more`.
fn some(names: &[String]) -> String {
    match names {
        [a, b, _, rest @ ..] if !rest.is_empty() => format!("{a}, {b} and {} more", rest.len() + 1),
        [most @ .., last] if !most.is_empty() => format!("{} and {last}", most.join(", ")),
        _ => names.concat(),
    }
}

fn updates(mut names: Vec<String>) -> Option<Waiting> {
    let mut seen = std::collections::BTreeSet::new();
    names.retain(|n| seen.insert(n.clone()));
    (!names.is_empty()).then(|| Waiting {
        count: Some(names.len() as u32),
        names: names.clone(),
        ..waits(WaitingKind::Updates, "Updates", some(&names))
    })
}

/// The names behind `updates.pending` and the game servers' versions.
fn behind(pending: &Value, games: &Value, own: Option<&Ownership>) -> Vec<String> {
    let service = |id: &str| own.and_then(|o| o.container(id)).map(|o| o.name);
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut names = vec![];
    // What a build is made from has no service, and comes last.
    let mut parts = vec![];
    // One that moves with a change of the system is not the owner's to press.
    let images = list(&pending["images"]);
    for image in images.iter().filter(|i| i["updatable"] == true) {
        let id = image["container"].as_str().unwrap_or_default();
        match service(id) {
            Some(name) => names.push(name),
            None => parts.push(id.to_owned()),
        }
    }
    let ahead = matches!(
        pending["engine"]["verdict"].as_str(),
        Some("behind-origin" | "unpinned" | "released")
    );
    if ahead {
        names.push("Daedalus".into());
    }
    names.extend(
        list(&pending["tools"])
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_owned)),
    );
    for (id, game) in games.as_object().into_iter().flatten() {
        if !list(&game["moves"]).is_empty() {
            names.push(service(id).unwrap_or_else(|| id.clone()));
        }
    }
    names.extend(parts);
    names
}

fn changes(n: usize) -> Option<Waiting> {
    let says = match n {
        0 => return None,
        1 => "1 change waits to be applied".into(),
        n => format!("{n} changes wait to be applied"),
    };
    Some(Waiting {
        count: Some(n as u32),
        ..waits(WaitingKind::Changes, "Settings", says)
    })
}

fn ending(e: Ending, now: i64) -> Option<Waiting> {
    let left = e.ends_at.filter(|_| e.ends == Ends::Known)? - now;
    let itself = e.by_itself == Some(true);
    if left > if itself { LATE } else { AHEAD } {
        return None;
    }
    let says = match (left <= 0, itself) {
        (true, _) => "It has ended",
        (_, true) => "It should have renewed by itself by now",
        _ => "Ends soon",
    };
    Some(Waiting {
        owner: e.owner,
        ends_at: e.ends_at,
        stops: Some(format!("{} {}", e.stops, e.renews)),
        ..waits(WaitingKind::Ends, e.name, says)
    })
}

// ── reading ─────────────────────────────────────────────────────────────────

/// The system that starts next against the one that runs, by what only a
/// restart changes. None where this is not NixOS.
fn owes_restart(root: &std::path::Path) -> Option<bool> {
    let mut owed = false;
    for part in ["kernel", "initrd", "kernel-modules"] {
        let of = |system: &str| fs::canonicalize(root.join(system).join(part)).ok();
        owed |= of("run/booted-system")? != of("nix/var/nix/profiles/system")?;
    }
    Some(owed)
}

fn plain(v: J) -> Value {
    serde_json::from_str(&stringify(Some(&v))).unwrap_or_default()
}

async fn changed() -> Option<usize> {
    let ask = crate::api::wire::ApiRequest::ApplyPreview;
    let raw = super::machines::call(ask).await.ok()?.ok()?;
    let preview = plain(reports::parse(raw.get())?);
    Some(preview["changed"].as_array()?.len())
}

async fn list(ctx: &Context) -> Result<WaitingList, OpError> {
    let own = Ownership::read(ctx).await;
    let at = now();
    let restart = tokio::task::spawn_blocking(|| owes_restart("/".as_ref()));
    let (restart, computers, pending, games, changed, dates, setup) = tokio::join!(
        restart,
        verdict::computers(ctx),
        mcp::with_queue(ctx),
        mcp::games(ctx),
        changed(),
        ends::list(ctx),
        catalog::unfinished(ctx),
    );
    let mut things = vec![];
    let mut unread = vec![];
    if restart.ok().flatten() == Some(true) {
        things.push(waits(
            WaitingKind::Restart,
            "Restart",
            "A new system starts with it",
        ));
    }
    match computers {
        Some(all) => {
            let asks = all.into_iter().filter(|c| c.state == "pending");
            things.extend(asks.map(|c| Waiting {
                id: Some(c.id),
                ..waits(WaitingKind::Computer, c.name, "Asks to join")
            }));
        }
        None => unread.push(WaitingKind::Computer),
    }
    match (pending, games) {
        (Ok(Ok((pending, _))), Ok(games)) => {
            things.extend(updates(behind(
                &plain(pending),
                &plain(games),
                own.as_ref(),
            )));
        }
        _ => unread.push(WaitingKind::Updates),
    }
    match changed {
        Some(n) => things.extend(changes(n)),
        None => unread.push(WaitingKind::Changes),
    }
    match dates {
        Ok(d) => things.extend(d.dates.into_iter().filter_map(|e| ending(e, at))),
        Err(_) => unread.push(WaitingKind::Ends),
    }
    match setup {
        Some(left) => things.extend(left.into_iter().map(|(id, name, step)| Waiting {
            owner: own.as_ref().and_then(|o| o.named(&format!("module:{id}"))),
            ..waits(WaitingKind::Setup, name, step)
        })),
        None => unread.push(WaitingKind::Setup),
    }
    Ok(WaitingList {
        checked_at: at,
        things,
        unread,
    })
}

pub(super) fn list_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        ignored(input);
        output(&list(ctx).await?)
    })
}

#[cfg(test)]
mod tests {
    use super::super::runs::tests::ownership;
    use super::*;
    use serde_json::json;

    #[test]
    fn updates_are_one_row_that_names_the_first() {
        let names = |n: usize| (1..=n).map(|i| format!("s{i}")).collect::<Vec<_>>();
        assert_eq!(updates(vec![]), None);
        for (n, says) in [
            (1, "s1"),
            (2, "s1 and s2"),
            (3, "s1, s2 and s3"),
            (6, "s1, s2 and 4 more"),
        ] {
            let row = updates(names(n)).unwrap();
            assert_eq!((row.says.as_str(), row.count), (says, Some(n as u32)));
        }
        // Two containers of one service move together.
        let twice = updates(vec!["Immich".into(), "Immich".into()]).unwrap();
        assert_eq!(twice.count, Some(1));
    }

    #[test]
    fn what_is_behind_is_read_from_every_list() {
        let pending = json!({"images": [{"container": "unheard-of", "updatable": true},
            {"container": "fixed", "updatable": false}],
            "engine": {"verdict": "current"}, "tools": [{"id": "claude-code", "name": "Claude Code"}]});
        let games = json!({"game": {"moves": [{}]}, "still": {"moves": []}});
        assert_eq!(
            behind(&pending, &games, Some(&ownership())),
            ["Claude Code", "game", "unheard-of"]
        );
        let ahead = json!({"engine": {"verdict": "unpinned"}, "tools": null});
        assert_eq!(behind(&ahead, &Value::Null, None), ["Daedalus"]);
    }

    #[test]
    fn a_key_waits_before_it_ends_and_what_renews_itself_only_when_late() {
        let key = |days: i64, by_itself| {
            let e = Ending {
                kind: ends::EndingKind::Key,
                name: "Key".into(),
                owner: None,
                ends: Ends::Known,
                ends_at: Some(days * DAY),
                by_itself: Some(by_itself),
                renews: "You do.".into(),
                stops: "All.".into(),
                note: None,
            };
            ending(e, 0).map(|w| w.says)
        };
        assert_eq!(key(61, false), None);
        assert_eq!(key(59, false).as_deref(), Some("Ends soon"));
        assert_eq!(key(-1, false).as_deref(), Some("It has ended"));
        assert_eq!(key(30, true), None);
        assert!(key(20, true).unwrap().contains("by itself"));
    }

    #[test]
    fn a_restart_is_owed_when_the_next_kernel_is_another() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("waiting-{}", std::process::id()));
        for system in ["run/booted-system", "nix/var/nix/profiles/system"] {
            fs::create_dir_all(root.join(system))?;
        }
        assert_eq!(owes_restart(&root), None);
        for part in ["kernel", "initrd", "kernel-modules", "other"] {
            fs::write(root.join(part), "")?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            for part in ["kernel", "initrd", "kernel-modules"] {
                symlink(root.join(part), root.join("run/booted-system").join(part))?;
            }
            let next = root.join("nix/var/nix/profiles/system");
            for part in ["initrd", "kernel-modules"] {
                symlink(root.join(part), next.join(part))?;
            }
            symlink(root.join("other"), next.join("kernel"))?;
            assert_eq!(owes_restart(&root), Some(true));
            fs::remove_file(next.join("kernel"))?;
            symlink(root.join("kernel"), next.join("kernel"))?;
            assert_eq!(owes_restart(&root), Some(false));
        }
        fs::remove_dir_all(root)
    }
}
