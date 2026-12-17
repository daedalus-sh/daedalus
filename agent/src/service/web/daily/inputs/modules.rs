//! The module tabs' service reads (waves 6.1.4 and 6.1.5), read by the
//! modules reader, `daedalus-modules` (`agent/edge/src/modules.rs`), with
//! each service's own key. The reader answers each read with the 6.1.2
//! projection of its replies (`daedalus_queries::service::reader`), whose
//! `data` are the tab's own fields as the app's loader shapes them; a fill
//! copies them into the tab, and where the tab carries the service's release
//! gap, asks the feed reader for it with the version read (`versionGap`).
//!
//! Each input is one part of one tab, and the app leaves those fields at
//! what its own failed read gives while the controller names the input
//! (`controllerInput`), as every input does (`inputs.rs`).
use super::{feed, put, without_partial, Path, Result, Spec, Value};
use anyhow::{ensure, Context};
use daedalus_queries::service::reader::{Read, Request, REPLY};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
};

/// One read, from the reader serving `socket`, which runs as the modules
/// adapter's uid (`DAEDALUS_MODULES_UID`): the projection's `data`.
pub(super) async fn read(socket: &Path, read: Read) -> Result<Value> {
    ensure!(socket.is_absolute(), "missing modules socket");
    let mut reader = UnixStream::connect(socket).await?;
    let peer = crate::service::edge::adapter_uid("MODULES");
    ensure!(
        peer.is_some() && Some(reader.peer_cred()?.uid()) == peer,
        "unexpected modules peer"
    );
    let now = chrono::Local::now();
    let request = Request {
        read,
        now: now.timestamp_millis(),
        offset: now.offset().local_minus_utc(),
    };
    reader.write_all(&request.encode()).await?;
    let mut body = Vec::new();
    reader.take(REPLY as u64 + 1).read_to_end(&mut body).await?;
    ensure!(body.len() <= REPLY, "oversized modules reply");
    let mut reply: Value = serde_json::from_slice(&body)?;
    let data = reply.get_mut("data").map(Value::take);
    data.filter(Value::is_object).context("no projection")
}

/// `versionGap` of one catalog binding, through the feed reader.
async fn gap(binding: &str, version: &Value) -> Result<Value> {
    let gap = feed(&daedalus_queries::release::wire::Request::Gap(
        daedalus_queries::release::wire::GapQuery {
            binding: binding.into(),
            running: version.as_str().map(str::to_owned),
        },
    ))
    .await?;
    Ok(without_partial(gap))
}

/// Copy the projection's `fields` into the tab under `at` (`""`: the tab's
/// own fields).
fn copy(data: &mut Value, at: &str, projection: &mut Value, fields: &[&str]) {
    for field in fields {
        let value = projection.get_mut(*field).map(Value::take);
        put(data, &format!("{at}/{field}"), value.unwrap_or(Value::Null));
    }
}

const PANTRY: &[&str] = &[
    "version",
    "releaseDate",
    "missing",
    "due",
    "overdue",
    "expired",
    "inStock",
    "chores",
    "tasks",
];

/// Health › Pantry's Grocy half (`loadPantry`): the counts, the version and
/// its gap (`versionGap('grocy/grocy')`, the `grocy` binding).
async fn pantry(data: &mut Value, socket: &Path) -> Result<()> {
    let mut p = read(socket, Read::Pantry).await?;
    let gap = gap("grocy", &p["version"]).await?;
    copy(data, "", &mut p, PANTRY);
    put(data, "/gap", gap);
    Ok(())
}

/// Home › Tools (`loadTools`): Stirling-PDF's version and status, and the
/// version's gap (the `stirling-pdf` binding).
async fn tools(data: &mut Value, socket: &Path) -> Result<()> {
    let mut p = read(socket, Read::Tools).await?;
    let gap = gap("stirling-pdf", &p["version"]).await?;
    copy(data, "", &mut p, &["version", "status"]);
    put(data, "/gap", gap);
    Ok(())
}

/// Media › Downloads' MeTube section (`loadDownloads`): its history's
/// counts and newest titles. Its version is the image's, and stays the app's.
async fn metube(data: &mut Value, socket: &Path) -> Result<()> {
    let mut p = read(socket, Read::Metube).await?;
    copy(
        data,
        "/metube",
        &mut p,
        &["queued", "pending", "done", "recent"],
    );
    Ok(())
}

/// One read whose projection lands on the tab's own fields, with the
/// version's gap from the feed reader when the tab carries one.
async fn fields(
    data: &mut Value,
    socket: &Path,
    which: Read,
    at: &str,
    fields: &[&str],
    binding: Option<&str>,
) -> Result<()> {
    let mut p = read(socket, which).await?;
    let gap = match binding {
        Some(binding) => Some(gap(binding, &p["version"]).await?),
        None => None,
    };
    copy(data, at, &mut p, fields);
    if let Some(gap) = gap {
        put(data, &format!("{at}/gap"), gap);
    }
    Ok(())
}

const PHOTOS: &[&str] = &[
    "version",
    "photos",
    "videos",
    "usageBytes",
    "usagePhotos",
    "usageVideos",
    "users",
];
const FILES: &[&str] = &[
    "version",
    "freeBytes",
    "numFiles",
    "storages",
    "users",
    "shares",
    "active",
    "db",
    "php",
    "cache",
];
const JELLYFIN: &[&str] = &[
    "version",
    "serverName",
    "pendingRestart",
    "playing",
    "counts",
    "people",
];
const CALIBRE: &[&str] = &["books", "authors", "series", "categories"];
const OPEN_WEBUI: &[&str] = &[
    "version",
    "selfLatest",
    "generating",
    "reach",
    "counts",
    "note",
];

/// AI › Consumers' Open WebUI section (`loadOpenWebUi`): what it reaches,
/// its own update check, and the version's gap. The app writes null there
/// when the module is off, and that stays.
async fn open_webui(data: &mut Value, socket: &Path) -> Result<()> {
    if !data["openWebui"].is_object() {
        return Ok(());
    }
    fields(
        data,
        socket,
        Read::OpenWebui,
        "/openWebui",
        OPEN_WEBUI,
        Some("open-webui"),
    )
    .await
}

pub(in super::super) const SPECS: &[Spec] = &[
    Spec {
        id: "health.pantry.grocy",
        module: "health",
        tab: "pantry",
        tag: "PANTRY_GROCY",
        fields: &[
            "/version",
            "/releaseDate",
            "/gap",
            "/missing",
            "/due",
            "/overdue",
            "/expired",
            "/inStock",
            "/chores",
            "/tasks",
        ],
        source: "modules+feed",
        moves: &[],
        fill: |data, path| Box::pin(pantry(data, path)),
    },
    Spec {
        id: "home.tools.stirling",
        module: "home",
        tab: "tools",
        tag: "TOOLS_STIRLING",
        fields: &["/version", "/status", "/gap"],
        source: "modules+feed",
        moves: &[],
        fill: |data, path| Box::pin(tools(data, path)),
    },
    Spec {
        id: "media.downloaders.metube",
        module: "media",
        tab: "downloaders",
        tag: "DOWNLOADS_METUBE",
        fields: &[
            "/metube/queued",
            "/metube/pending",
            "/metube/done",
            "/metube/recent",
        ],
        source: "modules",
        // A download can finish between the app's read and the reader's.
        moves: &[
            ("/metube/queued", 2.0),
            ("/metube/pending", 2.0),
            ("/metube/done", 2.0),
        ],
        fill: |data, path| Box::pin(metube(data, path)),
    },
    Spec {
        id: "health.record.rag",
        module: "health",
        tab: "record",
        tag: "RECORD_RAG",
        fields: &["/agents/rag/health"],
        source: "modules",
        // A document can be indexed between the app's read and the reader's.
        moves: &[("/agents/rag/health/chunks", 50.0)],
        fill: |data, path| {
            Box::pin(fields(
                data,
                path,
                Read::Rag,
                "/agents/rag",
                &["health"],
                None,
            ))
        },
    },
    Spec {
        id: "home.photos.immich",
        module: "home",
        tab: "photos",
        tag: "PHOTOS_IMMICH",
        fields: &[
            "/version",
            "/gap",
            "/photos",
            "/videos",
            "/usageBytes",
            "/usagePhotos",
            "/usageVideos",
            "/users",
        ],
        source: "modules+feed",
        // An upload can land between the two reads.
        moves: &[
            ("/photos", 5.0),
            ("/videos", 2.0),
            ("/usageBytes", 5e8),
            ("/usagePhotos", 5e8),
            ("/usageVideos", 5e8),
        ],
        fill: |data, path| Box::pin(fields(data, path, Read::Photos, "", PHOTOS, Some("immich"))),
    },
    Spec {
        id: "home.files.nextcloud",
        module: "home",
        tab: "files",
        tag: "FILES_NEXTCLOUD",
        fields: &[
            "/version",
            "/gap",
            "/freeBytes",
            "/numFiles",
            "/storages",
            "/users",
            "/shares",
            "/active",
            "/db",
            "/php",
            "/cache",
        ],
        source: "modules+feed",
        // Free space and the file count move with every sync.
        moves: &[
            ("/freeBytes", 5e8),
            ("/numFiles", 20.0),
            ("/php/opcacheHitRate", 1.0),
            ("/db/sizeBytes", 5e7),
        ],
        fill: |data, path| {
            Box::pin(fields(
                data,
                path,
                Read::Files,
                "",
                FILES,
                Some("nextcloud"),
            ))
        },
    },
    Spec {
        id: "media.jellyfin.server",
        module: "media",
        tab: "jellyfin",
        tag: "JELLYFIN_SERVER",
        fields: &[
            "/version",
            "/gap",
            "/serverName",
            "/pendingRestart",
            "/playing",
            "/counts",
            "/people",
        ],
        source: "modules+feed",
        moves: &[
            ("/counts/movies", 2.0),
            ("/counts/series", 2.0),
            ("/counts/episodes", 10.0),
        ],
        fill: |data, path| {
            Box::pin(fields(
                data,
                path,
                Read::Jellyfin,
                "",
                JELLYFIN,
                Some("jellyfin"),
            ))
        },
    },
    Spec {
        id: "media.calibre.stats",
        module: "media",
        tab: "calibre",
        tag: "CALIBRE_STATS",
        fields: &["/books", "/authors", "/series", "/categories"],
        source: "modules",
        moves: &[("/books", 2.0), ("/authors", 2.0), ("/series", 2.0)],
        fill: |data, path| Box::pin(fields(data, path, Read::Calibre, "", CALIBRE, None)),
    },
    Spec {
        id: "ai.consumers.open-webui",
        module: "ai",
        tab: "consumers",
        tag: "CONSUMERS_OPEN_WEBUI",
        fields: &[
            "/openWebui/version",
            "/openWebui/gap",
            "/openWebui/selfLatest",
            "/openWebui/generating",
            "/openWebui/reach",
            "/openWebui/counts",
            "/openWebui/note",
        ],
        source: "modules+feed",
        // A chat can start or end between the two reads.
        moves: &[("/openWebui/generating", 2.0)],
        fill: |data, path| Box::pin(open_webui(data, path)),
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sources_are_the_modules_reader() {
        for s in SPECS {
            assert!(["modules", "modules+feed"].contains(&s.source), "{}", s.id);
        }
    }

    #[test]
    fn a_projection_lands_on_the_tabs_fields() {
        let mut tab = json!({"tab":"downloaders","metube":{"version":"2025.01.01","queued":null}});
        let mut p = json!({"queued":1,"pending":0,"done":3,"recent":[{"title":"a","status":"finished"}],"extra":1});
        copy(
            &mut tab,
            "/metube",
            &mut p,
            &["queued", "pending", "done", "recent"],
        );
        assert_eq!(
            tab,
            json!({"tab":"downloaders","metube":{"version":"2025.01.01","queued":1,"pending":0,"done":3,
                "recent":[{"title":"a","status":"finished"}]}})
        );
        let mut tab = json!({"tab":"pantry"});
        let mut p = json!({"version":"4.5.0"});
        copy(&mut tab, "", &mut p, PANTRY);
        assert_eq!(tab["version"], "4.5.0");
        assert_eq!(tab["chores"], Value::Null);
    }

    /// Each input belongs to one tab, names its own tag, and owns fields no
    /// other input of the tab owns.
    #[test]
    fn inputs_are_distinct() {
        let all: Vec<&Spec> = super::super::SPECS.iter().chain(SPECS).collect();
        for s in SPECS {
            assert_eq!(all.iter().filter(|o| o.id == s.id).count(), 1, "{}", s.id);
            assert_eq!(
                all.iter().filter(|o| o.tag == s.tag).count(),
                1,
                "{}",
                s.tag
            );
            for f in s.fields {
                assert!(
                    !all.iter().any(|o| o.id != s.id
                        && o.module == s.module
                        && o.tab == s.tab
                        && o.fields.contains(f)),
                    "{} {f}",
                    s.id
                );
            }
        }
    }
}
