//! The /mcp token gate once the store holds the tokens (wave 6.9.4). Until
//! then (`DAEDALUS_MCP_TOKEN_EPOCH` unset, or the family enrolled but Node's)
//! the app's gate is the only one and the controller asks it, authorize-only,
//! as before. After `mcp-token-handoff activate` the store alone knows the
//! digests: the controller authenticates here, answers a Rust-owned tool in
//! process, and hands Node an identity it already proved
//! (`x-controller-mcp-delegate`) for a tool still at `node` or `both`. While
//! the handoff runs (paused), every table token is refused with a 503 and the
//! gateway's token alone passes.
//!
//! The rules are `host/mcp/http.ts` + `host/mcp/tokens.ts`, unchanged: a
//! `Bearer` header, JavaScript-trimmed; `ddevice_` and empty refused; the
//! gateway's token by constant-time digest; a table token by its SHA-256 and
//! only while live. Two more, which Node never needed: a token whose id the
//! revocation witness lists is refused even when the row says live (a
//! restored store), and a store that cannot be read refuses, never opens.
use super::super::machines::js_space;
use super::super::Body;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use daedalus_store::ownership::mcp::{witness, Authority, Token, FAMILY};
use daedalus_store::ownership::{Executor, Fence};
use daedalus_store::Store;
use http_body_util::BodyExt;
use hyper::{header, HeaderMap, Response, StatusCode};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Mutex;
use subtle::ConstantTimeEq;

/// The recovery epoch the store's owner row is read under; unset keeps the
/// app's gate.
pub(super) const EPOCH: &str = "DAEDALUS_MCP_TOKEN_EPOCH";
/// The gateway's env file (`MCP_GATEWAY_TOKEN=…`), the one Node reads too.
pub(super) const GATEWAY: &str = "DAEDALUS_MCP_GATEWAY_TOKEN_FILE";
/// The revocation witness (`store/src/ownership/mcp/witness.rs`).
pub(super) const WITNESS: &str = "DAEDALUS_MCP_TOKEN_WITNESS";
/// The header Node trusts, on the controller's socket only, for a token the
/// controller proved: base64url JSON `{id,label,scope}`.
pub(in crate::service::web) const DELEGATE: &str = "x-controller-mcp-delegate";

#[cfg(test)]
tokio::task_local! {
    pub(super) static ENV: std::collections::HashMap<&'static str, String>;
}
fn env(name: &'static str) -> Option<String> {
    #[cfg(test)]
    if let Ok(v) = ENV.try_with(|e| e.get(name).cloned()) {
        return v;
    }
    std::env::var(name).ok()
}
fn path(name: &'static str) -> Option<PathBuf> {
    env(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

// ── the store ───────────────────────────────────────────────────────────────

/// One writable connection, opened on first use (apply.rs's `open_store`).
static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// `f` over the store on a blocking thread, under the authority it reads
/// first: None for an authority that is not Rust's.
async fn with_store<T: Send + 'static>(
    f: impl FnOnce(&mut Store, Fence) -> anyhow::Result<T> + Send + 'static,
) -> Result<Option<T>, ()> {
    let Some(epoch) = env(EPOCH).filter(|e| !e.is_empty()) else {
        return Ok(None);
    };
    let file = path("DAEDALUS_CONTROLLER_STORE").ok_or(())?;
    tokio::task::spawn_blocking(move || {
        let mut slot = STORE.lock().map_err(|_| ())?;
        if slot.is_none() {
            *slot = Some(Store::open(&file).map_err(|_| ())?);
        }
        let store = slot.as_mut().ok_or(())?;
        let reply = (|| {
            let Authority::Rust(generation) = store.mcp_authority(&epoch)? else {
                return Ok(None);
            };
            let fence = Fence {
                family: FAMILY,
                epoch: &epoch,
                executor: Executor::Rust,
                generation,
            };
            f(store, fence).map(Some)
        })();
        if reply.is_err() {
            *slot = None;
        }
        reply.map_err(|_| ())
    })
    .await
    .map_err(|_| ())?
}

/// Who authenticates now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Door {
    /// The app: the controller asks it, authorize-only.
    Legacy,
    /// A handoff is running: table tokens wait.
    Paused,
    /// The store.
    Rust,
}

/// The door in force; Err for a store that cannot say (fail closed).
pub(super) async fn door() -> Result<Door, ()> {
    let Some(epoch) = env(EPOCH).filter(|e| !e.is_empty()) else {
        return Ok(Door::Legacy);
    };
    let file = path("DAEDALUS_CONTROLLER_STORE").ok_or(())?;
    tokio::task::spawn_blocking(move || {
        let mut slot = STORE.lock().map_err(|_| ())?;
        if slot.is_none() {
            *slot = Some(Store::open(&file).map_err(|_| ())?);
        }
        let read = slot.as_ref().ok_or(())?.mcp_authority(&epoch);
        if read.is_err() {
            *slot = None;
        }
        Ok(match read.map_err(|_| ())? {
            Authority::Legacy => Door::Legacy,
            Authority::Paused => Door::Paused,
            Authority::Rust(_) => Door::Rust,
        })
    })
    .await
    .map_err(|_| ())?
}

// ── who presented what ──────────────────────────────────────────────────────

/// What a presented token proved (`McpIdentity`).
#[derive(Clone)]
pub(in crate::service::web) struct Who {
    pub(super) id: String,
    pub(super) label: String,
    pub(in crate::service::web) scope: &'static str,
}
impl Who {
    /// The grant's actor: `mcp:<label>` for a write token, as
    /// `x-controller-actor` carries it from http.ts; none for a read one.
    pub(in crate::service::web) fn actor(&self) -> Option<String> {
        (self.scope == "write").then(|| format!("mcp:{}", js_trim(&self.label)))
    }
    /// The diagnostics principal (`diagnostics.ts`):
    /// `sha256(JSON.stringify(["mcp", id, scope]))`.
    pub(super) fn principal(&self) -> String {
        let doc = format!(
            "[\"mcp\",{},{}]",
            super::quote(&self.id),
            super::quote(self.scope)
        );
        hex::encode(Sha256::digest(doc.as_bytes()))
    }
    /// The delegate header's value.
    pub(in crate::service::web) fn delegate(&self) -> String {
        let doc = format!(
            "{{\"id\":{},\"label\":{},\"scope\":{}}}",
            super::quote(&self.id),
            super::quote(&self.label),
            super::quote(self.scope)
        );
        B64.encode(doc)
    }
}

/// Why a call is refused, as http.ts answers it.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// Node's 401, byte for byte.
    Unauthorized,
    /// The store cannot answer, or a handoff is running.
    Unavailable,
}
impl Refusal {
    pub(super) fn response(&self) -> Response<Body> {
        let full = |s: &'static str| {
            http_body_util::Full::new(hyper::body::Bytes::from_static(s.as_bytes()))
                .map_err(|never| match never {})
                .boxed_unsync()
        };
        match self {
            Self::Unauthorized => Response::builder()
                .status(StatusCode::UNAUTHORIZED)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::WWW_AUTHENTICATE, "Bearer realm=\"daedalus\"")
                .body(full(UNAUTHORIZED)),
            Self::Unavailable => Response::builder()
                .status(StatusCode::SERVICE_UNAVAILABLE)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::RETRY_AFTER, "5")
                .body(full(UNAVAILABLE)),
        }
        .expect("a fixed response builds")
    }
}
const UNAUTHORIZED: &str =
    r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32001,"message":"bad or missing MCP token"}}"#;
const UNAVAILABLE: &str = r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32002,"message":"the MCP tokens are moving; try again in a moment"}}"#;

pub(super) fn js_trim(s: &str) -> &str {
    s.trim_matches(js_space)
}

/// `/^Bearer\s+(.+)$/i`, then `trim()`: the presented token, or None.
fn bearer(headers: &HeaderMap) -> Option<String> {
    let mut all = headers.get_all(header::AUTHORIZATION).iter();
    let value = all.next()?.to_str().ok()?;
    if all.next().is_some() {
        return None;
    }
    let (scheme, rest) = value.split_at_checked(6)?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    // `\s+` then `.+`: at least one space, then at least one character.
    let token = rest.trim_start_matches(js_space);
    if token.len() == rest.len() || token.is_empty() {
        return None;
    }
    let token = js_trim(token);
    (!token.is_empty() && !token.starts_with("ddevice_")).then(|| token.to_owned())
}

fn digest(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// The gateway's token, from its env file (read on each call: the file is
/// rotated by deletion and a rebuild).
fn gateway(presented: &str) -> bool {
    let Some(file) = path(GATEWAY) else {
        return false;
    };
    let Ok(text) = std::fs::read_to_string(file) else {
        return false;
    };
    let Some(token) = text
        .lines()
        .find_map(|l| l.strip_prefix("MCP_GATEWAY_TOKEN="))
        .map(|v| v.trim_end_matches('\r'))
        .filter(|v| !v.is_empty())
    else {
        return false;
    };
    digest(token)
        .as_bytes()
        .ct_eq(digest(presented).as_bytes())
        .into()
}

/// Microseconds since the epoch, the store's clock.
pub(super) fn now_us() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_micros()).unwrap_or(i64::MAX))
}

/// The identity behind `headers`, under `door` (Rust or Paused).
pub(super) async fn identify(headers: &HeaderMap, door: Door) -> Result<Who, Refusal> {
    let token = bearer(headers).ok_or(Refusal::Unauthorized)?;
    if gateway(&token) {
        return Ok(Who {
            id: "gateway".into(),
            label: "gateway".into(),
            scope: "write",
        });
    }
    if door != Door::Rust {
        return Err(Refusal::Unavailable);
    }
    let digest = digest(&token);
    let found = with_store(move |store, f| {
        let Some(who) = store.mcp_identify(f, &digest)? else {
            return Ok(None);
        };
        // The constant-time confirmation http.ts keeps: the row was found by
        // its digest, and the digest is the presented token's.
        Ok(Some(who))
    })
    .await
    .map_err(|_| Refusal::Unavailable)?
    .ok_or(Refusal::Unavailable)?
    .ok_or(Refusal::Unauthorized)?;
    let witness = path(WITNESS).ok_or(Refusal::Unavailable)?;
    let id = found.id.clone();
    let listed =
        tokio::task::spawn_blocking(move || witness::read(&witness).map(|w| w.contains(&id)))
            .await
            .map_err(|_| Refusal::Unavailable)?
            .map_err(|_| Refusal::Unavailable)?;
    if listed {
        return Err(Refusal::Unauthorized);
    }
    let scope = match found.scope.as_str() {
        "write" => "write",
        "read" => "read",
        _ => return Err(Refusal::Unauthorized),
    };
    // `stampMcpTokenUse`: after the gate, never awaited, never failing it.
    let id = found.id.clone();
    tokio::spawn(with_store(move |store, f| {
        store.mcp_stamp(f, &id, now_us())
    }));
    Ok(Who {
        id: found.id,
        label: found.label,
        scope,
    })
}

/// Whether `who` still holds, for diagnostics' second confirmation: its
/// principal now, or None once revoked or the door has moved.
pub(super) async fn principal_now(who: Who) -> Option<String> {
    if who.id == "gateway" {
        return Some(who.principal());
    }
    let id = who.id.clone();
    let live = with_store(move |store, f| {
        Ok(store
            .mcp_list(f)?
            .into_iter()
            .any(|t| t.id == id && t.revoked_at.is_none()))
    })
    .await
    .ok()??;
    let witness = path(WITNESS)?;
    let id = who.id.clone();
    let listed =
        tokio::task::spawn_blocking(move || witness::read(&witness).map(|w| w.contains(&id)))
            .await
            .ok()?
            .ok()?;
    (live && !listed).then(|| who.principal())
}

// ── the door mod.rs asks ─────────────────────────────────────────────────────

/// What the controller does with an /mcp request.
pub(in crate::service::web) enum Gate {
    /// Ask Node, authorize-only, as before.
    Legacy,
    /// The store proved the token.
    Proved(Who),
    /// The answer, as sent.
    Refused(Response<Body>),
}
/// The gate for one request. A non-POST is Node's 405 before any token.
pub(in crate::service::web) async fn authenticate(
    method: &hyper::Method,
    headers: &HeaderMap,
) -> Gate {
    if method != hyper::Method::POST {
        return Gate::Legacy;
    }
    match door().await {
        Err(()) => Gate::Refused(Refusal::Unavailable.response()),
        Ok(Door::Legacy) => Gate::Legacy,
        Ok(door) => match identify(headers, door).await {
            Ok(who) => Gate::Proved(who),
            Err(refusal) => Gate::Refused(refusal.response()),
        },
    }
}
impl Who {
    /// Diagnostics' confirmation of this token, on both sides of a read.
    pub(in crate::service::web) fn recheck(&self) -> super::super::daily::diagnostics::Recheck {
        let who = self.clone();
        std::sync::Arc::new(move || Box::pin(principal_now(who.clone())))
    }
}

// ── Settings › Developer's three (settings.rs) ──────────────────────────────

/// Every row, newest first.
pub(super) async fn list() -> Result<Option<Vec<Token>>, ()> {
    with_store(|store, f| store.mcp_list(f)).await
}
/// Store a minted row; its id and digest are already chosen.
pub(super) async fn mint(row: Token) -> Result<Option<()>, ()> {
    with_store(move |store, f| store.mcp_mint(f, &row)).await
}
/// Revoke `id`: the witness first, so a restored store cannot bring it
/// back even if the store write is lost, then the row.
pub(super) async fn revoke(id: String, now: i64) -> Result<Option<bool>, ()> {
    let witness = path(WITNESS).ok_or(())?;
    with_store(move |store, f| {
        // Only an id the store knows reaches the witness: an unknown one is
        // "No such token." and leaves no line behind.
        if !store.mcp_list(f)?.iter().any(|t| t.id == id) {
            return Ok(false);
        }
        witness::add(&witness, &id)?;
        store.mcp_revoke(f, &id, now)
    })
    .await
}

#[cfg(test)]
mod tests;
