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
use daedalus_queries::service::routes;
use std::os::unix::fs::MetadataExt;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
};

/// One read, from the reader serving `socket`: the projection's `data`. The
/// container runs as the modules adapter's uid (`DAEDALUS_MODULES_UID`); the
/// host instance (`Read::on_host`) as a dynamic user, so its uid is not bound
/// ahead: it is the owner of the socket's directory, which systemd creates
/// for that unit alone, and is neither root nor this process's own
/// (`inputs/host.rs`).
pub(super) async fn read(socket: &Path, read: Read) -> Result<Value> {
    ensure!(socket.is_absolute(), "missing modules socket");
    let mut reader = UnixStream::connect(socket).await?;
    let uid = reader.peer_cred()?.uid();
    let expected = if read.on_host() {
        let dir = socket.parent().context("no modules directory")?;
        let owner = tokio::fs::metadata(dir).await?.uid();
        let own = tokio::fs::metadata("/proc/self").await?.uid();
        (owner != 0 && owner != own).then_some(owner)
    } else {
        crate::service::edge::adapter_uid("MODULES")
    };
    ensure!(
        expected.is_some() && Some(uid) == expected,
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

const SEERR: &[&str] = &["version", "selfBehind", "counts", "requests", "people"];

/// Media › Wanted's Seerr section (`loadSeerr`): its counts, the newest
/// requests with their titles (one lookup each, pooled as Node pools them),
/// who asks most, and the version's gap (the `seerr` binding). Its MCP
/// server's version is nix's, and stays the app's.
async fn seerr(data: &mut Value, socket: &Path) -> Result<()> {
    fields(data, socket, Read::Requests, "/seerr", SEERR, Some("seerr")).await
}

const N8N: &[&str] = &[
    "daily", "window", "flows", "failures", "partial", "archived",
];

/// AI › Consumers' n8n section (`loadN8n`): a fortnight of executions (the
/// cursor followed for up to four pages) against the workflow list. Its
/// version is the image's, and its URL the host's: both stay the app's, as
/// does the null it writes when the module is off. The two notes are the
/// loader's own words for the two refusals the projection reports.
async fn n8n(data: &mut Value, socket: &Path) -> Result<()> {
    if !data["n8n"].is_object() {
        return Ok(());
    }
    let mut p = read(socket, Read::N8n).await?;
    copy(data, "/n8n", &mut p, N8N);
    let refused = p["refused"].as_bool() == Some(true);
    let names = p["workflowsRefused"].as_bool() == Some(true);
    put(
        data,
        "/n8n/note",
        if refused {
            Value::from(
                "n8n refused the executions API. The key needs the execution:read scope. Make one \
                 in Settings → n8n API and put it in stacks/daedalus/service-keys.sops as N8N_API_KEY.",
            )
        } else {
            Value::Null
        },
    );
    put(
        data,
        "/n8n/nameNote",
        if names {
            Value::from(
                "The API key cannot read workflows, so these are ids and their on/off state is \
                 unknown. Re-issue it in Settings → n8n API with the workflow:read scope.",
            )
        } else {
            Value::Null
        },
    );
    Ok(())
}

const HOUSE: &[&str] = &[
    "version",
    "reachable",
    "people",
    "lightsOn",
    "lightsTotal",
    "switchesOn",
    "entities",
    "automations",
    "unavailable",
    "unavailableBy",
    "domains",
    "temperatures",
    "place",
    "integrations",
];

const SHELFMARK: &[&str] = &["jobs", "counts"];
const QBITTORRENT: &[&str] = &[
    "version",
    "reachable",
    "down",
    "up",
    "sessionDown",
    "sessionUp",
    "connection",
    "freeBytes",
    "transfers",
    "counts",
];
const BAZARR: &[&str] = &["version", "wanted", "linked", "providers", "subgen"];
const NZBGET: &[&str] = &[
    "version",
    "rate",
    "remainingBytes",
    "downloadedBytes",
    "monthBytes",
    "dayBytes",
    "paused",
    "standby",
    "uptimeSeconds",
    "downloadSeconds",
    "freeBytes",
    "servers",
    "groups",
];

const LEDGER: &[&str] = &[
    "version",
    "daily",
    "today",
    "window",
    "partial",
    "endpoints",
    "callers",
    "rejected",
    "mcp",
    "mcpServers",
];

/// The latency a row already carries, by its key: the metrics join's, when
/// the app's reply is compared after the routes filled it (`both`). In
/// `rust` the rows are the app's empty ones and carry none.
fn latencies(rows: &Value, key: impl Fn(&Value) -> String) -> Vec<(String, Value)> {
    rows.as_array()
        .into_iter()
        .flatten()
        .filter(|r| !r["latencyMs"].is_null())
        .map(|r| (key(r), r["latencyMs"].clone()))
        .collect()
}

fn carry(rows: &mut Value, from: &[(String, Value)], key: impl Fn(&Value) -> String) {
    for row in rows.as_array_mut().into_iter().flatten() {
        let k = key(row);
        if let Some((_, ms)) = from.iter().find(|(f, _)| *f == k) {
            row["latencyMs"] = ms.clone();
        }
    }
}

fn caller_name(row: &Value) -> String {
    row["name"].as_str().unwrap_or_default().to_owned()
}

fn tool_name(row: &Value) -> String {
    format!(
        "{}\u{0}{}",
        row["server"].as_str().unwrap_or_default(),
        row["tool"].as_str().unwrap_or_default()
    )
}

/// AI › Gateway's ledger (`loadLitellm`): a fortnight of LiteLLM's daily
/// activity against its live key list, the version in its OpenAPI head and
/// that version's gap (the `litellm` binding). The latency join stays the
/// metrics route's (`ai.gateway.metrics`), which fills after this input: its
/// key, `callerLinks`, is handed over only where the app left the slot for
/// it, and a latency the join already wrote is kept. The URL, the image's
/// freshness, the neighbours and the routing table stay the app's.
async fn gateway(data: &mut Value, socket: &Path) -> Result<()> {
    if data["configured"] != true {
        return Ok(());
    }
    let mut p = read(socket, Read::Gateway).await?;
    let gap = gap("litellm", &p["version"]).await?;
    let callers = latencies(&data["callers"], caller_name);
    let tools = latencies(&data["mcp"], tool_name);
    carry(&mut p["callers"], &callers, caller_name);
    carry(&mut p["mcp"], &tools, tool_name);
    let links = data["callerLinks"]
        .is_array()
        .then(|| p["callerLinks"].take());
    copy(data, "", &mut p, LEDGER);
    put(data, "/gap", gap);
    if let Some(links) = links {
        put(data, "/callerLinks", links);
    }
    Ok(())
}

/// AI › Hermes Agent's gateway card (`loadHermesAgent`): the agent's row of
/// the gateway's ledger, the window's days and its key's policy, read with a
/// key of its own. As for the Gateway tab, the row's latency is the metrics
/// route's (`ai.hermes-agent.metrics`), whose key, `callerKeys`, is handed
/// over only where the app left the slot for it.
async fn hermes_gateway(data: &mut Value, socket: &Path) -> Result<()> {
    if data["gateway"]["configured"] != true {
        return Ok(());
    }
    let mut p = read(socket, Read::HermesAgent).await?;
    let mut caller = p["caller"].take();
    let had = &data["gateway"]["caller"];
    if !caller.is_null() && had["name"] == caller["name"] && !had["latencyMs"].is_null() {
        caller["latencyMs"] = had["latencyMs"].clone();
    }
    let keys = data["callerKeys"]
        .is_array()
        .then(|| p["callerKeys"].take());
    put(
        data,
        "/gateway",
        serde_json::json!({
            "configured": true,
            "days": p["days"].take(),
            "caller": caller,
            "key": p["policy"].take(),
        }),
    );
    if let Some(keys) = keys {
        put(data, "/callerKeys", keys);
    }
    Ok(())
}

/// AI › Gateway's routing table (`loadGateway`'s `gatewayRoutes`): LiteLLM's
/// `/model/info`, every route with the node and provider the sync tagged it
/// with. A box without a gateway is the app's `configured: false`, and stays.
/// AI › Gateway reads the table only on a box with a gateway: the app's
/// `{configured: false}` is already Node's answer.
fn gateway_asks(data: &Value) -> bool {
    data["routing"]["configured"] == true
}

async fn gateway_routes(data: &mut Value, socket: &Path) -> Result<()> {
    if !gateway_asks(data) {
        return Ok(());
    }
    let routing = read(socket, Read::Routes).await?;
    put(data, "/routing", routing);
    Ok(())
}

/// What a provider's model is routed as (`routedBy`): the first route the
/// sync tagged with its machine and id, else a hand-written one that
/// forwards to its id on its host.
fn routed_by(routes: &[Value], machine: &Value, host: &str, id: &Value) -> Value {
    routes
        .iter()
        .find(|r| {
            let d = &r["daedalus"];
            if d.is_null() {
                r["upstream"]
                    .as_str()
                    .is_some_and(|u| id.as_str() == Some(routes::upstream_id(u)))
                    && r["host"].as_str() == Some(host)
            } else {
                d["node"] == *machine && d["id"] == *id
            }
        })
        .map_or(Value::Null, |r| r["alias"].clone())
}

/// `loadProviders`' reading of the routing table: each model's `routed` and
/// the chain's gateway counts.
fn apply_routes(data: &mut Value, routing: &Value) {
    let empty = vec![];
    let routes = routing["routes"].as_array().unwrap_or(&empty);
    for machine in data["machines"].as_array_mut().into_iter().flatten() {
        let host = routes::base_host(machine["base"].as_str().unwrap_or_default());
        let id = machine["machine"].clone();
        for model in machine["models"].as_array_mut().into_iter().flatten() {
            model["routed"] = routed_by(routes, &id, &host, &model["id"]);
        }
    }
    let synced = routes.iter().filter(|r| !r["daedalus"].is_null()).count();
    put(
        data,
        "/chain/gateway",
        serde_json::json!({
            "configured": true,
            "routes": routes.len(),
            "synced": synced,
            "fromConfig": routes.len() - synced,
            "error": routing["error"],
        }),
    );
}

/// The box's own row (`readSubgen`): subgen answered or not.
fn is_box_subgen(m: &Value) -> bool {
    m["machine"] == "box" && m["kind"] == "subgen"
}

/// `loadProviders`' rows from subgen's reading: the box's reachability, its
/// error, its one model's slot, and what follows from them (the chain's
/// count and the machine the picker opens on).
fn apply_subgen(data: &mut Value, answered: bool) {
    let Some(machines) = data["machines"].as_array_mut() else {
        return;
    };
    for m in machines.iter_mut().filter(|m| is_box_subgen(m)) {
        m["reachable"] = Value::Bool(answered);
        m["error"] = if answered {
            Value::Null
        } else {
            Value::from("did not answer /status")
        };
        for model in m["models"].as_array_mut().into_iter().flatten() {
            model["loaded"] = if answered {
                serde_json::json!({"device": null, "maxContext": null, "pinned": true})
            } else {
                Value::Null
            };
        }
    }
    let reachable = |m: &&Value| m["reachable"] == true;
    let count = machines.iter().filter(reachable).count();
    let pick = machines
        .iter()
        .find(|m| m["offered"] == true && m["reachable"] == true)
        .or_else(|| machines.iter().find(reachable))
        .or_else(|| machines.first())
        .map_or(Value::Null, |m| m["id"].clone());
    put(data, "/chain/providers/reachable", Value::from(count));
    put(data, "/defaultMachine", pick);
}

/// Which of the two reads AI › Providers makes: the routing table on a box
/// with a gateway, subgen's status on one that runs it.
fn providers_asks(data: &Value) -> (bool, bool) {
    (
        data["chain"]["gateway"]["configured"] == true,
        data["machines"]
            .as_array()
            .is_some_and(|m| m.iter().any(is_box_subgen)),
    )
}

/// AI › Providers' two service reads (`loadProviders`): the gateway's routing
/// table, when the box has a gateway, and this box's subgen, when it runs
/// one. Every other machine's row is what its agent reported, and stays.
async fn providers(data: &mut Value, socket: &Path) -> Result<()> {
    let (routes, subgen) = providers_asks(data);
    let routing = if routes {
        Some(read(socket, Read::Routes).await?)
    } else {
        None
    };
    let subgen = if subgen {
        let p = read(socket, Read::Subgen).await?;
        Some(p["subgen"].as_bool().context("no subgen answer")?)
    } else {
        None
    };
    apply_providers(data, routing.as_ref(), subgen);
    Ok(())
}

/// The two reads into the tab: the routing table's projection, when it was
/// asked, and whether subgen answered, when it was.
fn apply_providers(data: &mut Value, routing: Option<&Value>, subgen: Option<bool>) {
    if let Some(routing) = routing {
        apply_routes(data, routing);
    }
    if let Some(answered) = subgen {
        apply_subgen(data, answered);
    }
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
    Spec {
        id: "media.wanted.seerr",
        module: "media",
        tab: "wanted",
        tag: "WANTED_SEERR",
        fields: &[
            "/seerr/version",
            "/seerr/gap",
            "/seerr/selfBehind",
            "/seerr/counts",
            "/seerr/requests",
            "/seerr/people",
        ],
        source: "modules+feed",
        // A request can be made or move on between the two reads.
        moves: &[
            ("/seerr/counts/total", 2.0),
            ("/seerr/counts/pending", 2.0),
            ("/seerr/counts/approved", 2.0),
            ("/seerr/counts/processing", 2.0),
            ("/seerr/counts/available", 2.0),
        ],
        fill: |data, path| Box::pin(seerr(data, path)),
    },
    Spec {
        id: "ai.consumers.n8n",
        module: "ai",
        tab: "consumers",
        tag: "CONSUMERS_N8N",
        fields: &[
            "/n8n/daily",
            "/n8n/window",
            "/n8n/flows",
            "/n8n/failures",
            "/n8n/partial",
            "/n8n/archived",
            "/n8n/note",
            "/n8n/nameNote",
        ],
        source: "modules",
        // A workflow can run between the two reads.
        moves: &[
            ("/n8n/window/runs", 5.0),
            ("/n8n/window/running", 3.0),
            ("/n8n/window/failed", 2.0),
        ],
        fill: |data, path| Box::pin(n8n(data, path)),
    },
    Spec {
        id: "media.wanted.bazarr",
        module: "media",
        tab: "wanted",
        tag: "WANTED_BAZARR",
        fields: &[
            "/bazarr/version",
            "/bazarr/gap",
            "/bazarr/wanted",
            "/bazarr/linked",
            "/bazarr/providers",
            "/bazarr/subgen",
        ],
        source: "modules+feed",
        // A subtitle can be found between the two reads.
        moves: &[
            ("/bazarr/wanted/episodes", 5.0),
            ("/bazarr/wanted/movies", 3.0),
        ],
        fill: |data, path| {
            Box::pin(fields(
                data,
                path,
                Read::Bazarr,
                "/bazarr",
                BAZARR,
                Some("bazarr"),
            ))
        },
    },
    Spec {
        id: "media.downloaders.nzbget",
        module: "media",
        tab: "downloaders",
        tag: "DOWNLOADS_NZBGET",
        fields: &[
            "/nzb/version",
            "/nzb/gap",
            "/nzb/rate",
            "/nzb/remainingBytes",
            "/nzb/downloadedBytes",
            "/nzb/monthBytes",
            "/nzb/dayBytes",
            "/nzb/paused",
            "/nzb/standby",
            "/nzb/uptimeSeconds",
            "/nzb/downloadSeconds",
            "/nzb/freeBytes",
            "/nzb/servers",
            "/nzb/groups",
        ],
        source: "modules+feed",
        // A download moves every second.
        moves: &[
            ("/nzb/rate", 5e7),
            ("/nzb/remainingBytes", 5e8),
            ("/nzb/downloadedBytes", 5e8),
            ("/nzb/monthBytes", 5e8),
            ("/nzb/dayBytes", 5e8),
            ("/nzb/uptimeSeconds", 30.0),
            ("/nzb/downloadSeconds", 30.0),
            ("/nzb/freeBytes", 5e8),
        ],
        fill: |data, path| {
            Box::pin(fields(
                data,
                path,
                Read::Nzbget,
                "/nzb",
                NZBGET,
                Some("nzbget"),
            ))
        },
    },
    Spec {
        id: "media.downloaders.qbittorrent",
        module: "media",
        tab: "downloaders",
        tag: "DOWNLOADS_QBITTORRENT",
        fields: &[
            "/qbt/version",
            "/qbt/gap",
            "/qbt/reachable",
            "/qbt/down",
            "/qbt/up",
            "/qbt/sessionDown",
            "/qbt/sessionUp",
            "/qbt/connection",
            "/qbt/freeBytes",
            "/qbt/transfers",
            "/qbt/counts",
        ],
        source: "modules+feed",
        // Torrents move every second.
        moves: &[
            ("/qbt/down", 5e7),
            ("/qbt/up", 5e7),
            ("/qbt/sessionDown", 5e8),
            ("/qbt/sessionUp", 5e8),
            ("/qbt/freeBytes", 5e8),
            ("/qbt/counts/leeching", 2.0),
            ("/qbt/counts/seeding", 2.0),
            ("/qbt/counts/stalled", 2.0),
        ],
        fill: |data, path| {
            Box::pin(fields(
                data,
                path,
                Read::Qbittorrent,
                "/qbt",
                QBITTORRENT,
                Some("qbittorrent"),
            ))
        },
    },
    Spec {
        id: "media.downloaders.shelfmark",
        module: "media",
        tab: "downloaders",
        tag: "DOWNLOADS_SHELFMARK",
        fields: &["/shelfmark/jobs", "/shelfmark/counts"],
        source: "modules",
        // A book can move on between the two reads.
        moves: &[
            ("/shelfmark/counts/downloading", 2.0),
            ("/shelfmark/counts/queued", 2.0),
            ("/shelfmark/counts/done", 2.0),
        ],
        // Its version is the image's, and stays the app's, as its gap.
        fill: |data, path| {
            Box::pin(fields(
                data,
                path,
                Read::Shelfmark,
                "/shelfmark",
                SHELFMARK,
                None,
            ))
        },
    },
    Spec {
        id: "home.house.assistant",
        module: "home",
        tab: "house",
        tag: "HOUSE_ASSISTANT",
        fields: &[
            "/version",
            "/gap",
            "/reachable",
            "/people",
            "/lightsOn",
            "/lightsTotal",
            "/switchesOn",
            "/entities",
            "/automations",
            "/unavailable",
            "/unavailableBy",
            "/domains",
            "/temperatures",
            "/place",
            "/integrations",
        ],
        source: "modules+feed",
        // A light or a sensor can change between the two reads.
        moves: &[
            ("/lightsOn", 2.0),
            ("/switchesOn", 2.0),
            ("/unavailable", 3.0),
            ("/entities", 3.0),
        ],
        fill: |data, path| {
            Box::pin(fields(
                data,
                path,
                Read::House,
                "",
                HOUSE,
                Some("home-assistant"),
            ))
        },
    },
    Spec {
        id: "ai.gateway.ledger",
        module: "ai",
        tab: "gateway",
        tag: "GATEWAY_LEDGER",
        fields: &[
            "/version",
            "/gap",
            "/daily",
            "/today",
            "/window",
            "/partial",
            "/endpoints",
            "/callers",
            "/rejected",
            "/mcp",
            "/mcpServers",
            "/callerLinks",
        ],
        source: "modules+feed",
        moves: &[],
        fill: |data, path| Box::pin(gateway(data, path)),
    },
    Spec {
        id: "ai.hermes-agent.gateway",
        module: "ai",
        tab: "hermes-agent",
        tag: "HERMES_GATEWAY",
        fields: &["/gateway", "/callerKeys"],
        source: "modules",
        // Seconds since the key was last used: it runs on between the reads.
        moves: &[("/gateway/key/lastActiveAgo", 60.0)],
        fill: |data, path| Box::pin(hermes_gateway(data, path)),
    },
    // System › Registry: zot's catalog and Verdaccio's package counts (6.1.4);
    // their versions and gaps are `registry.{images,packages}.version`.
    Spec {
        id: "registry.images.catalog",
        module: "registry",
        tab: "images",
        tag: "REGISTRY_CATALOG",
        fields: &["/repositories", "/cachedRepos", "/reachable"],
        source: "modules",
        moves: &[],
        fill: |data, path| Box::pin(fields(data, path, Read::Images, "", IMAGES, None)),
    },
    Spec {
        id: "registry.packages.stats",
        module: "registry",
        tab: "packages",
        tag: "REGISTRY_STATS",
        fields: &[
            "/published",
            "/cached",
            "/versions",
            "/withTarball",
            "/multiVersion",
            "/reachable",
        ],
        source: "modules",
        // A build can cache a package between the reads.
        moves: &[
            ("/cached", 3.0),
            ("/versions", 10.0),
            ("/withTarball", 10.0),
            ("/multiVersion", 3.0),
        ],
        fill: |data, path| Box::pin(fields(data, path, Read::Packages, "", PACKAGES, None)),
    },
    // Media › Wanted's Sonarr and Radarr, and Media › Indexer's Prowlarr
    // (6.1.5). Their release gaps are the feeds' inputs.
    Spec {
        id: "media.wanted.sonarr",
        module: "media",
        tab: "wanted",
        tag: "WANTED_SONARR",
        fields: ARR_SONARR,
        source: "modules",
        moves: &[
            ("/sonarr/counts", 2.0),
            ("/sonarr/queue", 5.0),
            ("/sonarr/disk", 1e9),
        ],
        fill: |data, path| Box::pin(arr(data, path, Read::Sonarr, "/sonarr")),
    },
    Spec {
        id: "media.wanted.radarr",
        module: "media",
        tab: "wanted",
        tag: "WANTED_RADARR",
        fields: ARR_RADARR,
        source: "modules",
        moves: &[
            ("/radarr/counts", 2.0),
            ("/radarr/queue", 5.0),
            ("/radarr/disk", 1e9),
        ],
        fill: |data, path| Box::pin(arr(data, path, Read::Radarr, "/radarr")),
    },
    Spec {
        id: "media.indexer.prowlarr",
        module: "media",
        tab: "indexer",
        tag: "INDEXER_PROWLARR",
        fields: &["/version", "/health", "/counts", "/indexers"],
        source: "modules",
        // Query and grab counts run on between the reads.
        moves: &[("/indexers", 5.0)],
        fill: |data, path| Box::pin(fields(data, path, Read::Indexer, "", PROWLARR, None)),
    },
    // AI › Gateway's routing table and AI › Providers' two service reads
    // (6.1.2).
    Spec {
        id: "ai.gateway.routes",
        module: "ai",
        tab: "gateway",
        tag: "GATEWAY_ROUTES",
        fields: &["/routing"],
        source: "modules",
        moves: &[],
        fill: |data, path| Box::pin(gateway_routes(data, path)),
    },
    Spec {
        id: "ai.providers.routing",
        module: "ai",
        tab: "providers",
        tag: "PROVIDERS_ROUTING",
        fields: &[
            "/machines",
            "/chain/gateway",
            "/chain/providers/reachable",
            "/defaultMachine",
        ],
        source: "modules",
        moves: &[],
        fill: |data, path| Box::pin(providers(data, path)),
    },
];

const IMAGES: &[&str] = &["repositories", "cachedRepos", "reachable"];
const PACKAGES: &[&str] = &[
    "published",
    "cached",
    "versions",
    "withTarball",
    "multiVersion",
    "reachable",
];
const PROWLARR: &[&str] = &["version", "health", "counts", "indexers"];
const ARR: &[&str] = &[
    "app", "version", "health", "counts", "queue", "upcoming", "history", "disk",
];
const ARR_SONARR: &[&str] = &[
    "/sonarr/app",
    "/sonarr/version",
    "/sonarr/health",
    "/sonarr/counts",
    "/sonarr/queue",
    "/sonarr/upcoming",
    "/sonarr/history",
    "/sonarr/disk",
];
const ARR_RADARR: &[&str] = &[
    "/radarr/app",
    "/radarr/version",
    "/radarr/health",
    "/radarr/counts",
    "/radarr/queue",
    "/radarr/upcoming",
    "/radarr/history",
    "/radarr/disk",
];

/// One *arr's section of Media › Wanted (`loadArr`), all but its gap. The
/// app writes no section for an *arr it does not load, and none is made.
async fn arr(data: &mut Value, socket: &Path, read: Read, at: &str) -> Result<()> {
    if !data.pointer(at).is_some_and(Value::is_object) {
        return Ok(());
    }
    fields(data, socket, read, at, ARR, None).await
}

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

    /// What a fill copies is a field the projection writes, even when every
    /// GET went unanswered.
    #[test]
    fn copied_fields_are_projected() {
        const AGENT: &[&str] = &["days", "caller", "callerKeys", "policy"];
        for (read, copied, gets) in [
            (Read::Requests, SEERR, 4),
            (Read::N8n, N8N, 2),
            (Read::House, HOUSE, 2),
            (Read::Bazarr, BAZARR, 5),
            (Read::Nzbget, NZBGET, 3),
            (Read::Shelfmark, SHELFMARK, 1),
            (Read::Qbittorrent, QBITTORRENT, 0),
            (Read::Qbittorrent, QBITTORRENT, 4),
            (Read::Gateway, LEDGER, 3),
            (Read::HermesAgent, AGENT, 3),
        ] {
            let replies = vec![None; gets];
            let request = Request {
                read,
                now: 1_765_000_000_000,
                offset: 0,
            };
            let reply: Value = serde_json::from_slice(&read.project(&request, &replies)).unwrap();
            for field in copied {
                assert!(
                    reply["data"].get(*field).is_some(),
                    "{read:?}: {field} in {reply}"
                );
            }
        }
        let reply: Value = serde_json::from_slice(&Read::N8n.project(
            &Request {
                read: Read::N8n,
                now: 1_765_000_000_000,
                offset: 0,
            },
            &[None, None],
        ))
        .unwrap();
        assert_eq!(reply["data"]["refused"], true);
    }

    /// A latency the metrics join already wrote is kept on the row of the
    /// same name (or server and tool); a row it never saw stays null.
    #[test]
    fn latencies_carry_by_row() {
        let had = json!([{"name":"a","latencyMs":12.5},{"name":"b","latencyMs":null}]);
        let mut rows = json!([{"name":"b","latencyMs":null},{"name":"a","latencyMs":null},{"name":"c","latencyMs":null}]);
        carry(&mut rows, &latencies(&had, caller_name), caller_name);
        assert_eq!(
            rows,
            json!([{"name":"b","latencyMs":null},{"name":"a","latencyMs":12.5},{"name":"c","latencyMs":null}])
        );
        let had = json!([{"server":"x","tool":"y","latencyMs":3}]);
        let mut rows = json!([{"server":"x","tool":"y","latencyMs":null},{"server":"x/y","tool":"","latencyMs":null}]);
        carry(&mut rows, &latencies(&had, tool_name), tool_name);
        assert_eq!(rows[0]["latencyMs"], 3);
        assert!(rows[1]["latencyMs"].is_null());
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

    /// AI › Gateway's and AI › Providers' reads against Node's loaders
    /// (`fixtures/routing.json`, frozen: its recorder, the app's
    /// `modules/ai/data/routing-parity.test.ts`, went with Node's reads in
    /// 6.1.6, `git show f5ec0709:app/src/modules/ai/data/routing-parity.test.ts`):
    /// the tab as the app leaves
    /// it, filled through the reader's own projection of the same replies,
    /// is the tab as Node reads it, whole.
    #[test]
    fn routing_matches_node() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("fixtures/routing.json")).unwrap();
        assert!(cases.len() >= 30);
        let request = |read| Request {
            read,
            now: 1_797_519_600_000,
            offset: 0,
        };
        // The reader keeps a body only for a 200 (`daedalus-modules`).
        let body = |reply: &Value| -> Option<Vec<u8>> {
            (reply["status"] == 200).then(|| reply["body"].as_str().unwrap().as_bytes().to_vec())
        };
        let project = |read: Read, reply: &Value| -> Value {
            let b = body(reply);
            let bytes = read.project(&request(read), &[b.as_deref()]);
            let mut v: Value = serde_json::from_slice(&bytes).unwrap();
            v["data"].take()
        };
        let mut failures = vec![];
        for case in &cases {
            let mut data = case["baseline"].clone();
            match case["tab"].as_str().unwrap() {
                "gateway" => {
                    if gateway_asks(&data) {
                        let routing = project(Read::Routes, &case["modelInfo"]);
                        put(&mut data, "/routing", routing);
                    }
                }
                _ => {
                    let (routes, subgen) = providers_asks(&data);
                    let routing = routes.then(|| project(Read::Routes, &case["modelInfo"]));
                    let answered = subgen.then(|| {
                        project(Read::Subgen, &case["subgen"])["subgen"]
                            .as_bool()
                            .unwrap()
                    });
                    apply_providers(&mut data, routing.as_ref(), answered);
                }
            }
            if data != case["expected"] {
                failures.push(format!(
                    "{}\nfilled   {data}\nexpected {}",
                    case["name"], case["expected"]
                ));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    }
}
