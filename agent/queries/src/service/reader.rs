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
use super::{downloads, home, library, open_webui, pantry, seerr};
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
}

pub const SERVICES: [Service; 13] = [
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
        }
    }
    pub fn parse(id: &str) -> Option<Self> {
        SERVICES.into_iter().find(|s| s.id() == id)
    }
    /// The credential, as Node's loader sends it (`app/src/modules/*/data`).
    pub const fn auth(self) -> Auth {
        match self {
            Self::Grocy => Auth::Header("grocy-api-key"),
            Self::Immich | Self::Bazarr => Auth::Header("x-api-key"),
            Self::OpenWebui => Auth::Bearer,
            Self::CalibreWeb => Auth::Basic,
            Self::Jellyfin => Auth::MediaBrowser,
            Self::Nextcloud => Auth::NextcloudToken,
            Self::StirlingPdf
            | Self::Metube
            | Self::GetbasedRag
            | Self::Subgen
            | Self::Nzbget
            | Self::Shelfmark => Auth::None,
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
}

pub const READS: [Read; 12] = [
    Read::Pantry,
    Read::Tools,
    Read::Metube,
    Read::Rag,
    Read::Photos,
    Read::Files,
    Read::Jellyfin,
    Read::Calibre,
    Read::OpenWebui,
    Read::Bazarr,
    Read::Nzbget,
    Read::Shelfmark,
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
            Self::Calibre => &CALIBRE,
            Self::OpenWebui => &OPEN_WEBUI,
            Self::Bazarr => &BAZARR,
            Self::Nzbget => &NZBGET,
            Self::Shelfmark => &SHELFMARK,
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
            Self::Calibre => library::calibre(r(0)),
            Self::OpenWebui => open_webui::project(std::array::from_fn(r)),
            Self::Bazarr => seerr::bazarr(std::array::from_fn(r)),
            Self::Nzbget => downloads::nzbget(std::array::from_fn(r)),
            Self::Shelfmark => downloads::shelfmark(r(0)),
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
                assert!(registered.inputs.is_empty(), "{read:?}: typed inputs");
                assert!(registered.adapter.is_none(), "{read:?}: an adapter");
                assert!(
                    matches!(registered.binding, Binding::Web | Binding::Service),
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
