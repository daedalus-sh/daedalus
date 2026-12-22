//! The engine's module page data files (`nix/modules/<id>/page/
//! <category>.<tab>.data.ts`), each its slice of the tab as `load` writes it
//! while the controller fills the slice's input. None dials a call: every
//! value the call would give is its input's (`daily/inputs.rs`).
//!
//! A host module's data file is the host's own code: the controller cannot
//! run it, so a tab one runs on fails closed (`Failed`).
use super::super::integrations;
use super::super::operations::OpError;
use super::super::reports::J;
use super::{arr, b, empty_gap, n, o, pending_gap, s, Facts, Load, NULL};

/// The slices [`slice`] writes, as (module, category, tab).
/// An integration's page is read by its folder.
pub(super) const SLICES: [(&str, &str, &str); 12] = [
    ("calibre-web", "media", "calibre"),
    ("getbased", "health", "record"),
    ("home-assistant", "home", "house"),
    ("immich", "home", "photos"),
    ("n8n", "ai", "consumers"),
    ("nextcloud", "home", "files"),
    ("open-webui", "ai", "consumers"),
    ("seerr", "media", "wanted"),
    ("shelfmark", "media", "downloaders"),
    ("tv", "media", "downloaders"),
    ("tv", "media", "jellyfin"),
    ("tv", "media", "wanted"),
];

/// Whether [`slice`] answers for this page.
pub(super) fn written(module: &str, category: &str, tab: &str) -> bool {
    SLICES.contains(&(module, category, tab)) || integrations::page(module, category, tab).is_some()
}

pub(super) async fn slice(f: &Facts, module: &str, category: &str, tab: &str) -> Load {
    if let Some(read) = integrations::page(module, category, tab) {
        return super::gaming::answer(f, read).await;
    }
    Ok(match (module, category, tab) {
        ("calibre-web", "media", "calibre") => calibre(f),
        ("getbased", "health", "record") => record(f).await,
        ("home-assistant", "home", "house") => house(),
        ("immich", "home", "photos") => photos(),
        ("n8n", "ai", "consumers") => n8n(f).await,
        ("nextcloud", "home", "files") => files(),
        ("open-webui", "ai", "consumers") => open_webui(f).await,
        ("seerr", "media", "wanted") => seerr(),
        ("shelfmark", "media", "downloaders") => shelfmark(f),
        ("tv", "media", "downloaders") => downloaders(),
        ("tv", "media", "jellyfin") => jellyfin(),
        ("tv", "media", "wanted") => bazarr(),
        _ => return Err(OpError::Failed),
    })
}

/// nix/modules/calibre-web/page/media.calibre.page.tsx
fn calibre(f: &Facts) -> J {
    let version = f.image_tag_j("calibre-web");
    o(vec![
        ("metricsState", s("pending")),
        ("version", version.clone()),
        ("gap", pending_gap(version)),
        ("books", NULL),
        ("authors", NULL),
        ("series", NULL),
        ("categories", NULL),
        ("disk", o(vec![("usedBytes", NULL), ("freeBytes", NULL)])),
    ])
}

/// nix/modules/getbased/page/health.record.page.tsx
async fn record(f: &Facts) -> J {
    let relay_version = f.image_tag_j("getbased-relay");
    let rag_url = f.base("getbased-rag").await;
    let commits = |rev: Option<String>| match rev {
        None => o(vec![
            ("running", NULL),
            ("builtOn", NULL),
            ("behind", arr()),
            ("note", NULL),
        ]),
        Some(rev) => o(vec![
            ("running", s(&rev)),
            ("builtOn", NULL),
            ("behind", arr()),
            ("note", s(super::PENDING)),
        ]),
    };
    let build = commits(f.env("GETBASED_REV"));
    let relay_gap = pending_gap(relay_version.clone());
    let agents_build = commits(f.env("GETBASED_AGENTS_REV"));
    let relay = f.base("getbased-relay").await;
    let relay_url = match relay.strip_prefix("https:") {
        Some(rest) => format!("wss:{rest}"),
        None => relay,
    };
    o(vec![
        ("url", s(&f.base("getbased").await)),
        ("relayUrl", s(&relay_url)),
        ("build", build),
        (
            "relay",
            o(vec![("version", relay_version), ("gap", relay_gap)]),
        ),
        (
            "agents",
            o(vec![
                ("build", agents_build),
                (
                    "rag",
                    o(vec![
                        ("version", f.env_j("GETBASED_RAG_VERSION")),
                        ("url", s(&rag_url)),
                        ("health", NULL),
                    ]),
                ),
                (
                    "library",
                    o(vec![
                        ("version", f.env_j("GETBASED_DASHBOARD_VERSION")),
                        ("url", s(&f.base("getbased-library").await)),
                    ]),
                ),
                ("mcp", o(vec![("version", f.env_j("GETBASED_MCP_VERSION"))])),
            ]),
        ),
    ])
}

/// nix/modules/home-assistant/page/home.house.page.tsx
fn house() -> J {
    o(vec![
        ("version", NULL),
        ("gap", empty_gap()),
        ("reachable", b(false)),
        ("people", arr()),
        ("lightsOn", n(0.0)),
        ("lightsTotal", n(0.0)),
        ("switchesOn", n(0.0)),
        ("entities", n(0.0)),
        ("automations", o(vec![("total", n(0.0)), ("on", n(0.0))])),
        ("unavailable", n(0.0)),
        ("unavailableBy", arr()),
        ("domains", arr()),
        ("temperatures", arr()),
        (
            "place",
            o(vec![
                ("name", NULL),
                ("country", NULL),
                ("timeZone", NULL),
                ("state", NULL),
            ]),
        ),
        ("integrations", NULL),
    ])
}

/// nix/modules/immich/page/home.photos.page.tsx
fn photos() -> J {
    o(vec![
        ("metricsState", s("pending")),
        ("version", NULL),
        ("gap", empty_gap()),
        ("photos", NULL),
        ("videos", NULL),
        ("usageBytes", NULL),
        ("usagePhotos", NULL),
        ("usageVideos", NULL),
        ("users", arr()),
        ("disk", o(vec![("usedBytes", NULL), ("freeBytes", NULL)])),
    ])
}

/// `new Date(ms).toLocaleDateString('en-CA')`: the day in the box's zone.
pub(super) fn local_day(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}
pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0))
}

/// nix/modules/n8n/page/ai.consumers.data.ts
async fn n8n(f: &Facts) -> J {
    const DAYS: i64 = 14;
    let version = f.image_tag_j("n8n");
    let now = now_ms();
    let daily = (0..DAYS)
        .map(|i| {
            o(vec![
                ("date", s(&local_day(now - (DAYS - 1 - i) * 86_400_000))),
                ("runs", n(0.0)),
                ("failed", n(0.0)),
            ])
        })
        .collect();
    o(vec![(
        "n8n",
        o(vec![
            ("url", s(&f.base("n8n").await)),
            ("version", version.clone()),
            ("gap", pending_gap(version)),
            ("daily", J::Arr(daily)),
            (
                "window",
                o(vec![
                    ("days", n(DAYS as f64)),
                    ("runs", n(0.0)),
                    ("failed", n(0.0)),
                    ("running", n(0.0)),
                    ("medianMs", NULL),
                ]),
            ),
            ("flows", arr()),
            ("failures", arr()),
            ("partial", b(false)),
            ("archived", n(0.0)),
            ("note", NULL),
            ("nameNote", NULL),
        ]),
    )])
}

/// nix/modules/nextcloud/page/home.files.page.tsx
fn files() -> J {
    o(vec![
        ("version", NULL),
        ("gap", empty_gap()),
        ("freeBytes", NULL),
        ("numFiles", NULL),
        ("storages", NULL),
        ("users", o(vec![("total", NULL), ("disabled", NULL)])),
        (
            "shares",
            o(vec![
                ("total", NULL),
                ("link", NULL),
                ("linkNoPassword", NULL),
                ("user", NULL),
                ("group", NULL),
                ("mail", NULL),
            ]),
        ),
        (
            "active",
            o(vec![("m5", NULL), ("h1", NULL), ("d1", NULL), ("d7", NULL)]),
        ),
        (
            "db",
            o(vec![("type", NULL), ("version", NULL), ("sizeBytes", NULL)]),
        ),
        ("php", o(vec![("version", NULL), ("opcacheHitRate", NULL)])),
        ("cache", NULL),
    ])
}

/// nix/modules/open-webui/page/ai.consumers.page.tsx
async fn open_webui(f: &Facts) -> J {
    o(vec![(
        "openWebui",
        o(vec![
            ("url", s(&f.base("open-webui").await)),
            ("version", NULL),
            ("gap", empty_gap()),
            ("freshness", f.freshness("open-webui")),
            ("selfLatest", NULL),
            ("generating", NULL),
            ("reach", arr()),
            (
                "counts",
                o(vec![
                    ("models", n(0.0)),
                    ("tools", n(0.0)),
                    ("knowledge", n(0.0)),
                ]),
            ),
            ("note", NULL),
        ]),
    )])
}

/// nix/modules/seerr/page/media.wanted.page.tsx
fn seerr() -> J {
    o(vec![(
        "seerr",
        o(vec![
            ("version", NULL),
            ("gap", empty_gap()),
            ("selfBehind", NULL),
            (
                "counts",
                o(vec![
                    ("total", NULL),
                    ("pending", NULL),
                    ("approved", NULL),
                    ("processing", NULL),
                    ("available", NULL),
                    ("declined", NULL),
                ]),
            ),
            ("requests", arr()),
            ("people", arr()),
        ]),
    )])
}

/// nix/modules/shelfmark/page/media.downloaders.page.tsx
fn shelfmark(f: &Facts) -> J {
    let running = f.image_version("shelfmark");
    let installed = super::field(&running, "version").cloned().unwrap_or(NULL);
    o(vec![
        ("available", o(vec![("shelfmark", b(true))])),
        (
            "shelfmark",
            o(vec![
                ("running", running),
                ("gap", pending_gap(installed)),
                ("jobs", arr()),
                ("counts", NULL),
            ]),
        ),
    ])
}

/// nix/modules/tv/page/media.downloaders.page.tsx
fn downloaders() -> J {
    o(vec![
        ("available", o(vec![("qbt", b(true)), ("nzb", b(true))])),
        (
            "qbt",
            o(vec![
                ("version", NULL),
                ("gap", empty_gap()),
                ("reachable", b(false)),
                ("down", NULL),
                ("up", NULL),
                ("sessionDown", NULL),
                ("sessionUp", NULL),
                ("connection", NULL),
                ("freeBytes", NULL),
                ("transfers", arr()),
                (
                    "counts",
                    o(vec![
                        ("leeching", n(0.0)),
                        ("seeding", n(0.0)),
                        ("stalled", n(0.0)),
                        ("errored", n(0.0)),
                    ]),
                ),
            ]),
        ),
        (
            "nzb",
            o(vec![
                ("version", NULL),
                ("gap", empty_gap()),
                ("rate", NULL),
                ("remainingBytes", NULL),
                ("downloadedBytes", NULL),
                ("monthBytes", NULL),
                ("dayBytes", NULL),
                ("paused", b(false)),
                ("standby", b(false)),
                ("uptimeSeconds", NULL),
                ("downloadSeconds", NULL),
                ("freeBytes", NULL),
                ("servers", arr()),
                ("groups", arr()),
            ]),
        ),
    ])
}

/// nix/modules/tv/page/media.jellyfin.page.tsx
fn jellyfin() -> J {
    o(vec![
        ("metricsState", s("pending")),
        ("version", NULL),
        ("gap", empty_gap()),
        ("serverName", NULL),
        ("pendingRestart", b(false)),
        ("playing", arr()),
        (
            "counts",
            o(vec![("movies", NULL), ("series", NULL), ("episodes", NULL)]),
        ),
        (
            "library",
            o(vec![
                ("usedBytes", NULL),
                ("freeBytes", NULL),
                ("growth", arr()),
            ]),
        ),
        ("people", arr()),
    ])
}

/// nix/modules/tv/page/media.wanted.page.tsx
fn bazarr() -> J {
    o(vec![(
        "bazarr",
        o(vec![
            ("version", NULL),
            ("gap", empty_gap()),
            ("wanted", o(vec![("episodes", NULL), ("movies", NULL)])),
            ("linked", o(vec![("sonarr", NULL), ("radarr", NULL)])),
            ("providers", arr()),
            ("subgen", NULL),
        ]),
    )])
}
