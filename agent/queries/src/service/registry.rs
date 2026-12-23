//! The reviewed table of every service read, which the readers' own table is
//! tested against (reader.rs): the fixed path, its typed inputs, the
//! projection's fields and, for a handshake, the adapter. A read missing here
//! fails the build's tests.

/// How a binding is resolved. The address itself comes from the host's
/// publishing export, never from the manifest or the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// A published web app, `web:<app>`.
    Web,
    /// A container service on a private network, `service:<id>`.
    Service,
    /// The AI gateway, `gateway`.
    Gateway,
    /// A VPN exit's control server, `tunnel:<tenant>`.
    Tunnel,
    /// A service in the host's own network namespace, `host:<port>`.
    Host,
}

#[derive(Debug)]
pub struct Read {
    pub operation: &'static str,
    /// Always GET. `{name}` marks a typed input in the path; an input not in
    /// the path is an optional query parameter.
    pub path: &'static str,
    pub binding: Binding,
    pub inputs: &'static [&'static str],
    pub fields: &'static [&'static str],
    /// A reviewed protocol handshake that must run first.
    pub adapter: Option<&'static str>,
}

macro_rules! adapter {
    () => {
        None
    };
    ($a:literal) => {
        Some($a)
    };
}
macro_rules! reads {
    ($($op:literal $binding:ident $path:literal [$($i:literal),*] [$($f:literal),*] $($adapter:literal)?;)*) => {
        pub const READS: &[Read] = &[$(Read {
            operation: $op, path: $path, binding: Binding::$binding,
            inputs: &[$($i),*], fields: &[$($f),*], adapter: adapter!($($adapter)?),
        }),*];
    };
}

reads! {
    // Home (6.1.2, generation 1415)
    "home.assistant.v1" Host "/api/states" [] ["people","lightsOn","lightsTotal","switchesOn","entities","automations","unavailable","unavailableBy","domains","temperatures"];
    "home.assistant.v1" Host "/api/config" [] ["version","reachable","place","integrations"];
    "home.photos.immich.v1" Web "/api/server/statistics" [] ["photos","videos","usageBytes","usagePhotos","usageVideos","users"];
    "home.photos.immich.v1" Web "/api/server/version" [] ["version"];
    "home.files.nextcloud.v1" Web "/ocs/v2.php/apps/serverinfo/api/v1/info?format=json" [] ["version","freeBytes","numFiles","storages","users","shares","active","db","php","cache"];
    "home.tools.stirling.v1" Web "/api/v1/info/status" [] ["version","status"];
    // Media
    "media.library.jellyfin.v1" Web "/System/Info" [] ["version","serverName","pendingRestart"];
    "media.library.jellyfin.v1" Web "/Items/Counts" [] ["counts"];
    "media.library.jellyfin.v1" Web "/Sessions" [] ["playing"];
    "media.library.jellyfin.v1" Web "/Items/{id}/Images/{kind}?maxWidth=720&quality=80" ["id","kind"] ["picture"];
    "media.library.jellyfin.v1" Web "/Users" [] ["people"];
    "books.library.calibre.v1" Web "/opds/stats" [] ["books","authors","series","categories"];
    "media.indexer.prowlarr.v1" Service "/api/v1/system/status" [] ["version"];
    "media.indexer.prowlarr.v1" Service "/api/v1/health" [] ["health"];
    "media.indexer.prowlarr.v1" Service "/api/v1/indexerstats" [] ["indexers"];
    "media.indexer.prowlarr.v1" Service "/api/v1/indexer" [] ["counts","indexers"];
    "media.wanted.arr.v1" Service "/api/v3/system/status" [] ["version"];
    "media.wanted.arr.v1" Service "/api/v3/health" [] ["health"];
    "media.wanted.arr.v1" Service "/api/v3/{items}" ["items"] ["counts"];
    "media.wanted.arr.v1" Service "/api/v3/wanted/missing?pageSize=1" [] ["counts"];
    "media.wanted.arr.v1" Service "/api/v3/queue?pageSize=20&includeEpisode=true&includeSeries=true&includeMovie=true" [] ["counts","queue"];
    "media.wanted.arr.v1" Service "/api/v3/calendar?start={start}&end={end}&includeSeries=true" ["start","end"] ["upcoming"];
    "media.wanted.arr.v1" Service "/api/v3/history?pageSize=12&sortKey=date&sortDirection=descending" [] ["history"];
    "media.wanted.arr.v1" Service "/api/v3/diskspace" [] ["disk"];
    "media.requests.seerr.v1" Web "/api/v1/status" [] ["version","selfBehind"];
    "media.requests.seerr.v1" Web "/api/v1/request/count" [] ["counts"];
    "media.requests.seerr.v1" Web "/api/v1/request?take=8&sort=added" [] ["requests"];
    "media.requests.seerr.v1" Web "/api/v1/user?take=20&sort=requests" [] ["people"];
    "media.requests.seerr.v1" Web "/api/v1/{kind}/{tmdbId}" ["kind","tmdbId"] ["requests"];
    "media.subtitles.bazarr.v1" Service "/api/system/status" [] ["version","linked"];
    "media.subtitles.bazarr.v1" Service "/api/episodes/wanted" [] ["wanted"];
    "media.subtitles.bazarr.v1" Service "/api/movies/wanted" [] ["wanted"];
    "media.subtitles.bazarr.v1" Service "/api/providers" [] ["providers"];
    "media.subtitles.subgen.v1" Service "/status" [] ["subgen"];
    "media.downloads.nzbget.v1" Service "/jsonrpc/version" [] ["version"];
    "media.downloads.nzbget.v1" Service "/jsonrpc/status" [] ["rate","remainingBytes","downloadedBytes","monthBytes","dayBytes","paused","standby","uptimeSeconds","downloadSeconds","freeBytes","servers"];
    "media.downloads.nzbget.v1" Service "/jsonrpc/listgroups" [] ["groups"];
    "media.downloads.qbittorrent.v1" Service "/api/v2/app/version" [] ["version"] "qbittorrent.session.v1";
    "media.downloads.qbittorrent.v1" Service "/api/v2/torrents/info" [] ["transfers","counts"] "qbittorrent.session.v1";
    "media.downloads.qbittorrent.v1" Service "/api/v2/transfer/info" [] ["down","up","sessionDown","sessionUp","connection"] "qbittorrent.session.v1";
    "media.downloads.qbittorrent.v1" Service "/api/v2/sync/maindata" [] ["freeBytes"] "qbittorrent.session.v1";
    "media.downloads.metube.v1" Web "/history" [] ["queued","pending","done","recent"];
    "media.downloads.tunnel.v1" Tunnel "/v1/publicip/ip" [] ["country"];
    "media.downloads.tunnel.v1" Tunnel "/v1/portforward" [] ["port"];
    "books.downloads.shelfmark.v1" Service "/api/status" [] ["jobs","counts"];
    // AI
    "ai.chat.open-webui.v1" Web "/api/usage" [] ["generating"];
    "ai.chat.open-webui.v1" Web "/api/version/updates" [] ["version","selfLatest"];
    "ai.chat.open-webui.v1" Web "/api/models" [] ["reach","counts"];
    "ai.chat.open-webui.v1" Web "/api/v1/knowledge/" [] ["counts"];
    "ai.chat.open-webui.v1" Web "/api/v1/tools/" [] ["counts","note"];
    "ai.gateway.litellm.v1" Gateway "/user/daily/activity?start_date={start}&end_date={end}&page_size=1000" ["start","end"] ["daily","today","window","partial","endpoints","callers","rejected","mcp","mcpServers"];
    "ai.gateway.litellm.v1" Gateway "/key/list?return_full_object=true&size=100" [] ["callers","rejected"];
    "ai.gateway.litellm.v1" Gateway "/openapi.json" [] ["version"];
    // AI › Gateway and AI › Providers: the routing table (6.1.2).
    "ai.gateway.litellm.v1" Gateway "/model/info" [] ["configured","routes","error"];
    "ai.agent.hermes-key.v1" Gateway "/key/list?return_full_object=true&size=1&key_alias=hermes-agent" [] ["policy"];
    "ai.automation.n8n.v1" Web "/api/v1/executions?limit=250" ["cursor"] ["daily","window","flows","failures","partial","refused"];
    "ai.automation.n8n.v1" Web "/api/v1/workflows?limit=250" [] ["flows","failures","archived","workflowsRefused"];
    // Health
    "health.pantry.grocy.v1" Web "/api/stock/volatile?days=3" [] ["missing","due","overdue","expired"];
    "health.pantry.grocy.v1" Web "/api/system/info" [] ["version","releaseDate"];
    "health.pantry.grocy.v1" Web "/api/stock" [] ["inStock"];
    "health.pantry.grocy.v1" Web "/api/chores" [] ["chores"];
    "health.pantry.grocy.v1" Web "/api/tasks" [] ["tasks"];
    "health.record.rag.v1" Web "/health" [] ["health"];
    // System (6.1.4)
    "registry.images.zot.v1" Web "/v2/_catalog" [] ["repositories","cachedRepos","reachable"];
    "registry.packages.verdaccio.v1" Web "/-/cached-packages/stats" [] ["published","cached","versions","withTarball","multiVersion","reachable"];
}

/// The adapters, each a reviewed handshake with a fixed shape. A login is
/// the only write a reader makes, and only through one of these.
pub const ADAPTERS: &[&str] = &["qbittorrent.session.v1"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_registry() {
        for r in READS {
            assert!(r.path.starts_with('/') && !r.path.contains(".."), "{r:?}");
            assert!(r.operation.ends_with(".v1"));
            assert!(!r.fields.is_empty(), "{r:?}");
            for i in r.inputs {
                assert!(i.bytes().all(|b| b.is_ascii_alphanumeric()));
            }
            assert!(r.adapter.is_none_or(|a| ADAPTERS.contains(&a)));
            assert_eq!(
                READS
                    .iter()
                    .filter(|o| o.operation == r.operation && o.path == r.path)
                    .count(),
                1
            );
        }
    }
}
