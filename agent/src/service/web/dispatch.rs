//! Who serves each migrating operation, and the live reload of that table.
//!
//! The controller starts with the generation's table (`DAEDALUS_DISPATCH`,
//! the `site/dispatch.json` the last Apply built) and then follows the
//! checkout's `site/dispatch.json` (`DAEDALUS_CONTROLLER_SITE`) as committed at
//! its HEAD, never the working file: every [`POLL`] it reads the committed
//! blob and, when its bytes changed, validates it exactly as at start and swaps the
//! table in one step (`State::live`: a request reads one snapshot for its
//! route and its owner). Any error keeps the table in force and is reported.
//!
//! What the running generation cannot serve yet waits for the next Apply
//! and shows as pending: a tab input (its reader socket is set up by the
//! Apply), and a browser operation whose handler needs a part the Apply
//! starts (the Updates reads need the `daedalus-feeds` container). An id the
//! generation keeps but no enabled module provides
//! (`DAEDALUS_DISPATCH_INACTIVE`, from `nix/stacks/daedalus/dispatch.nix`)
//! is inactive: kept in the file, flagged, never applied.
//!
//! `GET /api/dispatch` (administrators only) shows the result: per id the
//! owner in force, the one the file asks for, whether that change is
//! pending, and why. Ids and owners only: never an input, a value or a
//! comparison's payload.
use super::*;
use daedalus_controller_core::operations::{
    default_dispatch, parse_dispatch, rust_only, Dispatch, DispatchTable, RUST_BROWSER,
};
use hyper::http::request::Parts;
use serde::Serialize;
use serde_json::value::RawValue;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, RwLock};

/// How often the checkout's file is read.
pub(super) const POLL: Duration = Duration::from_secs(5);

/// The table in force and the catalog assigned from it.
pub(super) struct Live {
    pub(super) catalog: Catalog,
    pub(super) table: DispatchTable,
}

/// The last read of the checkout's file, and what came of it.
#[derive(Default)]
struct Read {
    /// The bytes last read (None: no file), to see a change.
    bytes: Option<Option<Vec<u8>>>,
    /// What the file asks for, or why it could not be read.
    requested: Option<Result<DispatchTable, String>>,
    /// Why the last change was not applied, if it was not.
    error: Option<String>,
}

pub(super) struct State {
    live: RwLock<Arc<Live>>,
    /// The generation's table: what the last Apply set up.
    applied: DispatchTable,
    /// Ids the generation keeps but no enabled module provides.
    inactive: BTreeSet<String>,
    read: Mutex<Read>,
}

impl State {
    /// The generation's table, refused as a whole at start when the
    /// controller cannot serve it as asked.
    pub(super) fn start(raw: &str, inactive: &str) -> Result<Self> {
        let mut catalog = Catalog::load().map_err(anyhow::Error::msg)?;
        let table = assign_dispatch(&mut catalog, raw)?;
        let inactive = if inactive.is_empty() {
            BTreeSet::new()
        } else {
            serde_json::from_str(inactive).context("DAEDALUS_DISPATCH_INACTIVE")?
        };
        Ok(Self {
            live: RwLock::new(Arc::new(Live {
                catalog,
                table: table.clone(),
            })),
            applied: table,
            inactive,
            read: Mutex::default(),
        })
    }
    /// One snapshot of the table in force.
    pub(super) fn live(&self) -> Arc<Live> {
        self.live.read().unwrap().clone()
    }
    /// The checkout's file as just read. Unchanged bytes do nothing;
    /// changed ones are validated and, if they pass, swapped in.
    pub(super) fn reload(
        &self,
        bytes: Option<Vec<u8>>,
        ready: impl Fn(&str) -> bool,
    ) -> Result<(), String> {
        let mut read = self.read.lock().unwrap();
        if read.bytes.as_ref() == Some(&bytes) {
            return Ok(());
        }
        let requested = parse_file(bytes.as_deref());
        read.bytes = Some(bytes);
        read.requested = Some(requested.clone());
        let result = requested.and_then(|table| self.apply(&table, ready));
        read.error = result.as_ref().err().cloned();
        result
    }
    fn apply(&self, requested: &DispatchTable, ready: impl Fn(&str) -> bool) -> Result<(), String> {
        let has_handler = super::has_handler;
        // Exactly the start's check, on the whole file.
        let mut catalog = Catalog::load()?;
        catalog
            .assign(requested, has_handler)
            .map_err(|e| format!("site/dispatch.json: {e}"))?;
        // What the generation cannot serve yet keeps its owner in force: an
        // input always (its owner is the Apply's), an inactive id, and an
        // operation whose handler lacks its part.
        let current = self.live();
        let mut table = DispatchTable::new();
        for id in self
            .applied
            .keys()
            .chain(current.table.keys())
            .chain(requested.keys())
        {
            let asked = requested
                .get(id)
                .copied()
                .unwrap_or_else(|| default_dispatch(id));
            let browser = catalog.lookup(&Endpoint::Browser, id).is_some()
                || id
                    .strip_prefix("mcp.")
                    .is_some_and(|tool| catalog.mcp_tool(tool).is_some())
                || id
                    .strip_prefix("phone.")
                    .is_some_and(|op| !catalog.phone_routes(op).is_empty());
            let live =
                // An MCP tool has no owner but Rust to fall back to (6.9.5).
                if !self.inactive.contains(id)
                    && browser
                    && (asked == Dispatch::Node || id.starts_with("mcp.") || ready(id))
                {
                    asked
                } else {
                    current
                        .table
                        .get(id)
                        .copied()
                        .unwrap_or_else(|| default_dispatch(id))
                };
            table.insert(id.clone(), live);
        }
        let mut catalog = Catalog::load()?;
        catalog
            .assign(&table, has_handler)
            .map_err(|e| format!("site/dispatch.json: {e}"))?;
        let mut live = self.live.write().unwrap();
        if live.table != table {
            tracing::info!(operations = table.len(), "dispatch reloaded");
        }
        *live = Arc::new(Live { catalog, table });
        Ok(())
    }
}

/// Whether the running generation has what the operation's handler reads:
/// the Updates reads need the feed reader the Apply starts with them.
pub(super) fn ready(handlers: &operations::Context, id: &str) -> bool {
    match id {
        "updates.changelog" | "updates.nixos_release" => handlers.feeds.is_some(),
        _ => true,
    }
}

/// Reads the committed file every [`POLL`] and reloads on a change. An
/// error is logged once per change of the file and kept for the view.
/// Without a site directory or a git binary (`DAEDALUS_GIT`) the
/// generation's table stays in force.
pub(super) async fn watch(web: Arc<Web>) {
    let Some(git) = env::var_os("DAEDALUS_GIT").map(PathBuf::from) else {
        tracing::warn!("no DAEDALUS_GIT: site/dispatch.json is not followed live");
        return;
    };
    loop {
        poll(&web, &git).await;
        tokio::time::sleep(POLL).await;
    }
}

/// One poll: the committed bytes, and a reload when they changed.
pub(super) async fn poll(web: &Web, git: &Path) {
    let Some(site) = web.site.clone() else {
        return;
    };
    let git = git.to_owned();
    let Ok(Some(bytes)) = tokio::task::spawn_blocking(move || committed(&git, &site)).await else {
        return;
    };
    let handlers = &web.handlers;
    if let Err(error) = web.dispatch.reload(bytes, |id| ready(handlers, id)) {
        tracing::warn!(%error, "site/dispatch.json not applied; the table in force stays");
    }
}

/// The largest file read; a larger one is an error, as at evaluation.
const LIMIT: usize = 256 * 1024;

/// `dispatch.json` as committed at the checkout's HEAD, never the working
/// file: an edit not yet committed is not what the next Apply builds from
/// the history, and is not applied. Some(None) when HEAD has no such file
/// (the empty table); None when git could not answer (skipped, asked again
/// at the next poll, never taken for an empty table). One `git cat-file
/// --batch` (plain git, as the checkout's owner), nothing written: no
/// optional locks, no system or global configuration.
pub(super) fn committed(git: &Path, site: &Path) -> Option<Option<Vec<u8>>> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(git)
        .args([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "cat-file",
            "--batch",
        ])
        .current_dir(site)
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // `./` is relative to the site directory, wherever the checkout is.
    child
        .stdin
        .take()?
        .write_all(b"HEAD:./dispatch.json\n")
        .ok()?;
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = out.stdout;
    let end = text.iter().position(|&b| b == b'\n')?;
    let header = std::str::from_utf8(&text[..end]).ok()?;
    if header.ends_with(" missing") {
        return Some(None);
    }
    let mut fields = header.split(' ');
    let (_, kind, size) = (fields.next()?, fields.next()?, fields.next()?);
    let size: usize = size.parse().ok()?;
    if kind != "blob" || size > LIMIT || text.len() < end + 1 + size {
        return None;
    }
    Some(Some(text[end + 1..end + 1 + size].to_vec()))
}

/// The checkout's `site/dispatch.json`. No file is the empty table.
fn parse_file(bytes: Option<&[u8]>) -> Result<DispatchTable, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields, rename_all = "camelCase")]
    struct File {
        managed_by: String,
        version: u32,
        operations: Box<RawValue>,
    }
    let Some(bytes) = bytes else {
        return Ok(DispatchTable::new());
    };
    let file: File =
        serde_json::from_slice(bytes).map_err(|_| "site/dispatch.json is invalid".to_owned())?;
    if file.managed_by != "daedalus" || file.version != 1 {
        return Err("site/dispatch.json has an unknown version".into());
    }
    parse_dispatch(file.operations.get()).map_err(|e| format!("site/dispatch.json: {e}"))
}

/// A file's bytes as the watcher parses them.
#[cfg(test)]
pub(super) fn requested(bytes: Option<&[u8]>) -> Result<DispatchTable, String> {
    parse_file(bytes)
}

#[derive(Debug, PartialEq, Serialize)]
pub(super) struct Row {
    id: String,
    effective: Dispatch,
    /// None when the checkout's file cannot be read.
    requested: Option<Dispatch>,
    pending: bool,
    /// No enabled module provides this input: kept, never applied.
    inactive: bool,
    reason: String,
    /// The `both` verdicts counted since the controller started, by word
    /// (`service::comparisons`): absent until a first comparison ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    verdicts: Option<BTreeMap<&'static str, u64>>,
}
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct View {
    version: u32,
    /// Why the checkout's file could not be read, if it could not.
    requested_error: Option<String>,
    /// Why the file's last change was not applied, if it was not.
    reload_error: Option<String>,
    operations: Vec<Row>,
}

pub(super) async fn handle(web: &Web, parts: Parts) -> Result<Response<Body>> {
    let h = &parts.headers;
    if parts.uri.query().is_some()
        || h.contains_key("x-reader-token")
        || h.contains_key(header::AUTHORIZATION)
        || !h.contains_key("x-proxy-proof")
        || !h.contains_key(header::COOKIE)
    {
        return Ok(refuse(StatusCode::FORBIDDEN));
    }
    // Our session's owner with the legacy sign-in off (6.4.5); Node's
    // bootstrap before.
    let owner = match web.access.as_ref().filter(|gate| gate.sole()) {
        Some(gate) => gate.owner(h).await?,
        None => viewer::administrator(web.legacy.clone(), viewer::identity(web, h)?).await,
    };
    if owner.is_none() {
        return Ok(refuse(StatusCode::FORBIDDEN));
    }
    let body = serde_json::to_vec(&view(web))?;
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONTENT_LENGTH, body.len())
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        .body(full(body))?)
}

pub(super) fn view(web: &Web) -> View {
    let state = &web.dispatch;
    let live = state.live();
    let read = state.read.lock().unwrap();
    let (table, requested_error) = match &read.requested {
        Some(Ok(table)) => (Some(table), None),
        Some(Err(e)) => (None, Some(e.clone())),
        None if web.site.is_none() => (None, Some("no site directory".into())),
        None => (
            None,
            Some("site/dispatch.json has not been read yet".into()),
        ),
    };
    let mut ids: BTreeSet<&String> = live.table.keys().collect();
    ids.extend(table.iter().flat_map(|t| t.keys()));
    ids.extend(state.inactive.iter());
    // The operations whose app handler is gone are listed even when the file
    // leaves them out: the controller serves them all the same.
    let only: Vec<String> = serde_json::from_str(RUST_BROWSER).unwrap_or_default();
    ids.extend(only.iter());
    let operations = ids
        .into_iter()
        .map(|id| {
            let listed = live.table.get(id).copied();
            let effective = listed.unwrap_or_else(|| default_dispatch(id));
            let requested =
                table.map(|t| t.get(id).copied().unwrap_or_else(|| default_dispatch(id)));
            let inactive = state.inactive.contains(id);
            let pending = !inactive && requested.is_some_and(|r| r != effective);
            let operation = live.catalog.lookup(&Endpoint::Browser, id).is_some();
            let mut reason = match (effective, operation) {
                _ if inactive => "No enabled module provides this input: kept in \
                     site/dispatch.json, not applied."
                    .to_owned(),
                _ if listed.is_none() && rust_only(id) => "Not in site/dispatch.json: the app's \
                     handler is gone, so the controller's Rust handler serves it."
                    .to_owned(),
                _ if listed.is_none() => "Not in site/dispatch.json: the app serves it.".to_owned(),
                (Dispatch::Node, true) => "The app serves it.".into(),
                (Dispatch::Node, false) => "The app computes this input.".into(),
                (Dispatch::Rust, true) => {
                    "The controller's Rust handler serves it; the app authorizes each request."
                        .into()
                }
                (Dispatch::Rust, false) => {
                    "The controller fills this input inside the app's reply.".into()
                }
                (Dispatch::Both, _) => "The app serves it; the controller runs its Rust handler \
                     on the same input and logs whether the two replies match."
                    .into(),
            };
            if let Some(r) = requested.filter(|_| pending) {
                let why = if read.error.is_some() {
                    "not applied: see the reload error"
                } else if !operation {
                    "an input's reader is set up by an Apply: pending until the next one"
                } else {
                    "it needs a part the next Apply starts: pending until then"
                };
                reason.push_str(&format!(" site/dispatch.json asks for {}; {why}.", name(r)));
            }
            Row {
                id: id.clone(),
                effective,
                requested,
                pending,
                inactive,
                reason,
                verdicts: crate::service::comparisons::counts(id).map(|row| {
                    crate::service::comparisons::VERDICTS
                        .into_iter()
                        .zip(row)
                        .collect()
                }),
            }
        })
        .collect();
    View {
        version: 1,
        requested_error,
        reload_error: read.error.clone(),
        operations,
    }
}
fn name(d: Dispatch) -> &'static str {
    match d {
        Dispatch::Node => "node",
        Dispatch::Both => "both",
        Dispatch::Rust => "rust",
    }
}
