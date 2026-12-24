//! The /mcp token gate (waves 6.9.4, 6.9.5). The store alone knows the
//! digests: the controller authenticates here and answers every request
//! itself. The family is made at the site's first start
//! (`controller/first_start.rs`); a store without it refuses
//! everyone.
//!
//! The rules are those of the app's retired `host/mcp/http.ts` and
//! `tokens.ts`: a `Bearer` header, JavaScript-trimmed; `ddevice_` and empty
//! refused; the gateway's token by constant-time digest; a table token by
//! its SHA-256 and only while live. The gateway holds one token for each group
//! of tools: the server's, which may change things, opens `/mcp` alone, and an
//! integration's own opens `/mcp/<id>` alone. Two more: a token whose id the
//! revocation witness lists is refused even when the row says live (a
//! restored store), and a store that cannot be read refuses, never opens.
use super::super::machines::js_space;
use super::super::Body;
use daedalus_store::ownership::mcp::{witness, Token};
use daedalus_store::Store;
use http_body_util::BodyExt;
use hyper::{header, HeaderMap, Response, StatusCode};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use subtle::ConstantTimeEq;

/// The gateway's env file (`MCP_GATEWAY_TOKEN=…`).
pub(super) const GATEWAY: &str = "DAEDALUS_MCP_GATEWAY_TOKEN_FILE";
/// The env file of each integration's own token, as `{"<id>":"<file>"}`: each
/// holds `MCP_<ID>_TOKEN=…`.
pub(super) const GROUPS: &str = "DAEDALUS_MCP_GROUP_TOKEN_FILES";
/// The revocation witness (`store/src/ownership/mcp/witness.rs`).
pub(super) const WITNESS: &str = "DAEDALUS_MCP_TOKEN_WITNESS";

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

/// `f` over the store on a blocking thread. Err for a store that cannot
/// answer, or that has no token family (fail closed).
async fn with_store<T: Send + 'static>(
    f: impl FnOnce(&mut Store) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, ()> {
    let file = path("DAEDALUS_CONTROLLER_STORE").ok_or(())?;
    tokio::task::spawn_blocking(move || {
        let mut slot = STORE.lock().map_err(|_| ())?;
        if slot.is_none() {
            *slot = Some(Store::open(&file).map_err(|_| ())?);
        }
        let reply = f(slot.as_mut().ok_or(())?);
        if reply.is_err() {
            *slot = None;
        }
        reply.map_err(|_| ())
    })
    .await
    .map_err(|_| ())?
}

/// The store answers for its tokens; Err when it cannot, and then nobody
/// passes, the gateway included.
pub(super) async fn ready() -> Result<(), ()> {
    with_store(|store| store.mcp_revoked().map(drop)).await
}

// ── who presented what ──────────────────────────────────────────────────────

/// What a presented token proved (`McpIdentity`).
#[derive(Clone)]
pub(in crate::service::web) struct Who {
    pub(super) id: String,
    pub(super) label: String,
    pub(in crate::service::web) scope: &'static str,
    /// The group of tools it came through (`mcp::group`).
    pub(super) group: String,
}
/// The group and the token's label in the actor of a change an assistant made:
/// `mcp:<label>` through the server's own tools, `mcp/<id>:<label>` through an
/// integration's.
pub(in crate::service::web) fn token_of(actor: &str) -> Option<(&str, &str)> {
    let (door, label) = actor.split_once(':')?;
    match door.strip_prefix("mcp")? {
        "" => Some(("server", label)),
        rest => Some((rest.strip_prefix('/')?, label)),
    }
}
impl Who {
    /// The grant's actor for a write token, in [`token_of`]'s form; none for a
    /// read one.
    pub(in crate::service::web) fn actor(&self) -> Option<String> {
        let name = self.name();
        (self.scope == "write").then(|| match self.group.as_str() {
            "server" => format!("mcp:{name}"),
            group => format!("mcp/{group}:{name}"),
        })
    }
    pub(in crate::service::web) fn name(&self) -> &str {
        js_trim(&self.label)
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
}

/// Why a call is refused, as http.ts answers it.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// Node's 401, byte for byte.
    Unauthorized,
    /// The store cannot answer, or the family is paused.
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
const UNAVAILABLE: &str = r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32002,"message":"the MCP tokens cannot be checked; try again in a moment"}}"#;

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

/// The gateway's token for `group`, and for no other.
fn gateway(group: &str, presented: &str) -> bool {
    if group == "server" {
        return held(GATEWAY, "MCP_GATEWAY_TOKEN=", presented);
    }
    let Some(file) = env(GROUPS)
        .and_then(|v| serde_json::from_str::<BTreeMap<String, PathBuf>>(&v).ok())
        .and_then(|mut files| files.remove(group))
    else {
        return false;
    };
    let key = format!(
        "MCP_{}_TOKEN=",
        group.to_ascii_uppercase().replace('-', "_")
    );
    file.is_absolute() && holds(&file, &key, presented)
}
/// What the gateway's token for the endpoint `path` may do: change things only
/// where the group itself has something to change.
fn gateway_scope(path: &str) -> &'static str {
    use daedalus_controller_core::operations::{offered, Mode};
    let changes = offered(path).iter().any(|(a, _)| a.mode != Mode::Read);
    if changes {
        "write"
    } else {
        "read"
    }
}
/// Whether `presented` is the token the env file `name` points at holds under
/// `key` (`KEY=`).
pub(in crate::service::web) fn held(name: &'static str, key: &str, presented: &str) -> bool {
    path(name).is_some_and(|file| holds(&file, key, presented))
}
/// Compared by constant-time digest. Read on each call: such a file is rotated
/// by deletion and a rebuild.
fn holds(file: &Path, key: &str, presented: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(file) else {
        return false;
    };
    let Some(token) = text
        .lines()
        .find_map(|l| l.strip_prefix(key))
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

/// The identity behind `headers`, at the endpoint `path`.
pub(super) async fn identify(path: &str, headers: &HeaderMap) -> Result<Who, Refusal> {
    let token = bearer(headers).ok_or(Refusal::Unauthorized)?;
    let group = super::group(path).to_owned();
    if gateway(&group, &token) {
        return Ok(Who {
            id: "gateway".into(),
            label: "gateway".into(),
            scope: gateway_scope(path),
            group,
        });
    }
    let digest = digest(&token);
    let found = with_store(move |store| store.mcp_identify(&digest))
        .await
        .map_err(|_| Refusal::Unavailable)?
        .ok_or(Refusal::Unauthorized)?;
    let witness = self::path(WITNESS).ok_or(Refusal::Unavailable)?;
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
    tokio::spawn(with_store(move |store| store.mcp_stamp(&id, now_us())));
    Ok(Who {
        id: found.id,
        label: found.label,
        scope,
        group,
    })
}

/// Whether `who` still holds, for diagnostics' second confirmation: its
/// principal now, or None once revoked.
pub(super) async fn principal_now(who: Who) -> Option<String> {
    if who.id == "gateway" {
        return Some(who.principal());
    }
    let id = who.id.clone();
    let live = with_store(move |store| {
        Ok(store
            .mcp_list()?
            .into_iter()
            .any(|t| t.id == id && t.revoked_at.is_none()))
    })
    .await
    .ok()?;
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

/// The identity behind one /mcp POST, or the refusal as sent.
pub(in crate::service::web) async fn authenticate(
    path: &str,
    headers: &HeaderMap,
) -> Result<Who, Response<Body>> {
    if ready().await.is_err() {
        return Err(Refusal::Unavailable.response());
    }
    identify(path, headers).await.map_err(|r| r.response())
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
pub(in crate::service::web) async fn list() -> Result<Vec<Token>, ()> {
    with_store(|store| store.mcp_list()).await
}
/// Store a minted row; its id and digest are already chosen.
pub(super) async fn mint(row: Token) -> Result<(), ()> {
    with_store(move |store| store.mcp_mint(&row)).await
}
/// Revoke `id`: the witness first, so a restored store cannot bring it
/// back even if the store write is lost, then the row.
pub(super) async fn revoke(id: String, now: i64) -> Result<bool, ()> {
    let witness = path(WITNESS).ok_or(())?;
    with_store(move |store| {
        // Only an id the store knows reaches the witness: an unknown one is
        // "No such token." and leaves no line behind.
        if !store.mcp_list()?.iter().any(|t| t.id == id) {
            return Ok(false);
        }
        witness::add(&witness, &id)?;
        store.mcp_revoke(&id, now)
    })
    .await
}

#[cfg(all(test, target_os = "linux"))]
pub(in crate::service::web) mod tests;

#[cfg(test)]
mod bearers {
    use super::*;

    pub(super) fn headers(value: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::AUTHORIZATION, value.parse().unwrap());
        h
    }

    #[test]
    fn a_bearer_reads_as_the_regex_and_trim_read_it() {
        assert_eq!(bearer(&headers("Bearer dmcp_x")).as_deref(), Some("dmcp_x"));
        assert_eq!(
            bearer(&headers("bearer   dmcp_x  ")).as_deref(),
            Some("dmcp_x")
        );
        assert_eq!(
            bearer(&headers("BEARER\tdmcp_x")).as_deref(),
            Some("dmcp_x")
        );
        for refused in [
            "Bearer",
            "Bearer ",
            "Bearerdmcp_x",
            "Basic dmcp_x",
            "Bearer ddevice_x",
            "Bearer    ",
        ] {
            assert_eq!(bearer(&headers(refused)), None, "{refused:?}");
        }
        let mut two = headers("Bearer a");
        two.append(header::AUTHORIZATION, "Bearer b".parse().unwrap());
        assert_eq!(bearer(&two), None);
        assert_eq!(bearer(&HeaderMap::new()), None);

        let who = Who {
            id: "gateway".into(),
            label: "gateway".into(),
            scope: "write",
            group: "server".into(),
        };
        assert_eq!(who.actor().as_deref(), Some("mcp:gateway"));
        // sha256('["mcp","gateway","write"]'), as diagnostics.ts writes it.
        assert_eq!(
            who.principal(),
            hex::encode(Sha256::digest(br#"["mcp","gateway","write"]"#))
        );
        let read = Who {
            id: "x".into(),
            label: " a ".into(),
            scope: "read",
            group: "server".into(),
        };
        assert_eq!(read.actor(), None);

        // The actor says the group, and reads back.
        let game = Who {
            id: "gateway".into(),
            label: "a: b".into(),
            scope: "write",
            group: "sample".into(),
        };
        let actor = game.actor().unwrap();
        assert_eq!(actor, "mcp/sample:a: b");
        assert_eq!(token_of(&actor), Some(("sample", "a: b")));
        assert_eq!(token_of("mcp:gateway"), Some(("server", "gateway")));
        for other in ["ana", "node:mcp", "mcpx:a", "mcp"] {
            assert_eq!(token_of(other), None, "{other}");
        }
    }
}
