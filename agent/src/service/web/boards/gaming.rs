//! Gaming (ui/src/modules/gaming/data/): the servers' logs, metrics and
//! release feeds are the controller's inputs; Node writes the skeletons,
//! the pins nix hands it, the address players dial (`wanHost`), the
//! Minecraft roster (as committed and as the next Apply writes it), the
//! update statuses and rows the Updates board reads too, and the League and
//! Age of Empires reads the controller already answers (`league.now`,
//! `league.history`, `aoe.now`, `aoe.history`).
use super::super::operations::{Handler, OpError};
use super::super::reports;
use super::{arr, b, field, n, o, opt, s, Facts, Load, J, NULL};
use serde_json::Value;

pub(super) async fn load(f: &Facts, tab: &str) -> Load {
    match tab {
        "factorio" => factorio(f).await,
        "minecraft" => minecraft(f).await,
        "league" => {
            games(
                f,
                super::super::frames::league_now_entry,
                super::super::machines::league_history_entry,
            )
            .await
        }
        "aoe" => {
            games(
                f,
                super::super::integrations::operation("aoe.now").ok_or(OpError::Failed)?,
                super::super::integrations::operation("aoe.history").ok_or(OpError::Failed)?,
            )
            .await
        }
        _ => Err(OpError::Failed),
    }
}

/// A read the controller serves on its own, as the J it answered.
pub(super) async fn answer(f: &Facts, handler: Handler) -> Load {
    let raw = handler(&f.ctx, Value::Null).await?;
    reports::parse(raw.get()).ok_or(OpError::Failed)
}

/// `wanHost()`: the site export's, `''` while it is missing.
async fn wan_host(f: &Facts) -> String {
    f.site()
        .await
        .and_then(|v| v.get("wanHost").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default()
}

/// `loadFactorio`.
async fn factorio(f: &Facts) -> Load {
    const PORT: f64 = 34197.0;
    let status = answer(f, super::super::mcp::browser::version_status_entry).await?;
    Ok(o(vec![
        ("logState", s("pending")),
        ("metricsState", s("pending")),
        (
            "factorio",
            o(vec![
                ("installed", f.env_j("FACTORIO_VERSION")),
                ("stable", NULL),
                ("behind", arr()),
                ("connect", s(&format!("{}:34197", wan_host(f).await))),
                ("port", n(PORT)),
                ("adminUrl", s(&f.base("factorio-admin").await)),
            ]),
        ),
        (
            "live",
            o(vec![("containerUp", NULL), ("game", NULL), ("since", NULL)]),
        ),
        ("events", arr()),
        ("news", arr()),
        ("changelog", arr()),
        ("options", arr()),
        ("versionStatus", status),
    ]))
}

/// `NO_UPDATE` (gaming/data/minecraft-update.ts).
fn no_update() -> J {
    o(vec![
        ("mojangAhead", b(false)),
        (
            "paperForLatest",
            o(vec![("stable", NULL), ("newest", NULL)]),
        ),
        ("options", arr()),
        ("notes", arr()),
        (
            "commits",
            o(vec![
                ("running", NULL),
                ("builtOn", NULL),
                ("behind", arr()),
                ("note", NULL),
            ]),
        ),
    ])
}

/// `loadMinecraft`.
async fn minecraft(f: &Facts) -> Load {
    let version = f.env("MINECRAFT_VERSION");
    let build = f.env("MINECRAFT_PAPER_BUILD");
    // `unreachedBuilds`.
    let note = if version.is_some() && build.is_some() {
        s("Could not reach the PaperMC build API.")
    } else {
        NULL
    };
    let builds = o(vec![
        ("running", opt(build.as_deref())),
        ("builtOn", NULL),
        ("behind", arr()),
        ("note", note),
    ]);
    let roster = minecraft_roster().await?;
    let version_status = answer(f, super::super::mcp::browser::version_status_entry).await?;
    let images = super::updates::rows(f, Some(&["minecraft", "minecraft-monitor"]))?;
    let image_status = answer(f, super::super::mcp::browser::image_status_entry).await?;
    Ok(o(vec![
        ("logState", s("pending")),
        ("metricsState", s("pending")),
        (
            "minecraft",
            o(vec![
                ("version", opt(version.as_deref())),
                ("build", opt(build.as_deref())),
                ("reported", NULL),
                ("latestVersion", NULL),
                ("healthy", NULL),
                ("players", NULL),
                ("maxPlayers", NULL),
                ("ping", NULL),
                ("online", arr()),
                ("connect", s(&format!("{}:25565", wan_host(f).await))),
            ]),
        ),
        ("builds", builds),
        ("events", arr()),
        ("roster", roster),
        ("update", no_update()),
        ("versionStatus", version_status),
        ("images", images),
        ("imageStatus", image_status),
    ]))
}

/// `minecraftRoster`: the desired players (`applied` or `adding`), then the
/// committed ones leaving (`removing`), by lowercased name.
async fn minecraft_roster() -> Load {
    let (committed, desired) = super::super::site::roster("modules.players", "minecraft").await?;
    let uuid = |p: &Value| {
        p.get("uuid")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let op = |p: &Value| p.get("op").cloned().unwrap_or(Value::Null);
    let mut rows: Vec<(&Value, &str, bool)> = Vec::new();
    for p in &desired {
        let was = committed.iter().find(|c| uuid(c) == uuid(p));
        rows.push((
            p,
            if was.is_some() { "applied" } else { "adding" },
            was.is_some_and(|c| op(c) != op(p)),
        ));
    }
    for p in &committed {
        if !desired.iter().any(|d| uuid(d) == uuid(p)) {
            rows.push((p, "removing", false));
        }
    }
    let name = |p: &Value| {
        p.get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    rows.sort_by(|a, b| {
        daedalus_deploy::offbox::locale_compare(
            &name(a.0).to_lowercase(),
            &name(b.0).to_lowercase(),
        )
    });
    let json = |v: Option<&Value>| {
        v.and_then(|v| reports::parse(&v.to_string()))
            .unwrap_or(NULL)
    };
    Ok(J::Arr(
        rows.into_iter()
            .map(|(p, state, op_pending)| {
                o(vec![
                    ("name", json(p.get("name"))),
                    ("uuid", json(p.get("uuid"))),
                    ("op", json(p.get("op"))),
                    ("state", s(state)),
                    ("opPending", b(op_pending)),
                    ("renamed", NULL),
                    ("model", NULL),
                    ("cape", b(false)),
                    ("head", NULL),
                    ("lastSeen", NULL),
                ])
            })
            .collect(),
    ))
}

/// `loadLeague` / `loadAoe`: `{ live, games, storage }`.
async fn games(f: &Facts, now: Handler, history: Handler) -> Load {
    let live = answer(f, now).await?;
    let read = answer(f, history).await?;
    let take = |k: &str| field(&read, k).cloned().ok_or(OpError::Failed);
    Ok(o(vec![
        ("live", live),
        ("games", take("games")?),
        ("storage", take("storage")?),
    ]))
}
