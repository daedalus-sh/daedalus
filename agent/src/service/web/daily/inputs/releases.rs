//! The release feeds a module tab shows beside its services (wave 6.2.3):
//! each service's `versionGap`, and for an image that follows a branch its
//! `commitsSince`, asked of the feed reader (`DAEDALUS_FEED_SOCKET`) by the
//! binding its module's `feeds.json` names.
//!
//! The app still reads what runs (an image pin, a reported version, a
//! startup banner from Loki) and, while the controller names the input,
//! leaves each gap pending with that version in it
//! (`app/src/lib/dashboard/feed-gap.ts`). A fill reads the version back out
//! of the gap the app left (its `installed`, or a commit gap's `running`)
//! and writes the reader's answer over the whole gap. A gap the app left
//! empty (the service is switched off, or nothing runs) stays empty.
use super::{feeds, put, without_partial, Path, Result, Spec, Value};
use anyhow::Context;
use daedalus_queries::release::wire::{ManualQuery, NotesQuery, Request};

/// What one gap is read from.
pub(super) enum Read {
    /// `versionGap` of the binding, at the version the gap's `installed`
    /// names.
    Gap(&'static str),
    /// `versionGap` of the binding, at the version the string at the second
    /// pointer names: a gap whose `installed` is the release's own name for
    /// it, not what runs (Hermes Agent's `byName`).
    GapOf(&'static str, &'static str),
    /// `commitsSince(repo, sha, branch)`, at the commit the gap's `running`
    /// names: a registered upstream that follows a branch.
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
    Commits("passteque/gluetun", "master") at "/gluetun",
]);
input!(INTERCEPT, "network.intercept.feeds", "network", "intercept", "INTERCEPT_FEEDS", [
    Gap("intercept") at "/gap",
]);
input!(DNS, "network.dns.feeds", "network", "dns", "DNS_FEEDS", [
    Gap("pihole-ftl") at "/resolver/gap",
]);
input!(RYOT, "media.ryot.feeds", "media", "ryot", "RYOT_FEEDS", [
    Gap("ryot") at "/gap",
    Gap("mcp-ryot") at "/mcp/gap",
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
]);
input!(DOWNLOADERS, "media.downloaders.feeds", "media", "downloaders", "DOWNLOADERS_FEEDS", [
    Gap("metube") at "/metube/gap",
]);
input!(FINANCE, "home.finance.feeds", "home", "finance", "FINANCE_FEEDS", [
    Gap("wealthfolio") at "/gap",
]);
input!(SIGNIN, "home.signin.feeds", "home", "signin", "SIGNIN_FEEDS", [
    Gap("pocket-id") at "/gap",
]);
input!(NUTRITION, "health.nutrition.feeds", "health", "nutrition", "NUTRITION_FEEDS", [
    Gap("mcp-yazio") at "/gap",
    Gap("supergateway") at "/supergateway/gap",
]);
input!(TRAINING, "health.training.feeds", "health", "training", "TRAINING_FEEDS", [
    Gap("mcp-hevy") at "/gap",
]);
input!(PANTRY, "health.pantry.feeds", "health", "pantry", "PANTRY_FEEDS", [
    Gap("mcp-grocy") at "/mcp/gap",
]);
input!(GATEWAY, "ai.gateway.feeds", "ai", "gateway", "GATEWAY_FEEDS", [
    Commits("searxng/searxng", "master") at "/neighbours/0/build",
    Commits("BerriAI/litellm-pgvector", "main") at "/neighbours/1/build",
]);
input!(HERMES, "ai.hermes-agent.feeds", "ai", "hermes-agent", "HERMES_FEEDS", [
    GapOf("hermes-agent", "/running/version") at "/gap",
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
    FINANCE,
    SIGNIN,
    NUTRITION,
    TRAINING,
    PANTRY,
    GATEWAY,
    HERMES,
];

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
    *gap == serde_json::json!({"running": null, "builtOn": null, "behind": [], "note": null})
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
            "mcp-ryot",
            "prowlarr",
            "cleanuparr",
            "janitorr",
            "sonarr",
            "radarr",
            "recyclarr",
            "metube",
            "wealthfolio",
            "pocket-id",
            "mcp-yazio",
            "supergateway",
            "mcp-hevy",
            "mcp-grocy",
            "hermes-agent",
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
            ("BerriAI/litellm-pgvector", "main"),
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
