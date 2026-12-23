//! The modules reader's reads (waves 6.1.4 and 6.1.5): each of a module tab's
//! service reads is one `Read`, a fixed list of the GETs the registry holds
//! (`registry::READS`, as the module's manifest declares them), each sent to
//! one fixed service on the reader's private bridges with that service's own
//! credential, and the replies handed to the 6.1.2 projection of the tab.
//! Only the projection crosses the reader's socket: never a reply, a header
//! or a key. A read the reader cannot make is the projection of no replies,
//! so the tab reads as Node's does when its service does not answer.
//!
//! What a request carries is the read and the controller's clock (`now`, in
//! milliseconds, and the box's UTC offset): the projections that count days
//! read the box's day from them. Nothing else crosses: no path, no host, no
//! argument.
use super::{
    ai, downloads, gateway, home, indexer, library, open_webui, pantry, registries, routes, seerr,
    wanted,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The reply crossing the reader's socket, at most (a projection is capped
/// at 256 KiB, `Projection::finish`).
pub const REPLY: usize = 512 * 1024;
/// One service's answer, at most (a projection reads at most 1 MiB of it).
pub const BODY: usize = 4 * 1024 * 1024;
/// A request, at most.
pub const REQUEST: usize = 256;

/// A service the reader dials: its id is the binding's name in the reader's
/// environment (`DAEDALUS_MODULES_SERVICES`, `id=name:port`) and its key
/// file's name under `/run/binding`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Grocy,
    StirlingPdf,
    Metube,
    GetbasedRag,
    Immich,
    Nextcloud,
    Jellyfin,
    CalibreWeb,
    OpenWebui,
    Bazarr,
    Subgen,
    Nzbget,
    Shelfmark,
    Seerr,
    N8n,
    HomeAssistant,
    Qbittorrent,
    /// The AI gateway, with the gateway tab's own read-only key.
    Litellm,
    /// The AI gateway again, with the Hermes Agent tab's own read-only key:
    /// one binding per key, as each tab has its own.
    LitellmHermes,
    /// The AI gateway again, with the routing table's own key: it may call
    /// `/model/info` alone (its key's `allowed_routes`), and lists every route.
    LitellmRoutes,
    /// zot, the box's image registry: its catalog is anonymous.
    Registry,
    /// The npm mirror: its cached-packages stats are anonymous.
    Verdaccio,
    Sonarr,
    Radarr,
    Prowlarr,
}

/// How a service takes its credential: the one header the reader sends
/// beside `host` and `connection`. Never a header an auth proxy sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auth {
    /// No credential: the service answers the read unauthenticated.
    None,
    /// The key as the value of this header.
    Header(&'static str),
    /// `authorization: Bearer <key>`.
    Bearer,
    /// `authorization: Basic <key>`, the key already encoded.
    Basic,
    /// `authorization: MediaBrowser Token="<key>"` (Jellyfin).
    MediaBrowser,
    /// Nextcloud's `nc-token: <key>`, with `ocs-apirequest: true`.
    NextcloudToken,
    /// qBittorrent's session: the key is `user:password` base64-encoded,
    /// posted once per read to its login (`SESSION_LOGIN`, the registry's
    /// `qbittorrent.session.v1` adapter), and the `SID` cookie it hands back
    /// is the `cookie` of the read's GETs. Nothing else is ever posted.
    Session,
}

/// The one write a read makes: qBittorrent's login, which answers a cookie.
pub const SESSION_LOGIN: &str = "/api/v2/auth/login";

pub const SERVICES: [Service; 25] = [
    Service::Grocy,
    Service::StirlingPdf,
    Service::Metube,
    Service::GetbasedRag,
    Service::Immich,
    Service::Nextcloud,
    Service::Jellyfin,
    Service::CalibreWeb,
    Service::OpenWebui,
    Service::Bazarr,
    Service::Subgen,
    Service::Nzbget,
    Service::Shelfmark,
    Service::Seerr,
    Service::N8n,
    Service::HomeAssistant,
    Service::Qbittorrent,
    Service::Litellm,
    Service::LitellmHermes,
    Service::LitellmRoutes,
    Service::Registry,
    Service::Verdaccio,
    Service::Sonarr,
    Service::Radarr,
    Service::Prowlarr,
];

impl Service {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Grocy => "grocy",
            Self::StirlingPdf => "stirling-pdf",
            Self::Metube => "metube",
            Self::GetbasedRag => "getbased-rag",
            Self::Immich => "immich",
            Self::Nextcloud => "nextcloud",
            Self::Jellyfin => "jellyfin",
            Self::CalibreWeb => "calibre-web",
            Self::OpenWebui => "open-webui",
            Self::Bazarr => "bazarr",
            Self::Subgen => "subgen",
            Self::Nzbget => "nzbget",
            Self::Shelfmark => "shelfmark",
            Self::Seerr => "seerr",
            Self::N8n => "n8n",
            Self::HomeAssistant => "home-assistant",
            Self::Qbittorrent => "qbittorrent",
            Self::Litellm => "litellm",
            Self::LitellmHermes => "litellm-hermes",
            Self::LitellmRoutes => "litellm-routes",
            Self::Registry => "registry",
            Self::Verdaccio => "verdaccio",
            Self::Sonarr => "sonarr",
            Self::Radarr => "radarr",
            Self::Prowlarr => "prowlarr",
        }
    }
    pub fn parse(id: &str) -> Option<Self> {
        SERVICES.into_iter().find(|s| s.id() == id)
    }
    /// The credential, as Node's loader sends it (`ui/src/modules/*/data`).
    pub const fn auth(self) -> Auth {
        match self {
            Self::Grocy => Auth::Header("grocy-api-key"),
            Self::Immich
            | Self::Bazarr
            | Self::Seerr
            | Self::Sonarr
            | Self::Radarr
            | Self::Prowlarr => Auth::Header("x-api-key"),
            Self::N8n => Auth::Header("x-n8n-api-key"),
            Self::OpenWebui
            | Self::HomeAssistant
            | Self::Litellm
            | Self::LitellmHermes
            | Self::LitellmRoutes => Auth::Bearer,
            Self::CalibreWeb => Auth::Basic,
            Self::Jellyfin => Auth::MediaBrowser,
            Self::Nextcloud => Auth::NextcloudToken,
            Self::Qbittorrent => Auth::Session,
            Self::StirlingPdf
            | Self::Metube
            | Self::GetbasedRag
            | Self::Subgen
            | Self::Nzbget
            | Self::Shelfmark
            | Self::Registry
            | Self::Verdaccio => Auth::None,
        }
    }
}

/// One GET of a read: the service and the registered path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Get {
    pub service: Service,
    /// The registered operation the path is declared under.
    pub operation: &'static str,
    pub path: &'static str,
}

const fn get(service: Service, operation: &'static str, path: &'static str) -> Get {
    Get {
        service,
        operation,
        path,
    }
}

/// A module tab's service read, as one request names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Read {
    /// Health › Pantry: Grocy (`health/data/pantry.ts`).
    Pantry,
    /// Home › Tools: Stirling-PDF's status (`home/data/index.ts`, loadTools).
    Tools,
    /// Media › Downloads: MeTube's history (`media/data/downloaders.ts`).
    Metube,
    /// Health › Record: the knowledge base's health (`health/data/index.ts`).
    Rag,
    /// Home › Photos: Immich (`home/data/index.ts`).
    Photos,
    /// Home › Files: Nextcloud's server info (`home/data/index.ts`).
    Files,
    /// Media › Jellyfin (`media/data/jellyfin.ts`).
    Jellyfin,
    /// Home › Now: what Jellyfin plays, then a picture of each.
    Playing,
    /// Media › Calibre: Calibre-Web's OPDS stats (`media/data/calibre.ts`).
    Calibre,
    /// AI › Open WebUI (`ai/data/open-webui.ts`).
    OpenWebui,
    /// Media › Wanted: Bazarr and Subgen (`media/data/wanted.ts`, loadBazarr).
    Bazarr,
    /// Media › Downloads: NZBGet (`media/data/downloaders.ts`).
    Nzbget,
    /// Media › Downloads: Shelfmark's jobs (`media/data/downloaders.ts`).
    Shelfmark,
    /// Media › Requests: Seerr, then each shown request's title
    /// (`media/data/wanted.ts`, loadSeerr).
    Requests,
    /// AI › Consumers: n8n's workflows and up to four executions pages
    /// (`ai/data/n8n.ts`).
    N8n,
    /// Home › House: Home Assistant's states and config (`home/data/index.ts`).
    House,
    /// Media › Downloads: qBittorrent behind one login
    /// (`media/data/downloaders.ts`, loadQbt).
    Qbittorrent,
    /// AI › Gateway: LiteLLM's ledger, key list and version
    /// (`ai/data/litellm.ts`, loadLitellm).
    Gateway,
    /// AI › Hermes Agent: its row of the gateway's ledger and its key's
    /// policy (`ai/data/hermes-agent.ts`).
    HermesAgent,
    /// System › Registry › Images: zot's catalog (`lib/apps/registries.ts`,
    /// loadImages).
    Images,
    /// System › Registry › Packages: Verdaccio's cached-packages stats
    /// (`lib/apps/registries.ts`, loadPackages).
    Packages,
    /// Media › Wanted: Sonarr (`media/data/wanted.ts`, loadArr).
    Sonarr,
    /// Media › Wanted: Radarr (`media/data/wanted.ts`, loadArr).
    Radarr,
    /// Media › Indexer: Prowlarr (`media/data/indexer.ts`, loadProwlarr).
    Indexer,
    /// AI › Gateway and AI › Providers: the gateway's routing table
    /// (`host/providers/gateway.ts`, gatewayRoutes).
    Routes,
    /// AI › Providers: whether this box's subgen answers
    /// (`host/providers/read.ts`, readSubgen).
    Subgen,
}

pub const READS: [Read; 26] = [
    Read::Pantry,
    Read::Tools,
    Read::Metube,
    Read::Rag,
    Read::Photos,
    Read::Files,
    Read::Jellyfin,
    Read::Playing,
    Read::Calibre,
    Read::OpenWebui,
    Read::Bazarr,
    Read::Nzbget,
    Read::Shelfmark,
    Read::Requests,
    Read::N8n,
    Read::House,
    Read::Qbittorrent,
    Read::Gateway,
    Read::HermesAgent,
    Read::Images,
    Read::Packages,
    Read::Sonarr,
    Read::Radarr,
    Read::Indexer,
    Read::Routes,
    Read::Subgen,
];

const GROCY: &str = "health.pantry.grocy.v1";
const PANTRY: [Get; 5] = [
    get(Service::Grocy, GROCY, "/api/stock/volatile?days=3"),
    get(Service::Grocy, GROCY, "/api/system/info"),
    get(Service::Grocy, GROCY, "/api/stock"),
    get(Service::Grocy, GROCY, "/api/chores"),
    get(Service::Grocy, GROCY, "/api/tasks"),
];
const TOOLS: [Get; 1] = [get(
    Service::StirlingPdf,
    "home.tools.stirling.v1",
    "/api/v1/info/status",
)];
const METUBE: [Get; 1] = [get(
    Service::Metube,
    "media.downloads.metube.v1",
    "/history",
)];
const RAG: [Get; 1] = [get(Service::GetbasedRag, "health.record.rag.v1", "/health")];
const IMMICH: &str = "home.photos.immich.v1";
const PHOTOS: [Get; 2] = [
    get(Service::Immich, IMMICH, "/api/server/statistics"),
    get(Service::Immich, IMMICH, "/api/server/version"),
];
const FILES: [Get; 1] = [get(
    Service::Nextcloud,
    "home.files.nextcloud.v1",
    "/ocs/v2.php/apps/serverinfo/api/v1/info?format=json",
)];
const JELLYFIN_OP: &str = "media.library.jellyfin.v1";
const JELLYFIN: [Get; 4] = [
    get(Service::Jellyfin, JELLYFIN_OP, "/System/Info"),
    get(Service::Jellyfin, JELLYFIN_OP, "/Items/Counts"),
    get(Service::Jellyfin, JELLYFIN_OP, "/Sessions"),
    get(Service::Jellyfin, JELLYFIN_OP, "/Users"),
];
const PLAYING: [Get; 1] = [get(Service::Jellyfin, JELLYFIN_OP, "/Sessions")];
const CALIBRE: [Get; 1] = [get(
    Service::CalibreWeb,
    "books.library.calibre.v1",
    "/opds/stats",
)];
const WEBUI: &str = "ai.chat.open-webui.v1";
const OPEN_WEBUI: [Get; 5] = [
    get(Service::OpenWebui, WEBUI, "/api/usage"),
    get(Service::OpenWebui, WEBUI, "/api/version/updates"),
    get(Service::OpenWebui, WEBUI, "/api/models"),
    get(Service::OpenWebui, WEBUI, "/api/v1/knowledge/"),
    get(Service::OpenWebui, WEBUI, "/api/v1/tools/"),
];
const BAZARR_OP: &str = "media.subtitles.bazarr.v1";
const BAZARR: [Get; 5] = [
    get(Service::Bazarr, BAZARR_OP, "/api/system/status"),
    get(Service::Bazarr, BAZARR_OP, "/api/episodes/wanted"),
    get(Service::Bazarr, BAZARR_OP, "/api/movies/wanted"),
    get(Service::Bazarr, BAZARR_OP, "/api/providers"),
    get(Service::Subgen, "media.subtitles.subgen.v1", "/status"),
];
const QBT_OP: &str = "media.downloads.qbittorrent.v1";
const QBITTORRENT: [Get; 4] = [
    get(Service::Qbittorrent, QBT_OP, "/api/v2/app/version"),
    get(Service::Qbittorrent, QBT_OP, "/api/v2/torrents/info"),
    get(Service::Qbittorrent, QBT_OP, "/api/v2/transfer/info"),
    get(Service::Qbittorrent, QBT_OP, "/api/v2/sync/maindata"),
];
const NZB: &str = "media.downloads.nzbget.v1";
const NZBGET: [Get; 3] = [
    get(Service::Nzbget, NZB, "/jsonrpc/version"),
    get(Service::Nzbget, NZB, "/jsonrpc/status"),
    get(Service::Nzbget, NZB, "/jsonrpc/listgroups"),
];
const SHELFMARK: [Get; 1] = [get(
    Service::Shelfmark,
    "books.downloads.shelfmark.v1",
    "/api/status",
)];

const SEERR_OP: &str = "media.requests.seerr.v1";
const REQUESTS: [Get; 4] = [
    get(Service::Seerr, SEERR_OP, "/api/v1/status"),
    get(Service::Seerr, SEERR_OP, "/api/v1/request/count"),
    get(
        Service::Seerr,
        SEERR_OP,
        "/api/v1/request?take=8&sort=added",
    ),
    get(
        Service::Seerr,
        SEERR_OP,
        "/api/v1/user?take=20&sort=requests",
    ),
];
const N8N_OP: &str = "ai.automation.n8n.v1";
const N8N_EXECUTIONS: &str = "/api/v1/executions?limit=250";
const N8N: [Get; 2] = [
    get(Service::N8n, N8N_OP, "/api/v1/workflows?limit=250"),
    get(Service::N8n, N8N_OP, N8N_EXECUTIONS),
];
const HASS: &str = "home.assistant.v1";
const HOUSE: [Get; 2] = [
    get(Service::HomeAssistant, HASS, "/api/states"),
    get(Service::HomeAssistant, HASS, "/api/config"),
];
const LITELLM_OP: &str = "ai.gateway.litellm.v1";
const KEY_LIST: &str = "/key/list?return_full_object=true&size=100";
const OPENAPI: &str = "/openapi.json";
/// The ledger's registered path; its dates are the read's (`calls`).
const ACTIVITY: &str = "/user/daily/activity?start_date={start}&end_date={end}&page_size=1000";
const GATEWAY: [Get; 2] = [
    get(Service::Litellm, LITELLM_OP, KEY_LIST),
    get(Service::Litellm, LITELLM_OP, OPENAPI),
];
/// The routing table, read with a key of its own that may call this path alone.
const ROUTES: [Get; 1] = [get(Service::LitellmRoutes, LITELLM_OP, "/model/info")];
/// Subgen's own `/status`, as Media › Wanted reads it beside Bazarr.
const SUBGEN: [Get; 1] = [get(Service::Subgen, "media.subtitles.subgen.v1", "/status")];
const HERMES: [Get; 2] = [
    get(Service::LitellmHermes, LITELLM_OP, KEY_LIST),
    get(
        Service::LitellmHermes,
        "ai.agent.hermes-key.v1",
        "/key/list?return_full_object=true&size=1&key_alias=hermes-agent",
    ),
];
/// The days the ledger is asked for, the last one the box's today.
const LEDGER_DAYS: i64 = 14;
const IMAGES: [Get; 1] = [get(
    Service::Registry,
    "registry.images.zot.v1",
    "/v2/_catalog",
)];
const PACKAGES: [Get; 1] = [get(
    Service::Verdaccio,
    "registry.packages.verdaccio.v1",
    "/-/cached-packages/stats",
)];
const ARR_OP: &str = "media.wanted.arr.v1";
/// The library list, by kind (`series`, `movie`): a typed input.
const ARR_ITEMS: &str = "/api/v3/{items}";
/// What is coming, over the box's next fortnight (`calls`).
const ARR_CALENDAR: &str = "/api/v3/calendar?start={start}&end={end}&includeSeries=true";
/// The days ahead the calendar is asked for (Node's `CALENDAR_DAYS`).
const ARR_DAYS: i64 = 14;
/// An *arr's fixed GETs; `calls` puts the library and the calendar between
/// them, in the order the projection takes the replies.
const fn arr(service: Service) -> [Get; 6] {
    [
        get(service, ARR_OP, "/api/v3/system/status"),
        get(service, ARR_OP, "/api/v3/health"),
        get(service, ARR_OP, "/api/v3/wanted/missing?pageSize=1"),
        get(
            service,
            ARR_OP,
            "/api/v3/queue?pageSize=20&includeEpisode=true&includeSeries=true&includeMovie=true",
        ),
        get(
            service,
            ARR_OP,
            "/api/v3/history?pageSize=12&sortKey=date&sortDirection=descending",
        ),
        get(service, ARR_OP, "/api/v3/diskspace"),
    ]
}
const SONARR: [Get; 6] = arr(Service::Sonarr);
const RADARR: [Get; 6] = arr(Service::Radarr);
const PROWLARR_OP: &str = "media.indexer.prowlarr.v1";
const INDEXER: [Get; 4] = [
    get(Service::Prowlarr, PROWLARR_OP, "/api/v1/system/status"),
    get(Service::Prowlarr, PROWLARR_OP, "/api/v1/health"),
    get(Service::Prowlarr, PROWLARR_OP, "/api/v1/indexerstats"),
    get(Service::Prowlarr, PROWLARR_OP, "/api/v1/indexer"),
];
/// The library paths a disk row may name: `/data` and the box's TV root
/// (`DAEDALUS_STORAGE_TV`, the reader's environment), as Node's loader keeps.
fn library_paths() -> Vec<String> {
    let mut paths = vec!["/data".to_owned()];
    paths.extend(std::env::var("DAEDALUS_STORAGE_TV").ok());
    paths
}

impl Service {
    /// How much of an answer the reader keeps when it keeps only its head:
    /// LiteLLM's OpenAPI document runs over a megabyte, and the version it
    /// is read for is in its first object (`gateway::OPENAPI_HEAD`).
    pub fn head(self, path: &str) -> Option<usize> {
        (matches!(self, Self::Litellm | Self::LitellmHermes) && path == OPENAPI)
            .then_some(gateway::OPENAPI_HEAD)
    }
}

/// Follow-up rounds a read may take after its fixed GETs, at most.
pub const ROUNDS: usize = 3;

/// A follow-up GET, built from a reply: the registered path of `operation`
/// with its typed arguments put in, each one checked before it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub service: Service,
    pub operation: &'static str,
    pub path: String,
}

/// A cursor as a query value: every byte but the unreserved ones escaped.
fn escape(value: &str) -> String {
    value
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// What the controller asks: one read, at its clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub read: Read,
    /// Milliseconds since the epoch.
    pub now: i64,
    /// The box's UTC offset, in seconds (west is negative).
    pub offset: i32,
}

impl Request {
    /// The request as sent: one JSON line, at most `REQUEST` bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut line = serde_json::to_vec(self).unwrap_or_default();
        line.push(b'\n');
        line
    }
    /// A request as received; `None` for anything but exactly one read at a
    /// sane clock.
    pub fn decode(line: &[u8]) -> Option<Self> {
        if line.len() > REQUEST {
            return None;
        }
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let request: Self = serde_json::from_slice(line).ok()?;
        // Within a day of UTC either way, and an instant after 2001.
        (request.offset.abs() <= 14 * 3600 && request.now > 1_000_000_000_000).then_some(request)
    }
}

impl Read {
    /// The GETs, in the order the projection takes their replies.
    pub const fn gets(self) -> &'static [Get] {
        match self {
            Self::Pantry => &PANTRY,
            Self::Tools => &TOOLS,
            Self::Metube => &METUBE,
            Self::Rag => &RAG,
            Self::Photos => &PHOTOS,
            Self::Files => &FILES,
            Self::Jellyfin => &JELLYFIN,
            Self::Playing => &PLAYING,
            Self::Calibre => &CALIBRE,
            Self::OpenWebui => &OPEN_WEBUI,
            Self::Bazarr => &BAZARR,
            Self::Nzbget => &NZBGET,
            Self::Shelfmark => &SHELFMARK,
            Self::Requests => &REQUESTS,
            Self::N8n => &N8N,
            Self::House => &HOUSE,
            Self::Qbittorrent => &QBITTORRENT,
            Self::Gateway => &GATEWAY,
            Self::HermesAgent => &HERMES,
            Self::Images => &IMAGES,
            Self::Packages => &PACKAGES,
            Self::Sonarr => &SONARR,
            Self::Radarr => &RADARR,
            Self::Indexer => &INDEXER,
            Self::Routes => &ROUTES,
            Self::Subgen => &SUBGEN,
        }
    }

    /// An *arr read: its app's name and its library's path segment.
    const fn arr(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Sonarr => Some(("sonarr", "series")),
            Self::Radarr => Some(("radarr", "movie")),
            _ => None,
        }
    }

    /// The first round's GETs, in the order the projection takes their
    /// replies: a read of the gateway's ledger asks for it first, from the
    /// box's day thirteen days back to its today (`ACTIVITY`, as Node's
    /// `localDay`), then its fixed GETs.
    pub fn calls(self, request: &Request) -> Vec<Call> {
        let ledger = match self {
            Self::Gateway => Some(Service::Litellm),
            Self::HermesAgent => Some(Service::LitellmHermes),
            _ => None,
        };
        let day =
            |back: i64| super::clock::local_day(request.now - back * 86_400_000, request.offset);
        if let Some((_, items)) = self.arr() {
            // status, health, the library, wanted, queue, the calendar from
            // the box's today to a fortnight on, history, disk.
            let g = self.gets();
            let call = |path: String| Call {
                service: g[0].service,
                operation: ARR_OP,
                path,
            };
            let fixed = |i: usize| call(g[i].path.to_owned());
            return vec![
                fixed(0),
                fixed(1),
                call(ARR_ITEMS.replace("{items}", items)),
                fixed(2),
                fixed(3),
                call(
                    ARR_CALENDAR
                        .replace("{start}", &day(0))
                        .replace("{end}", &day(-ARR_DAYS)),
                ),
                fixed(4),
                fixed(5),
            ];
        }
        ledger
            .map(|service| Call {
                service,
                operation: LITELLM_OP,
                path: ACTIVITY
                    .replace("{start}", &day(LEDGER_DAYS - 1))
                    .replace("{end}", &day(0)),
            })
            .into_iter()
            .chain(self.gets().iter().map(|g| Call {
                service: g.service,
                operation: g.operation,
                path: g.path.to_owned(),
            }))
            .collect()
    }

    /// The service whose login opens the read (`Auth::Session`): its GETs are
    /// made only once it hands out a session, and when it does not, the read
    /// is projected from no replies at all.
    pub const fn session(self) -> Option<Service> {
        match self {
            Self::Qbittorrent => Some(Service::Qbittorrent),
            _ => None,
        }
    }

    /// Whether the host instance answers this read
    /// (`--modules-host-reader`): Home Assistant runs on the host's own
    /// network, which no internal bridge reaches.
    pub const fn on_host(self) -> bool {
        matches!(self, Self::House)
    }

    /// The next round of GETs, from every reply so far (the fixed GETs', then
    /// each round's, in order); empty when the read is complete. Seerr looks
    /// up each shown request's title once its list is in; n8n follows its
    /// executions cursor one page at a time, as Node's loader does, until a
    /// page has none or `ai::N8N_PAGES` are read.
    pub fn follow(self, replies: &[Option<&[u8]>]) -> Vec<Call> {
        match self {
            Self::Requests if replies.len() == REQUESTS.len() => replies[2]
                .map(seerr::title_lookups)
                .unwrap_or_default()
                .into_iter()
                .flatten()
                .map(|(kind, id)| Call {
                    service: Service::Seerr,
                    operation: SEERR_OP,
                    path: format!("/api/v1/{kind}/{id}"),
                })
                .collect(),
            Self::Playing if replies.len() == PLAYING.len() => replies[0]
                .map(library::pictures)
                .unwrap_or_default()
                .into_iter()
                .flatten()
                .map(|(id, kind)| Call {
                    service: Service::Jellyfin,
                    operation: JELLYFIN_OP,
                    path: format!("/Items/{id}/Images/{kind}?maxWidth=720&quality=80"),
                })
                .collect(),
            Self::N8n => {
                let pages = &replies[N8N.len() - 1..];
                let cursor = (pages.len() < ai::N8N_PAGES)
                    .then(|| pages.last().copied().flatten())
                    .flatten()
                    .and_then(ai::n8n_cursor)
                    .filter(|c| !c.is_empty() && c.len() <= 512);
                cursor
                    .map(|c| Call {
                        service: Service::N8n,
                        operation: N8N_OP,
                        path: format!("{N8N_EXECUTIONS}&cursor={}", escape(&c)),
                    })
                    .into_iter()
                    .collect()
            }
            _ => vec![],
        }
    }

    /// The tab's projection of the replies (`None` where a GET was not
    /// answered), as the reply crossing the socket: `{data, unavailable}`,
    /// or `null` when the projection refuses (an answer too large).
    pub fn project(self, request: &Request, replies: &[Option<&[u8]>]) -> Vec<u8> {
        let r = |i: usize| replies.get(i).copied().flatten();
        let projected = match self {
            Self::Pantry => pantry::grocy(
                &super::clock::local_day(request.now, request.offset),
                std::array::from_fn(r),
            ),
            Self::Tools => home::stirling(r(0)),
            Self::Metube => downloads::metube(r(0)),
            Self::Rag => pantry::rag(r(0)),
            Self::Photos => home::immich(r(0), r(1)),
            Self::Files => home::nextcloud(r(0)),
            Self::Jellyfin => library::jellyfin(request.now, std::array::from_fn(r)),
            Self::Playing => library::films(r(0), replies.get(PLAYING.len()..).unwrap_or_default()),
            Self::Calibre => library::calibre(r(0)),
            Self::OpenWebui => open_webui::project(std::array::from_fn(r)),
            Self::Bazarr => seerr::bazarr(std::array::from_fn(r)),
            Self::Nzbget => downloads::nzbget(std::array::from_fn(r)),
            Self::Shelfmark => downloads::shelfmark(r(0)),
            Self::Requests => {
                // The titles came back for the lookups that made a call, in
                // order; the projection takes one per shown request.
                let mut answered = replies.iter().skip(REQUESTS.len()).copied();
                let titles: Vec<Option<&[u8]>> = r(2)
                    .map(seerr::title_lookups)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|l| l.and_then(|_| answered.next().flatten()))
                    .collect();
                seerr::seerr(request.now, request.offset, std::array::from_fn(r), &titles)
            }
            Self::N8n => ai::n8n(
                request.now,
                request.offset,
                replies.get(1..).unwrap_or_default(),
                r(0),
            ),
            Self::House => home::assistant(r(0), r(1)),
            // No replies: the login handed out no session (`session`).
            Self::Qbittorrent => downloads::qbittorrent(
                (replies.len() == QBITTORRENT.len()).then(|| std::array::from_fn(r)),
            ),
            Self::Gateway => gateway::litellm(request.now, request.offset, r(0), r(1), r(2)),
            Self::HermesAgent => gateway::hermes(request.now, request.offset, r(0), r(1), r(2)),
            Self::Images => registries::zot(r(0)),
            Self::Packages => registries::verdaccio(r(0)),
            Self::Sonarr | Self::Radarr => {
                let paths = library_paths();
                let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
                let app = self.arr().map_or("", |(app, _)| app);
                wanted::project(app, request.now, std::array::from_fn(r), &paths)
            }
            Self::Indexer => indexer::project(r(0), r(1), r(2), r(3)),
            Self::Routes => routes::routes(r(0)),
            Self::Subgen => routes::subgen(r(0)),
        };
        let reply = projected.unwrap_or(Value::Null);
        match serde_json::to_vec(&reply) {
            Ok(bytes) if bytes.len() <= REPLY => bytes,
            _ => b"null".to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::registry::{Binding, READS as REGISTERED};
    use super::*;
    use serde_json::json;

    /// Every GET is a registered read of its service's kind: the reader can
    /// send nothing the registry does not hold.
    #[test]
    fn every_get_is_registered() {
        for read in READS {
            assert!(!read.gets().is_empty());
            for g in read.gets() {
                let registered = REGISTERED
                    .iter()
                    .find(|r| r.operation == g.operation && r.path == g.path)
                    .unwrap_or_else(|| panic!("{read:?}: {} {}", g.operation, g.path));
                // n8n's first executions page is the cursor read without one.
                assert!(
                    registered.inputs.is_empty() || g.path == N8N_EXECUTIONS,
                    "{read:?}: typed inputs"
                );
                assert!(
                    registered.adapter.is_none()
                        || (read.session().is_some()
                            && registered.adapter == Some("qbittorrent.session.v1")),
                    "{read:?}: an adapter"
                );
                assert!(
                    matches!(registered.binding, Binding::Web | Binding::Service)
                        || (read == Read::House && registered.binding == Binding::Host)
                        || (matches!(read, Read::Gateway | Read::HermesAgent | Read::Routes)
                            && registered.binding == Binding::Gateway),
                    "{read:?}: {:?}",
                    registered.binding
                );
                assert!(g.path.starts_with('/'));
                assert!(g
                    .path
                    .bytes()
                    .all(|b| b.is_ascii_graphic() && !b"{}\"<>\\^`|".contains(&b)));
            }
        }
    }

    /// A follow-up is its registered path with checked arguments put in, and
    /// a read stops: Seerr after its titles, n8n after four pages or a page
    /// without a cursor.
    #[test]
    fn follow_ups_are_registered_paths_and_end() {
        let list: &[u8] = br#"{"results":[{"type":"tv","media":{"tmdbId":7}},{"media":{}},{"type":"movie","media":{"tmdbId":12}}]}"#;
        let first = [None, None, Some(list), None];
        let calls = Read::Requests.follow(&first);
        assert_eq!(
            calls.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(),
            ["/api/v1/tv/7", "/api/v1/movie/12"]
        );
        for c in &calls {
            assert!(REGISTERED
                .iter()
                .any(|r| r.operation == c.operation && r.path == "/api/v1/{kind}/{tmdbId}"));
        }
        let titled = [
            None,
            None,
            Some(list),
            None,
            Some(&br#"{"name":"A show","firstAirDate":"2020-01-01"}"#[..]),
            None,
        ];
        assert!(Read::Requests.follow(&titled).is_empty());
        let reply: Value = serde_json::from_slice(&Read::Requests.project(
            &Request {
                read: Read::Requests,
                now: 1_765_000_000_000,
                offset: 0,
            },
            &titled,
        ))
        .unwrap();
        let titles: Vec<&Value> = reply["data"]["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| &r["title"])
            .collect();
        assert_eq!(
            titles,
            [&json!("A show (2020)"), &json!("#0"), &json!("#12")]
        );

        let page: &[u8] = br#"{"data":[],"nextCursor":"a b/c=="}"#;
        let calls = Read::N8n.follow(&[None, Some(page)]);
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0].path,
            "/api/v1/executions?limit=250&cursor=a%20b%2Fc%3D%3D"
        );
        assert!(calls[0].path.starts_with(N8N_EXECUTIONS));
        assert!(Read::N8n
            .follow(&[None, Some(page), Some(page), Some(page), Some(page)])
            .is_empty());
        assert!(Read::N8n
            .follow(&[None, Some(br#"{"data":[]}"#)])
            .is_empty());
        assert!(Read::N8n.follow(&[None, None]).is_empty());
        assert!(Read::House.follow(&[None, None]).is_empty());
    }

    /// A ledger read asks for the box's last fourteen days first, at the
    /// registered path with its dates put in; every other read asks its
    /// fixed GETs alone. Only the gateway's OpenAPI document is cut short.
    #[test]
    fn the_ledger_is_asked_for_the_boxs_fortnight() {
        // 02:00 UTC on 2024-03-01: still the 29th at UTC−3.
        let request = Request {
            read: Read::Gateway,
            now: 1_709_258_400_000,
            offset: -3 * 3600,
        };
        for read in [Read::Gateway, Read::HermesAgent] {
            let calls = read.calls(&request);
            assert_eq!(
                calls[0].path,
                "/user/daily/activity?start_date=2024-02-16&end_date=2024-02-29&page_size=1000"
            );
            assert!(REGISTERED
                .iter()
                .any(|r| r.operation == calls[0].operation && r.path == ACTIVITY));
            assert_eq!(calls[0].service, read.gets()[0].service);
            assert_eq!(calls.len(), read.gets().len() + 1);
        }
        let pantry = Read::Pantry.calls(&request);
        assert_eq!(
            pantry.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(),
            PANTRY.iter().map(|g| g.path).collect::<Vec<_>>()
        );
        assert_eq!(Service::Litellm.head(OPENAPI), Some(gateway::OPENAPI_HEAD));
        assert_eq!(Service::Litellm.head(KEY_LIST), None);
        assert_eq!(Service::Grocy.head(OPENAPI), None);
    }

    /// An *arr read asks its library by kind and the box's next fortnight,
    /// each at its registered path, in the order the projection takes them.
    #[test]
    fn an_arr_asks_its_library_and_the_boxs_fortnight() {
        // 02:00 UTC on 2024-03-01: still the 29th at UTC−3.
        let request = Request {
            read: Read::Sonarr,
            now: 1_709_258_400_000,
            offset: -3 * 3600,
        };
        for (read, items) in [(Read::Sonarr, "series"), (Read::Radarr, "movie")] {
            let calls = read.calls(&request);
            assert_eq!(calls.len(), 8);
            assert_eq!(calls[2].path, format!("/api/v3/{items}"));
            assert_eq!(
                calls[5].path,
                "/api/v3/calendar?start=2024-02-29&end=2024-03-14&includeSeries=true"
            );
            for (c, template) in [(2, ARR_ITEMS), (5, ARR_CALENDAR)] {
                assert!(REGISTERED
                    .iter()
                    .any(|r| r.operation == calls[c].operation && r.path == template));
            }
            assert!(calls.iter().all(|c| c.service == read.gets()[0].service));
            let fixed: Vec<&str> = calls
                .iter()
                .enumerate()
                .filter(|(i, _)| ![2, 5].contains(i))
                .map(|(_, c)| c.path.as_str())
                .collect();
            assert_eq!(
                fixed,
                read.gets().iter().map(|g| g.path).collect::<Vec<_>>()
            );
        }
        let reply: Value = serde_json::from_slice(&Read::Radarr.project(
            &request,
            &[
                Some(br#"{"version":"5.1.2.3"}"#),
                Some(b"[]"),
                Some(br#"[{"monitored":true}]"#),
                None,
                None,
                None,
                None,
                Some(br#"[{"path":"/data","freeSpace":1,"totalSpace":2},{"path":"/config"}]"#),
            ],
        ))
        .unwrap();
        assert_eq!(reply["data"]["app"], "radarr");
        assert_eq!(reply["data"]["counts"]["monitored"], 1);
        assert_eq!(reply["data"]["disk"].as_array().unwrap().len(), 1);
        let indexer: Value = serde_json::from_slice(&Read::Indexer.project(
            &request,
            &[Some(br#"{"version":"1.2.3.4"}"#), Some(b"[]"), None, None],
        ))
        .unwrap();
        assert_eq!(indexer["data"]["version"], "1.2.3.4");
    }

    #[test]
    fn services_round_trip() {
        for s in SERVICES {
            assert_eq!(Service::parse(s.id()), Some(s));
        }
        assert_eq!(Service::parse("grafana"), None);
        let mut ids: Vec<_> = SERVICES.iter().map(|s| s.id()).collect();
        ids.dedup();
        assert_eq!(ids.len(), SERVICES.len());
    }

    #[test]
    fn the_routing_table_has_a_key_of_its_own() {
        // Its key may call `/model/info` alone; the ledger's and Hermes's
        // keys never read it, and it reads nothing else.
        let services = |read: Read| read.gets().iter().map(|g| g.service).collect::<Vec<_>>();
        assert_eq!(services(Read::Routes), [Service::LitellmRoutes]);
        assert_eq!(Read::Routes.gets()[0].path, "/model/info");
        assert_eq!(Service::LitellmRoutes.auth(), Auth::Bearer);
        for read in READS {
            if read != Read::Routes {
                assert!(
                    !services(read).contains(&Service::LitellmRoutes),
                    "{read:?}"
                );
            }
        }
    }

    #[test]
    fn requests_are_one_read_at_a_clock() {
        let r = Request {
            read: Read::Pantry,
            now: 1_765_000_000_000,
            offset: -3 * 3600,
        };
        let line = r.encode();
        assert_eq!(
            line,
            br#"{"read":"pantry","now":1765000000000,"offset":-10800}
"#
        );
        assert_eq!(Request::decode(&line), Some(r));
        for bad in [
            &br#"{"read":"pantry","now":1765000000000,"offset":0,"path":"/x"}"#[..],
            br#"{"read":"grafana","now":1765000000000,"offset":0}"#,
            br#"{"read":"pantry","now":5,"offset":0}"#,
            br#"{"read":"pantry","now":1765000000000,"offset":90000}"#,
            b"null",
        ] {
            assert_eq!(
                Request::decode(bad),
                None,
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
        for read in READS {
            let line = Request { read, ..r }.encode();
            assert!(line.len() <= REQUEST);
            assert_eq!(Request::decode(&line).map(|r| r.read), Some(read));
        }
    }

    #[test]
    fn no_reply_is_every_get_unavailable() {
        let request = Request {
            read: Read::Pantry,
            now: 1_709_251_200_000,
            offset: 0,
        };
        let reply: Value =
            serde_json::from_slice(&Read::Pantry.project(&request, &[None; 5])).unwrap();
        assert_eq!(
            reply["unavailable"],
            json!(["volatile", "info", "stock", "chores", "tasks"])
        );
        assert_eq!(reply["data"]["version"], Value::Null);
        let tools: Value = serde_json::from_slice(
            &Read::Tools.project(&request, &[Some(br#"{"version":"1.2.3","status":"UP"}"#)]),
        )
        .unwrap();
        assert_eq!(tools["data"], json!({"version":"1.2.3","status":"UP"}));
        let metube: Value = serde_json::from_slice(&Read::Metube.project(
            &request,
            &[Some(br#"{"queue":[{}],"pending":[],"done":[{"title":"a"},{"title":"b","status":"error"}]}"#)],
        ))
        .unwrap();
        assert_eq!(metube["data"]["queued"], 1);
        assert_eq!(metube["data"]["done"], 2);
        assert_eq!(
            metube["data"]["recent"][0],
            json!({"title":"b","status":"error"})
        );
    }

    /// The pantry's day is the box's: 02:00 UTC on 2024-03-01 is still
    /// 2024-02-29 at UTC−3, so a chore due on the 29th is not yet overdue.
    #[test]
    fn the_pantry_counts_in_the_boxs_day() {
        let chores: &[u8] = br#"[{"next_estimated_execution_time":"2024-02-29 10:00:00"}]"#;
        let at = |offset| {
            let request = Request {
                read: Read::Pantry,
                now: 1_709_258_400_000,
                offset,
            };
            let reply: Value = serde_json::from_slice(
                &Read::Pantry.project(&request, &[None, None, None, Some(chores), None]),
            )
            .unwrap();
            reply["data"]["chores"]["overdue"].clone()
        };
        assert_eq!(at(0), 1);
        assert_eq!(at(-3 * 3600), 0);
    }
}
