//! Media (app/src/modules/media/data/): jellyfin and calibre are their
//! modules' pages alone; the rest are the category's, each a skeleton the
//! controller's inputs fill (`media.<tab>.*`).
use super::super::operations::OpError;
use super::super::reports::J;
use super::{arr, b, empty_gap, field, n, o, pending_gap, s, Facts, Load, NULL};

/// `CLEANUP_DAYS` (shared.ts).
const CLEANUP_DAYS: f64 = 7.0;

pub(super) async fn load(f: &Facts, tab: &str) -> Load {
    match tab {
        // `loadRyot`.
        "ryot" => {
            let version = f.env_j("RYOT_VERSION");
            Ok(o(vec![
                ("version", version.clone()),
                ("gap", pending_gap(version)),
            ]))
        }
        "wanted" => Ok(o(vec![
            ("sonarr", arr_data("sonarr")),
            ("radarr", arr_data("radarr")),
            ("recyclarr", recyclarr(f)),
        ])),
        // `loadProwlarr`.
        "indexer" => Ok(o(vec![
            ("version", NULL),
            ("gap", pending_gap(NULL)),
            ("health", arr()),
            ("counts", o(vec![("enabled", NULL), ("disabled", NULL)])),
            ("indexers", arr()),
        ])),
        "downloaders" => downloads(f).await,
        "cleanup" => Ok(cleanup(f)),
        _ => Err(OpError::Failed),
    }
}

/// `loadArr(app)`.
fn arr_data(app: &str) -> J {
    o(vec![
        ("app", s(app)),
        ("version", NULL),
        ("gap", pending_gap(NULL)),
        ("health", arr()),
        (
            "counts",
            o(vec![
                ("library", NULL),
                ("monitored", NULL),
                ("wanted", NULL),
                ("queued", NULL),
                ("sizeBytes", NULL),
            ]),
        ),
        ("queue", arr()),
        ("upcoming", arr()),
        ("history", arr()),
        ("disk", arr()),
    ])
}

/// `loadRecyclarr`.
fn recyclarr(f: &Facts) -> J {
    let running = f.image_version("recyclarr");
    let installed = field(&running, "version").cloned().unwrap_or(NULL);
    o(vec![
        ("running", running),
        ("gap", pending_gap(installed)),
        ("logState", s("pending")),
        ("lastRun", NULL),
        ("errors", NULL),
        ("synced", arr()),
        ("days", n(CLEANUP_DAYS)),
    ])
}

/// `loadDownloads` (downloaders.ts): metube's switch, its pin, and the one
/// VPN exit the tab's containers ride (the private `metricsJob` and
/// `vpnExit` the controller's fills join on and strip).
async fn downloads(f: &Facts) -> Load {
    const NIX: &[&str] = &["tv", "metube", "shelfmark", "downloads"];
    let metube = f.on("metube");
    let tunnel = f.tab_tunnel(NIX).await?;
    let version = if metube {
        f.image_tag_j("metube")
    } else {
        NULL
    };
    let gap = if metube {
        pending_gap(version.clone())
    } else {
        empty_gap()
    };
    Ok(o(vec![
        ("available", o(vec![("metube", b(metube))])),
        (
            "metube",
            o(vec![
                ("version", version),
                ("gap", gap),
                ("queued", NULL),
                ("pending", NULL),
                ("done", n(0.0)),
                ("recent", arr()),
            ]),
        ),
        ("metricsState", s("pending")),
        ("metricsJob", tunnel.as_ref().map_or(NULL, |t| s(&t.job))),
        (
            "vpnExit",
            tunnel.as_ref().map_or(NULL, |t| {
                o(vec![
                    ("container", s(&t.container)),
                    ("portForwarding", b(t.port_forwarding)),
                ])
            }),
        ),
        (
            "vpn",
            o(vec![("up", NULL), ("country", NULL), ("port", NULL)]),
        ),
    ]))
}

/// `loadCleanup`.
fn cleanup(f: &Facts) -> J {
    let cleanuparr = f.image_tag_j("cleanuparr");
    let janitorr = f.image_version("janitorr");
    let freshness = f.freshness("janitorr");
    let installed = field(&janitorr, "version").cloned().unwrap_or(NULL);
    o(vec![
        ("logState", s("pending")),
        (
            "cleanuparr",
            o(vec![
                ("version", cleanuparr.clone()),
                ("gap", pending_gap(cleanuparr)),
                ("removed", NULL),
                ("blocked", NULL),
                ("searches", NULL),
            ]),
        ),
        (
            "janitorr",
            o(vec![
                ("running", janitorr),
                ("gap", pending_gap(installed)),
                ("freshness", freshness),
                ("wouldDelete", NULL),
                ("schedules", arr()),
            ]),
        ),
        ("days", n(CLEANUP_DAYS)),
    ])
}
