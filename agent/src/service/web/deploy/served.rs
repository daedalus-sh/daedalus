//! The deploy platform's three image routes and the workspace icon export,
//! the controller's since 6.8.6 (Node's `routes/api.app-icon.$name.ts`,
//! `api.deploy-shot.$name.ts`, `api.shot-run.$run.$file.ts` and
//! `host/workspace-icons.ts` are gone).
//!
//! What each route answers is `daedalus_deploy::icons`'; here are its
//! sources (the owned ledger's apps, the box's identity, the off-box list,
//! the shotter archive) and the gate Node's request middleware was: a
//! signed-in browser, or the reader token on a GET.
use std::path::PathBuf;
use std::sync::Mutex;
use std::thread;
use std::time::Instant;

use daedalus_controller_core::operations::Access;
use daedalus_deploy::apps::{App, Site};
use daedalus_deploy::icons::{self, ExportHost, ExternalSite, IconRouteHost, Served, Workspace};
use daedalus_deploy::ojson::OJson;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::{header, HeaderMap, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::UnixStream;
use tokio::time::{timeout, Duration};

use super::super::{access, full, refuse, sole, Body, Web};
use super::{files, reader, reader::Reader, sites};

/// Which of the three routes a path is, with its parts.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::service::web) enum Image<'a> {
    AppIcon(&'a str),
    DeployShot(&'a str),
    ShotRun(&'a str, &'a str),
}

/// The route a GET path names, or None for every other path. A part that
/// fails its pattern is still the route's: it answers 404, as Node did.
pub(in crate::service::web) fn route(path: &str) -> Option<Image<'_>> {
    let one = |rest: &'static str| {
        path.strip_prefix(rest)
            .filter(|p| !p.is_empty() && !p.contains('/'))
    };
    if let Some(name) = one("/api/app-icon/") {
        return Some(Image::AppIcon(name));
    }
    if let Some(name) = one("/api/deploy-shot/") {
        return Some(Image::DeployShot(name));
    }
    let rest = path.strip_prefix("/api/shot-run/")?;
    let (run, file) = rest.split_once('/')?;
    (!run.is_empty() && !file.is_empty() && !file.contains('/'))
        .then_some(Image::ShotRun(run, file))
}

/// `GET` one of the three: the gate first, then the bytes or a plain 404
/// (an `<img>` is asking; a JSON not-found would be decoded as an image).
pub(in crate::service::web) async fn serve(
    web: &Web,
    headers: &HeaderMap,
    reader_request: bool,
    image: Image<'_>,
) -> anyhow::Result<Response<Body>> {
    if !admitted(web, headers, reader_request).await? {
        return Ok(refuse(if reader_request {
            StatusCode::FORBIDDEN
        } else {
            StatusCode::UNAUTHORIZED
        }));
    }
    let served = match image {
        Image::AppIcon(name) => {
            let name = name.to_owned();
            tokio::task::spawn_blocking(move || icon(&name)).await?
        }
        Image::DeployShot(name) => icons::serve_shot(
            shotter().and_then(|dir| icons::deploy_shot_path(&dir, name)),
            true,
        ),
        Image::ShotRun(run, file) => icons::serve_shot(
            shotter().and_then(|dir| icons::shot_run_path(&dir, run, file)),
            false,
        ),
    };
    let mut response = Response::builder().status(served.status);
    if served.status != 200 {
        response = response.header(header::CACHE_CONTROL, "no-store");
    }
    for (name, value) in served.headers {
        response = response.header(name, value);
    }
    Ok(response.body(full(served.body))?)
}

fn shotter() -> Option<PathBuf> {
    files::path("DAEDALUS_DEPLOY_SHOTTER")
}

/// Node's request gate for these paths: a GET with the reader token, or a
/// signed-in browser (any role: the gate asked `signedIn`, nothing more).
/// The controller's own session decides first; without one, Node's
/// bootstrap answers, as it does for every page.
async fn admitted(web: &Web, headers: &HeaderMap, reader_request: bool) -> anyhow::Result<bool> {
    if reader_request && web.access.as_ref().is_some_and(|gate| gate.sole()) {
        return Ok(sole::reader(headers));
    }
    if !reader_request {
        if let Some(gate) = &web.access {
            match gate.decide(headers, Access::SignIn).await? {
                access::Decision::Allowed { .. } => return Ok(true),
                access::Decision::Denied => return Ok(false),
                // The legacy sign-in is off (6.4.5): nobody else to ask.
                access::Decision::Absent if gate.sole() => return Ok(false),
                access::Decision::Absent => {}
            }
        }
    }
    Ok(legacy_admits(web, headers, reader_request).await)
}

/// Node's bootstrap with the browser's identity alone: 200 for the reader
/// token (which only Node holds) and `signedIn: true` for a session.
async fn legacy_admits(web: &Web, h: &HeaderMap, reader_request: bool) -> bool {
    let mut identity = HeaderMap::new();
    let names: &[&str] = if reader_request {
        &["host", "x-reader-token", "user-agent"]
    } else {
        &["host", "cookie", "x-proxy-proof", "user-agent"]
    };
    for name in names {
        for v in h.get_all(*name) {
            if *name == "cookie" && web.access.is_some() {
                if let Some(v) = access::without_ours(v) {
                    identity.append(*name, v);
                }
            } else {
                identity.append(*name, v.clone());
            }
        }
    }
    let (Ok(host), Ok(revision)) = (web.host.parse(), web.revision.parse()) else {
        return false;
    };
    identity.insert("x-forwarded-host", host);
    identity.insert(
        "x-forwarded-proto",
        header::HeaderValue::from_static("https"),
    );
    identity.insert("x-controller-revision", revision);
    let legacy = web.legacy.clone();
    timeout(Duration::from_secs(3), async move {
        let mut req = Request::get("/api/controller/bootstrap")
            .body(Full::new(Bytes::new()))
            .ok()?;
        *req.headers_mut() = identity;
        crate::service::legacy_calls::record(crate::service::legacy_calls::AUTHORIZE, "image");
        let socket = UnixStream::connect(&legacy).await.ok()?;
        if Some(socket.peer_cred().ok()?.uid()) != crate::os::own_uid() {
            return None;
        }
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(socket))
            .await
            .ok()?;
        tokio::spawn(async move {
            let _ = timeout(Duration::from_secs(3), conn).await;
        });
        let response = sender.send_request(req).await.ok()?;
        if response.status() != StatusCode::OK {
            return None;
        }
        let bytes = Limited::new(response.into_body(), 64 * 1024)
            .collect()
            .await
            .ok()?
            .to_bytes();
        let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        Some(reader_request || v.get("signedIn") == Some(&serde_json::Value::Bool(true)))
    })
    .await
    .ok()
    .flatten()
    .unwrap_or(false)
}

/// The owned ledger's apps, by name; empty when it cannot be read.
fn apps() -> Vec<App> {
    let Some(door) = crate::service::deploy::door() else {
        return Vec::new();
    };
    match door.copy() {
        Ok(Some(copy)) => copy.apps,
        Ok(None) => Vec::new(),
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "deploy icons: apps unread");
            Vec::new()
        }
    }
}

/// How long a page's icons share one read of the apps.
const APPS_FOR: Duration = Duration::from_secs(5);

/// One read of the apps, held for `APPS_FOR`: a page asks for fifteen icons,
/// and the icons themselves are remembered already. Callers that find none
/// wait for the one reading. An empty answer is not kept: it may be a store
/// that did not answer.
#[derive(Default)]
struct SharedApps(Mutex<Option<(Instant, Vec<App>)>>);

impl SharedApps {
    fn get(&self, read: impl FnOnce() -> Vec<App>) -> Vec<App> {
        let mut held = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((_, apps)) = held.as_ref().filter(|(at, _)| at.elapsed() < APPS_FOR) {
            return apps.clone();
        }
        let apps = read();
        *held = (!apps.is_empty()).then(|| (Instant::now(), apps.clone()));
        apps
    }
}

static APPS: SharedApps = SharedApps(Mutex::new(None));

/// The sources both the route and the export read, over the icon reader.
struct Sources {
    reader: Reader,
    apps: Option<Vec<App>>,
}

impl Sources {
    fn new() -> Self {
        Self {
            reader: Reader::new(),
            apps: None,
        }
    }
    fn all_apps(&mut self) -> &[App] {
        self.apps.get_or_insert_with(|| APPS.get(apps))
    }
}

impl icons::IconHost for Sources {
    fn get_all(&mut self, urls: &[String]) -> Vec<Option<icons::Fetched>> {
        self.reader.get_all(urls)
    }
    fn remembered(&mut self, key: &str) -> Option<Option<icons::Icon>> {
        self.reader.remembered(key)
    }
    fn remember(&mut self, key: &str, icon: Option<icons::Icon>) {
        self.reader.remember(key, icon)
    }
}

impl IconRouteHost for Sources {
    fn app(&mut self, name: &str) -> Option<App> {
        self.all_apps().iter().find(|a| a.name == name).cloned()
    }
    fn site(&mut self) -> Site {
        super::site()
    }
    fn external_host(&mut self, id: &str) -> Option<String> {
        sites::cached()
            .sites
            .into_iter()
            .find(|s| s.id == id)
            .map(|s| s.host)
    }
}

impl ExportHost for Sources {
    fn workspaces(&mut self) -> Option<Vec<Workspace>> {
        let data = files::snapshot(files::path("DAEDALUS_DEPLOY_WORKSPACES"), &[1.0])?;
        let (_, list) = files::decode_workspaces(&data)?;
        Some(
            list.iter()
                .filter_map(|w| {
                    Some(Workspace {
                        name: files::str_of(w.get("name"))?.to_owned(),
                        remote: match w.get("remote") {
                            Some(OJson::String(r)) => Some(r.clone()),
                            _ => None,
                        },
                    })
                })
                .collect(),
        )
    }
    fn apps(&mut self) -> Vec<App> {
        self.all_apps().to_vec()
    }
    fn site(&mut self) -> Site {
        super::site()
    }
    fn external(&mut self) -> Vec<ExternalSite> {
        sites::cached()
            .sites
            .into_iter()
            .map(|s| ExternalSite {
                id: s.id,
                host: s.host,
                repo: s.repo,
            })
            .collect()
    }
}

/// `GET /api/app-icon/$name`; no icon without the reader.
fn icon(name: &str) -> Served {
    if !reader::configured() {
        return Served::miss();
    }
    icons::app_icon_route(&mut Sources::new(), name)
}

/// The quarter-hour export to the session host (`workspaces.icon`): one
/// thread, started once, when nix names the directory and the reader runs.
pub(in crate::service) fn start_export() {
    let Some(dir) = files::path("DAEDALUS_DEPLOY_WORKSPACE_ICONS") else {
        return;
    };
    if !reader::configured() {
        return;
    }
    let spawned = thread::Builder::new()
        .name("deploy-icons".into())
        .spawn(move || loop {
            match icons::export_once(&mut Sources::new(), &dir) {
                Ok(Some(w)) if !w.written.is_empty() || !w.removed.is_empty() => {
                    tracing::info!(
                        written = w.written.len(),
                        removed = w.removed.len(),
                        "workspace icons exported"
                    );
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "workspace icon export"),
            }
            thread::sleep(icons::EXPORT_EVERY);
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "workspace icon export not started");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_of_icons_reads_the_apps_once() {
        let app: App = serde_json::from_value(serde_json::json!({
            "id": "1", "name": "iris", "stage": "live", "awaitingImage": false, "managedInNix": false,
            "sourceMode": "github", "deployEnable": true, "image": null, "hostname": null,
            "postgres": false, "objectStorage": false, "litellm": false, "prometheus": false,
            "mail": false, "authMode": "none", "authHealthPath": null, "authIsolated": false,
            "authAllowedGroups": null, "authBypassRule": null, "egressContainer": null,
            "egressHostPort": null, "limitCpus": null, "limitMemoryMb": null, "limitPids": null,
            "description": "", "notes": null, "githubRepoId": null, "buildStrategy": "railpack",
            "buildPublish": "latest", "railpackEnv": {}, "buildOnBox": true, "updatedAt": "",
            "envVars": [], "tasks": []
        })).unwrap();
        let shared = SharedApps::default();
        let mut reads = 0;
        // Nothing read is asked again; an answer is shared.
        for answer in [vec![], vec![app.clone()], vec![], vec![]] {
            shared.get(|| {
                reads += 1;
                answer
            });
        }
        assert_eq!(reads, 2);
        assert_eq!(shared.get(|| unreachable!()), [app]);
    }

    #[test]
    fn the_three_routes_and_nothing_else() {
        assert_eq!(route("/api/app-icon/iris"), Some(Image::AppIcon("iris")));
        assert_eq!(
            route("/api/deploy-shot/iris"),
            Some(Image::DeployShot("iris"))
        );
        assert_eq!(
            route("/api/shot-run/20261220-101500-a/1.png"),
            Some(Image::ShotRun("20261220-101500-a", "1.png"))
        );
        for no in [
            "/api/app-icon/",
            "/api/app-icon/a/b",
            "/api/deploy-shot/",
            "/api/shot-run/run",
            "/api/shot-run/run/",
            "/api/shot-run/run/a/b.png",
            "/api/app-icons/iris",
            "/apps/iris",
        ] {
            assert_eq!(route(no), None, "{no}");
        }
    }
}
