//! The release feeds a module tab shows beside its services (wave 6.2.3):
//! each service's `versionGap`, and for an image that follows a branch its
//! `commitsSince`, asked of the feed reader (`DAEDALUS_FEED_SOCKET`) by the
//! binding its module's `feeds.json` names. A tab drawn by a module outside
//! the catalog names its own binding and upstream in its data (`Named`,
//! `CommitsOf`), from its module.json `updates.releases`: the engine names no
//! stack of the box.
//!
//! The app still reads what runs (an image pin, a reported version) and,
//! while the controller names the input,
//! leaves each gap pending with that version in it
//! (`app/src/lib/dashboard/feed-gap.ts`). A fill reads the version back out
//! of the gap the app left (its `installed`, or a commit gap's `running`)
//! and writes the reader's answer over the whole gap. A gap the app left
//! empty (the service is switched off, or nothing runs) stays empty.
//!
//! Two read a startup banner first, through the log reader
//! (`loki::banner`), where the app read it from Loki: gluetun's build commit
//! and SearXNG's version. Lemonade's update dot on AI › Providers is one per
//! machine, at the version its row shows.
//!
//! One is not a tab: the native app's Claude view (`api.claude.feeds`,
//! `daily/views.rs`), the same gap as System › Claude's, once per machine.
use super::read_fixed;
use super::{feeds, put, without_partial, Path, Result, Spec, Value};
use anyhow::Context;
use daedalus_queries::{
    loki::banner::{Input, LIMIT},
    release::wire::{ManualQuery, NotesQuery, Request, VendorQuery},
    Daily,
};

/// What one gap is read from.
pub(super) enum Read {
    /// `versionGap` of the binding, at the version the gap's `installed`
    /// names.
    Gap(&'static str),
    /// `versionGap` of the binding, at the version the string at the second
    /// pointer names: a gap whose `installed` is the release's own name for
    /// it, not what runs (Hermes Agent's `byName`).
    GapOf(&'static str, &'static str),
    /// `versionGap` of the binding the string at the pointer names (a box
    /// module's own, from its module.json), at the version the gap's
    /// `installed` names.
    Named(&'static str),
    /// `commitsSince(repo, sha, branch)` of the upstream and branch the
    /// strings at the two pointers name, at the commit the gap's `running`
    /// names: a registered upstream that follows a branch.
    CommitsOf(&'static str, &'static str),
    /// `commitsSince(repo, sha, branch)` of a fixed upstream and branch (a
    /// catalog module's own, registered with that branch), at the commit the
    /// gap's `running` names: an app pinned by commit.
    Commits(&'static str, &'static str),
}

pub(super) struct Item {
    read: Read,
    /// Where the gap is in the tab, as a JSON pointer.
    at: &'static str,
}

/// One input: its spec, whose fields are its gaps' pointers.
macro_rules! input {
    ($name:ident, $id:literal, $module:literal, $tab:literal, $tag:literal,
     [$($kind:ident($($arg:literal),+) at $at:literal),+ $(,)?]) => {
        pub(super) const $name: Spec = Spec {
            id: $id,
            module: $module,
            tab: $tab,
            tag: $tag,
            fields: &[$($at),+],
            source: "feed",
            moves: &[],
            fill: |data, path| {
                Box::pin(fill(data, path, &[$(Item { read: Read::$kind($($arg),+), at: $at }),+]))
            },
        };
    };
}

input!(MATRIX, "communications.matrix.feeds", "communications", "matrix", "MATRIX_FEEDS", [
    Gap("matrix-synapse") at "/synapse/gap",
    Gap("mautrix-whatsapp") at "/whatsapp/gap",
    Gap("mautrix-linkedin") at "/linkedin/gap",
]);
input!(PROTON, "communications.proton.feeds", "communications", "proton", "PROTON_FEEDS", [
    Gap("proton-bridge") at "/gap",
]);
input!(WIREGUARD, "network.wireguard.feeds", "network", "wireguard", "INBOUND_FEEDS", [
    Gap("wg-easy") at "/wireguard/gap",
    Gap("ddclient") at "/ddns/gap",
]);
input!(OUTBOUND, "network.outbound.feeds", "network", "outbound", "OUTBOUND_FEEDS", [
    Gap("gluetun-exporter") at "/exporter",
]);
input!(INTERCEPT, "network.intercept.feeds", "network", "intercept", "INTERCEPT_FEEDS", [
    Gap("intercept") at "/gap",
]);
input!(DNS, "network.dns.feeds", "network", "dns", "DNS_FEEDS", [
    Gap("pihole-ftl") at "/resolver/gap",
]);
input!(RYOT, "media.ryot.feeds", "media", "ryot", "RYOT_FEEDS", [
    Gap("ryot") at "/gap",
    Named("/mcp/feed") at "/mcp/gap",
]);
input!(INDEXER, "media.indexer.feeds", "media", "indexer", "INDEXER_FEEDS", [
    Gap("prowlarr") at "/gap",
]);
input!(CLEANUP, "media.cleanup.feeds", "media", "cleanup", "CLEANUP_FEEDS", [
    Gap("cleanuparr") at "/cleanuparr/gap",
    Gap("janitorr") at "/janitorr/gap",
]);
input!(WANTED, "media.wanted.feeds", "media", "wanted", "WANTED_FEEDS", [
    Gap("sonarr") at "/sonarr/gap",
    Gap("radarr") at "/radarr/gap",
    Gap("recyclarr") at "/recyclarr/gap",
    Named("/seerrMcp/feed") at "/seerrMcp/gap",
]);
input!(DOWNLOADERS, "media.downloaders.feeds", "media", "downloaders", "DOWNLOADERS_FEEDS", [
    Gap("metube") at "/metube/gap",
    Gap("shelfmark") at "/shelfmark/gap",
    Named("/shelfmarkMcp/feed") at "/shelfmarkMcp/gap",
]);
input!(CALIBRE, "media.calibre.feeds", "media", "calibre", "CALIBRE_FEEDS", [
    Gap("calibre-web") at "/gap",
    Named("/calibreMcp/feed") at "/calibreMcp/gap",
]);
input!(RECORD, "health.record.feeds", "health", "record", "RECORD_FEEDS", [
    Commits("elkimek/get-based", "main") at "/build",
    Gap("getbased-relay") at "/relay/gap",
    Commits("elkimek/getbased-agents", "main") at "/agents/build",
]);
input!(CONSUMERS, "ai.consumers.feeds", "ai", "consumers", "CONSUMERS_FEEDS", [
    Gap("n8n") at "/n8n/gap",
]);
input!(FINANCE, "home.finance.feeds", "home", "finance", "FINANCE_FEEDS", [
    Named("/feed") at "/gap",
]);
input!(SIGNIN, "home.signin.feeds", "home", "signin", "SIGNIN_FEEDS", [
    Gap("pocket-id") at "/gap",
]);
input!(NUTRITION, "health.nutrition.feeds", "health", "nutrition", "NUTRITION_FEEDS", [
    Named("/feed") at "/gap",
    Gap("supergateway") at "/supergateway/gap",
]);
input!(TRAINING, "health.training.feeds", "health", "training", "TRAINING_FEEDS", [
    Named("/feed") at "/gap",
]);
input!(PANTRY, "health.pantry.feeds", "health", "pantry", "PANTRY_FEEDS", [
    Gap("mcp-grocy") at "/mcp/gap",
]);
input!(GATEWAY, "ai.gateway.feeds", "ai", "gateway", "GATEWAY_FEEDS", [
    CommitsOf("/connector/repo", "/connector/branch") at "/connector/build",
]);
input!(HERMES, "ai.hermes-agent.feeds", "ai", "hermes-agent", "HERMES_FEEDS", [
    GapOf("hermes-agent", "/running/version") at "/gap",
]);
input!(CLAUDE, "system.claude.feeds", "system", "claude", "CLAUDE_FEEDS", [
    Gap("claude-code") at "/gap",
]);
input!(SHOTTER, "system.shotter.feeds", "system", "shotter", "SHOTTER_FEEDS", [
    Gap("playwright") at "/shotterGap",
]);
input!(T3CODE, "system.t3code.feeds", "system", "t3code", "T3CODE_FEEDS", [
    Gap("t3code") at "/gap",
]);

pub(in crate::service::web::daily) const SPECS: &[Spec] = &[
    MATRIX,
    PROTON,
    WIREGUARD,
    OUTBOUND,
    INTERCEPT,
    DNS,
    RYOT,
    INDEXER,
    CLEANUP,
    WANTED,
    DOWNLOADERS,
    CALIBRE,
    RECORD,
    CONSUMERS,
    FINANCE,
    SIGNIN,
    NUTRITION,
    TRAINING,
    PANTRY,
    GATEWAY,
    HERMES,
    CLAUDE,
    SHOTTER,
    T3CODE,
    PROVIDERS,
    GLUETUN,
    SEARXNG,
    API_CLAUDE,
    MINECRAFT_PROFILES,
    BOARD,
];

/// System › Motherboard (`loadBoard`): the maker's BIOS releases for the board
/// the host snapshot names (`boardReleases`), read as `machine.report` reads a
/// node's (`nodes/system.rs`): MSI's list through the feed reader, Gigabyte's
/// from the page the box's browser read. The app leaves `releases` as a board
/// with no maker gives, and the board's own fields beside it.
pub(super) const BOARD: Spec = Spec {
    id: "system.board.feeds",
    module: "system",
    tab: "board",
    tag: "BOARD_FEEDS",
    fields: &["/releases"],
    source: "feed",
    // When each side last read MSI's list, each through its own 12-hour
    // cache (`LIST_CACHE`, the feed reader's `BOARD_TTL`): `machine.report`
    // masks the same field (web/nodes.rs). A day covers one side refilling a
    // full TTL after the other.
    moves: &[("/releases/checkedAt", 24.0 * 3600.0)],
    fill: |data, path| Box::pin(board(data, path)),
};

async fn board(data: &mut Value, socket: &Path) -> Result<()> {
    let text = |at: &str| data.pointer(at).and_then(Value::as_str).map(str::to_owned);
    let releases = crate::service::web::nodes::system::box_board(
        socket,
        text("/vendor"),
        text("/model"),
        text("/bios/version"),
        text("/bios/date"),
    )
    .await
    .context("feed unavailable")?;
    put(data, "/releases", releases);
    Ok(())
}

/// Gaming › Minecraft: each roster row's profile from Mojang's session server
/// and crafthead (`profileOf`). The app leaves every row as a `null` profile
/// gives. It fills before the log history (`inputs::BEFORE_ROUTES`), which
/// finds a renamed account's last join by `renamed`.
pub(super) const MINECRAFT_PROFILES: Spec = Spec {
    id: "gaming.minecraft.profiles",
    module: "gaming",
    tab: "minecraft",
    tag: "MINECRAFT_PROFILES",
    fields: &["/roster"],
    source: "feed",
    moves: &[],
    fill: |data, path| Box::pin(super::vendors::profiles(data, path)),
};
/// AI › Providers: each Lemonade machine's update (`lemonadeUpdate`), its
/// newest release and how many it runs behind. The app leaves an object
/// (`{latest: null, behind: 0}`) where it would have asked, so only those
/// machines are asked for, each at the version its row shows.
pub(super) const PROVIDERS: Spec = Spec {
    id: "ai.providers.feeds",
    module: "ai",
    tab: "providers",
    tag: "PROVIDERS_FEEDS",
    fields: &["/machines"],
    source: "feed",
    moves: &[],
    fill: |data, path| Box::pin(providers(data, path)),
};
/// The native app's Claude view (`/api/v1/claude`, `daily/views.rs`): each
/// machine's Claude Code update (`claudeGap`), at the version its row shows.
/// The app leaves every `update` at `null`, what its own failed read gives.
pub(super) const API_CLAUDE: Spec = Spec {
    id: "api.claude.feeds",
    module: "api",
    tab: "claude",
    tag: "API_CLAUDE_FEEDS",
    fields: &["/machines"],
    source: "feed",
    moves: &[],
    fill: |data, path| Box::pin(claude_view(data, path)),
};
/// Network › Outbound: gluetun's build commit from its startup banner
/// (Loki, `loki::banner`), then master since it.
pub(super) const GLUETUN: Spec = Spec {
    id: "network.outbound.gluetun.loki",
    module: "network",
    tab: "outbound",
    tag: "GLUETUN_BANNER",
    fields: &["/gluetun"],
    source: "metrics+feed",
    moves: &[],
    fill: |data, path| Box::pin(gluetun(data, path)),
};
/// AI › Gateway: SearXNG's version from its startup banner, and master since
/// the commit the version names (`loadNeighbours`, neighbour 0).
pub(super) const SEARXNG: Spec = Spec {
    id: "ai.gateway.searxng.loki",
    module: "ai",
    tab: "gateway",
    tag: "SEARXNG_BANNER",
    fields: &["/neighbours/0/version", "/neighbours/0/build"],
    source: "metrics+feed",
    moves: &[],
    fill: |data, path| Box::pin(searxng(data, path)),
};

async fn providers(data: &mut Value, socket: &Path) -> Result<()> {
    let Some(machines) = data.get_mut("machines").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    for machine in machines {
        if machine["kind"] != "lemonade" || !machine["update"].is_object() {
            continue;
        }
        let installed = machine["version"].as_str().map(str::to_owned);
        let request = Request::Vendor(VendorQuery::Lemonade { installed });
        let gap: Value = feeds::ask(socket, &request)
            .await
            .context("feed unavailable")?;
        let behind = gap["behind"].as_array().context("not a release gap")?.len();
        machine["update"] = serde_json::json!({"latest": gap["latest"], "behind": behind});
    }
    Ok(())
}

/// `claudeGap`: the gap at the server's version (else the CLI's), as
/// `{installed, latest, behind}`, or `null` when no release is known.
async fn claude_view(data: &mut Value, socket: &Path) -> Result<()> {
    let Some(machines) = data.get_mut("machines").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    for machine in machines {
        let server = &machine["server"];
        let installed = server["version"]
            .as_str()
            .or(server["cliVersion"].as_str())
            .map(str::to_owned);
        let gap = super::gap(socket, "claude-code", installed).await?;
        machine["update"] = if gap["latest"].is_null() {
            Value::Null
        } else {
            let behind = gap["behind"].as_array().context("not a release gap")?.len();
            serde_json::json!({"installed": gap["installed"], "latest": gap["latest"], "behind": behind})
        };
    }
    Ok(())
}

/// The newest banner's token through the metrics reader at `socket`, or
/// `None` when there is none in thirty days.
async fn banner(socket: &Path, input: Input) -> Result<Option<String>> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let q = input.query(Daily::now(now).context("clock out of range")?);
    let body = read_fixed(socket.to_owned(), q.encode(), LIMIT).await?;
    q.parse(&body).context("invalid banner reply")
}

fn feed_socket() -> Result<std::path::PathBuf> {
    Ok(std::env::var_os("DAEDALUS_FEED_SOCKET")
        .context("no feed reader")?
        .into())
}

/// `gluetunBuild`: no declared exit is no build; else the banner's commit
/// and the commits since it (`EMPTY_COMMITS` without one).
async fn gluetun(data: &mut Value, socket: &Path) -> Result<()> {
    if data["tunnels"].as_array().is_none_or(Vec::is_empty) {
        return Ok(());
    }
    let build = match banner(socket, Input::Gluetun).await? {
        None => empty_commits(),
        Some(sha) => commits(&feed_socket()?, "passteque/gluetun", "master", &sha).await?,
    };
    data["gluetun"] = build;
    Ok(())
}

/// `SearXNG 2026.7.30-afdfd8161`: the version, and the commit after its `-`.
async fn searxng(data: &mut Value, socket: &Path) -> Result<()> {
    let Some(neighbour) = data.pointer("/neighbours/0") else {
        return Ok(());
    };
    if neighbour["container"] != "searxng" {
        return Ok(());
    }
    let version = banner(socket, Input::Searxng).await?;
    let sha = version.as_deref().and_then(|v| v.split('-').nth(1));
    let build = match sha {
        None | Some("") => empty_commits(),
        Some(sha) => commits(&feed_socket()?, "searxng/searxng", "master", sha).await?,
    };
    put(data, "/neighbours/0/version", serde_json::json!(version));
    put(data, "/neighbours/0/build", build);
    Ok(())
}

fn empty_commits() -> Value {
    serde_json::json!({"running": null, "builtOn": null, "behind": [], "note": null})
}

/// Every gap of `items` the app left, from the feed reader at `socket`.
async fn fill(data: &mut Value, socket: &Path, items: &[Item]) -> Result<()> {
    for item in items {
        let Some(left) = data.pointer(item.at).filter(|v| v.is_object()) else {
            continue;
        };
        let value = match item.read {
            Read::Gap(binding) => {
                if is_empty_gap(left) {
                    continue;
                }
                let running = left["installed"].as_str().map(str::to_owned);
                super::gap(socket, binding, running).await?
            }
            Read::GapOf(binding, running) => {
                if is_empty_gap(left) {
                    continue;
                }
                let running = data.pointer(running).and_then(Value::as_str);
                super::gap(socket, binding, running.map(str::to_owned)).await?
            }
            Read::Named(binding) => {
                if is_empty_gap(left) {
                    continue;
                }
                let running = left["installed"].as_str().map(str::to_owned);
                let binding = data
                    .pointer(binding)
                    .and_then(Value::as_str)
                    .context("a gap without its binding")?;
                super::gap(socket, binding, running).await?
            }
            Read::CommitsOf(repo, branch) => {
                if is_empty_commits(left) {
                    continue;
                }
                let sha = left["running"]
                    .as_str()
                    .context("a commit gap without its commit")?;
                let text = |at: &str| data.pointer(at).and_then(Value::as_str);
                let (Some(repo), Some(branch)) = (text(repo), text(branch)) else {
                    anyhow::bail!("a commit gap without its upstream");
                };
                commits(socket, repo, branch, sha).await?
            }
            Read::Commits(repo, branch) => {
                if is_empty_commits(left) {
                    continue;
                }
                let sha = left["running"]
                    .as_str()
                    .context("a commit gap without its commit")?;
                commits(socket, repo, branch, sha).await?
            }
        };
        put(data, item.at, value);
    }
    Ok(())
}

/// `EMPTY_GAP` (`lib/dashboard/github.ts`): what the app gives a service it
/// does not read.
fn is_empty_gap(gap: &Value) -> bool {
    *gap == serde_json::json!({
        "installed": null, "latest": null, "behind": [], "releases": [], "note": null
    })
}

/// `EMPTY_COMMITS`: no commit to count from.
fn is_empty_commits(gap: &Value) -> bool {
    *gap == empty_commits()
}

/// `commitsSince(repo, sha, branch)`: the reader's notes for that upstream
/// (registered in the catalog with that branch), whose `build` it is.
async fn commits(socket: &Path, repo: &str, branch: &str, sha: &str) -> Result<Value> {
    let request = Request::Notes(NotesQuery {
        container: repo.into(),
        version: None,
        revision: None,
        manual: Some(ManualQuery {
            upstream: Some(repo.into()),
            branch: Some(branch.into()),
            containers: vec![],
            version: sha.into(),
        }),
    });
    let mut notes: Value = feeds::ask(socket, &request)
        .await
        .context("feed unavailable")?;
    let build = notes
        .get_mut("build")
        .map(Value::take)
        .filter(|b| b.is_object())
        .context("no commits for that upstream")?;
    Ok(without_partial(build))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_gaps_are_node_s() {
        assert!(is_empty_gap(&json!({
            "installed": null, "latest": null, "behind": [], "releases": [], "note": null
        })));
        // The pending gap the app leaves at `rust` carries what runs.
        assert!(!is_empty_gap(&json!({
            "installed": "1.2", "latest": null, "behind": [], "releases": [],
            "note": "the release feed did not answer"
        })));
        assert!(is_empty_commits(
            &json!({"running": null, "builtOn": null, "behind": [], "note": null})
        ));
        assert!(!is_empty_commits(
            &json!({"running": "abc1234", "builtOn": null, "behind": [], "note": null})
        ));
    }

    #[tokio::test]
    async fn left_and_empty_gaps_are_not_asked() {
        // Nothing to ask: every gap is empty or absent, so no socket is
        // touched and the tab is unchanged.
        let mut data = json!({
            "tab": "wanted",
            "sonarr": {"gap": {"installed": null, "latest": null, "behind": [], "releases": [], "note": null}},
            "radarr": null,
        });
        let before = data.clone();
        (WANTED.fill)(&mut data, Path::new("/nonexistent"))
            .await
            .unwrap();
        assert_eq!(data, before);
        let mut data = json!({
            "tab": "outbound",
            "exporter": {"installed": null, "latest": null, "behind": [], "releases": [], "note": null},
            "gluetun": {"running": null, "builtOn": null, "behind": [], "note": null},
        });
        let before = data.clone();
        (OUTBOUND.fill)(&mut data, Path::new("/nonexistent"))
            .await
            .unwrap();
        assert_eq!(data, before);
    }

    #[tokio::test]
    async fn a_gap_with_a_version_asks_the_reader() {
        // No reader: the fill fails, so the app's gap is kept (`inputs::fill`).
        let mut data = json!({
            "tab": "signin",
            "gap": {"installed": "1.2.0", "latest": null, "behind": [], "releases": [], "note": "pending"},
        });
        assert!((SIGNIN.fill)(&mut data, Path::new("/nonexistent"))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn a_box_page_names_its_own_binding_and_upstream() {
        // An empty gap is not asked; a pending one is, by the binding the
        // page names, and without a name it is not asked at all.
        let empty =
            json!({"installed": null, "latest": null, "behind": [], "releases": [], "note": null});
        let mut data = json!({"tab": "finance", "feed": "x", "gap": empty});
        let before = data.clone();
        (FINANCE.fill)(&mut data, Path::new("/nonexistent"))
            .await
            .unwrap();
        assert_eq!(data, before);
        let pending = json!({"installed": "1.2.0", "latest": null, "behind": [], "releases": [], "note": "pending"});
        for data in [
            json!({"tab": "finance", "feed": "x", "gap": pending}),
            json!({"tab": "finance", "gap": pending}),
        ] {
            let mut data = data;
            let err = (FINANCE.fill)(&mut data, Path::new("/nonexistent"))
                .await
                .unwrap_err();
            assert_eq!(
                format!("{err}").contains("without its binding"),
                data.get("feed").is_none()
            );
        }
        let mut data =
            json!({"tab": "gateway", "connector": {"repo": "o/r", "build": empty_commits()}});
        let before = data.clone();
        (GATEWAY.fill)(&mut data, Path::new("/nonexistent"))
            .await
            .unwrap();
        assert_eq!(data, before);
        let build = json!({"running": "abc1234", "builtOn": null, "behind": [], "note": null});
        let mut data = json!({"tab": "gateway", "connector": {"repo": "o/r", "build": build}});
        let err = (GATEWAY.fill)(&mut data, Path::new("/nonexistent"))
            .await
            .unwrap_err();
        assert!(format!("{err}").contains("without its upstream"));
    }

    #[tokio::test]
    async fn the_6_2_4_feeds_ask_only_what_the_app_left_pending() {
        // Every gap and build the app left empty is not asked: no socket is
        // touched and the tab is unchanged.
        let empty =
            json!({"installed": null, "latest": null, "behind": [], "releases": [], "note": null});
        for (spec, data) in [
            (
                &CALIBRE,
                json!({"tab": "calibre", "gap": empty, "calibreMcp": {"feed": "mcp-calibre-web", "gap": empty}}),
            ),
            (
                &RECORD,
                json!({"tab": "record", "build": empty_commits(), "relay": {"gap": empty},
                       "agents": {"build": empty_commits()}}),
            ),
            (
                &CONSUMERS,
                json!({"tab": "consumers", "n8n": {"gap": empty}}),
            ),
            (
                &DOWNLOADERS,
                json!({"tab": "downloaders", "shelfmark": {"gap": empty},
                       "shelfmarkMcp": {"feed": "mcp-shelfmark", "gap": empty}}),
            ),
            (
                &WANTED,
                json!({"tab": "wanted", "seerrMcp": {"feed": "mcp-seerr", "gap": empty}}),
            ),
        ] {
            let mut data = data;
            let before = data.clone();
            (spec.fill)(&mut data, Path::new("/nonexistent"))
                .await
                .unwrap();
            assert_eq!(data, before, "{}", spec.id);
        }
        // A pending one is asked, and with no reader the fill fails, so the
        // app's value is kept (`inputs::fill`).
        let pending = json!({"installed": "1.2.0", "latest": null, "behind": [], "releases": [], "note": "pending"});
        let build = json!({"running": "abc1234", "builtOn": null, "behind": [], "note": "pending"});
        for (spec, data) in [
            (&CALIBRE, json!({"tab": "calibre", "gap": pending})),
            (
                &CALIBRE,
                json!({"tab": "calibre", "calibreMcp": {"feed": "mcp-calibre-web", "gap": pending}}),
            ),
            (&RECORD, json!({"tab": "record", "build": build})),
            (
                &RECORD,
                json!({"tab": "record", "agents": {"build": build}}),
            ),
            (
                &CONSUMERS,
                json!({"tab": "consumers", "n8n": {"gap": pending}}),
            ),
            (
                &DOWNLOADERS,
                json!({"tab": "downloaders", "shelfmarkMcp": {"feed": "mcp-shelfmark", "gap": pending}}),
            ),
            (
                &WANTED,
                json!({"tab": "wanted", "seerrMcp": {"feed": "mcp-seerr", "gap": pending}}),
            ),
        ] {
            let mut data = data;
            assert!(
                (spec.fill)(&mut data, Path::new("/nonexistent"))
                    .await
                    .is_err(),
                "{}",
                spec.id
            );
        }
    }

    #[tokio::test]
    async fn nothing_to_read_reads_nothing() {
        // Providers: only a Lemonade row the app left an update on is asked.
        let mut data = json!({"tab": "providers", "machines": [
            {"kind": "lemonade", "version": "2026.51.5", "update": null},
            {"kind": "ollama", "version": "1.0", "update": {"latest": null, "behind": 0}},
        ]});
        let before = data.clone();
        (PROVIDERS.fill)(&mut data, Path::new("/nonexistent"))
            .await
            .unwrap();
        assert_eq!(data, before);
        // Outbound with no exit has no gluetun build to read.
        let mut data = json!({"tab": "outbound", "tunnels": [], "gluetun": empty_commits()});
        let before = data.clone();
        (GLUETUN.fill)(&mut data, Path::new("/nonexistent"))
            .await
            .unwrap();
        assert_eq!(data, before);
        // The gateway's neighbour 0 is SearXNG or nothing is read.
        let mut data = json!({"tab": "gateway", "neighbours": [{"container": "other"}]});
        let before = data.clone();
        (SEARXNG.fill)(&mut data, Path::new("/nonexistent"))
            .await
            .unwrap();
        assert_eq!(data, before);
        // A Lemonade row with an update to read, and no reader: the fill fails
        // and the app's value is kept (`inputs::fill`).
        let mut data = json!({"tab": "providers", "machines": [
            {"kind": "lemonade", "version": "2026.51.5", "update": {"latest": null, "behind": 0}},
        ]});
        assert!((PROVIDERS.fill)(&mut data, Path::new("/nonexistent"))
            .await
            .is_err());
        // The Claude view: no machine is no read; a machine with no reader
        // fails, and the app's `null` is kept.
        let mut data = json!({"machines": []});
        (API_CLAUDE.fill)(&mut data, Path::new("/nonexistent"))
            .await
            .unwrap();
        assert_eq!(data, json!({"machines": []}));
        let mut data = json!({"machines": [
            {"server": {"version": "2.1.0", "cliVersion": null}, "update": null},
        ]});
        assert!((API_CLAUDE.fill)(&mut data, Path::new("/nonexistent"))
            .await
            .is_err());
    }

    #[test]
    fn every_binding_is_in_the_catalog() {
        let docs = [
            include_str!("../../../../../../app/src/lib/feeds.json"),
            include_str!("../../../../../../app/src/lib/dashboard/feeds.json"),
            include_str!("../../../../../../app/src/modules/ai/feeds.json"),
            include_str!("../../../../../../app/src/modules/communications/feeds.json"),
            include_str!("../../../../../../app/src/modules/health/feeds.json"),
            include_str!("../../../../../../app/src/modules/home/feeds.json"),
            include_str!("../../../../../../app/src/modules/media/feeds.json"),
            include_str!("../../../../../../app/src/modules/network/feeds.json"),
        ];
        let mut catalog = serde_json::Map::new();
        for doc in docs {
            let map: serde_json::Map<String, Value> = serde_json::from_str(doc).unwrap();
            catalog.extend(map);
        }
        let ids = [
            "matrix-synapse",
            "mautrix-whatsapp",
            "mautrix-linkedin",
            "proton-bridge",
            "wg-easy",
            "ddclient",
            "gluetun-exporter",
            "intercept",
            "pihole-ftl",
            "ryot",
            "prowlarr",
            "cleanuparr",
            "janitorr",
            "sonarr",
            "radarr",
            "recyclarr",
            "metube",
            "pocket-id",
            "supergateway",
            "mcp-grocy",
            "hermes-agent",
            "claude-code",
            "playwright",
            "t3code",
        ];
        for id in ids {
            let source = catalog
                .get(id)
                .unwrap_or_else(|| panic!("{id} is no binding"));
            assert!(source.get("branch").is_none(), "{id} follows a branch");
        }
        // A branch upstream: registered once, with that branch.
        for (repo, branch) in [
            ("passteque/gluetun", "master"),
            ("searxng/searxng", "master"),
        ] {
            assert!(
                catalog
                    .values()
                    .any(|s| s["repo"] == repo && s["branch"] == branch),
                "{repo} on {branch} is not registered"
            );
        }
    }
}
