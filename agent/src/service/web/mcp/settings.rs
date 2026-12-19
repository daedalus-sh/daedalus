//! Settings › Developer's MCP tokens once the store holds them (wave 6.9.4):
//! `fetchMcpTokens`, `mintMcpTokenFn`, `revokeMcpTokenFn`
//! (`app/src/server/settings.ts` over `host/mcp/tokens.ts`), with their
//! words and shapes. Node never writes a token again: under the app's
//! authority these refuse (`Failed`), so a dispatch row flipped before the
//! handoff answers 500 rather than writing a second copy.
use super::super::operations::{input, output, Context, OpError, Reply};
use super::gate::{self, js_trim};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use daedalus_store::ownership::mcp::Token;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{future::Future, pin::Pin};

type Entry<'a> = Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

/// `McpTokenRow`, in its key order.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    id: String,
    label: String,
    scope: String,
    created_at: String,
    last_used_at: Option<String>,
    revoked_at: Option<String>,
}
/// `toISOString()` of a timestamp the store keeps in microseconds: a Date
/// holds milliseconds, so the rest is dropped, as JavaScript drops it.
fn iso(us: i64) -> String {
    chrono::DateTime::from_timestamp_micros(us)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}
fn row(t: &Token) -> Row {
    Row {
        id: t.id.clone(),
        label: t.label.clone(),
        scope: t.scope.clone(),
        created_at: iso(t.created_at),
        last_used_at: t.last_used_at.map(iso),
        revoked_at: t.revoked_at.map(iso),
    }
}

pub(in crate::service::web) fn list_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        super::super::operations::ignored(v);
        let rows = gate::list()
            .await
            .map_err(|_| OpError::Failed)?
            .ok_or(OpError::Failed)?;
        output(&rows.iter().map(row).collect::<Vec<_>>())
    })
}

/// `mcpTokenRequest`.
#[derive(Deserialize)]
struct MintRequest {
    label: String,
    scope: Scope,
}
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Scope {
    Read,
    Write,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Answer<T: Serialize> {
    Ok { ok: bool, value: T },
    No { ok: bool, reason: String },
}
fn ok<T: Serialize>(value: T) -> Answer<T> {
    Answer::Ok { ok: true, value }
}
fn no<T: Serialize>(reason: impl Into<String>) -> Answer<T> {
    Answer::No {
        ok: false,
        reason: reason.into(),
    }
}

#[derive(Serialize)]
struct Minted {
    row: Row,
    token: String,
}

/// `dmcp_` + 32 random bytes, base64url.
fn fresh() -> String {
    let mut b = [0u8; 32];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    format!("dmcp_{}", B64.encode(b))
}

pub(in crate::service::web) fn mint_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let request: MintRequest = input(v)?;
        // The admin's own grant: an `adminFn` reached through Node's gate.
        super::super::machine_writes::GRANT
            .try_with(|g| g.actor.clone())
            .ok()
            .flatten()
            .ok_or(OpError::Failed)?;
        let label = js_trim(&request.label).to_owned();
        if label.is_empty() {
            return output(&no::<()>(
                "a token needs a label — it is what its writes are signed with",
            ));
        }
        if label.encode_utf16().count() > 64 {
            return output(&no::<()>("a label is at most 64 characters"));
        }
        let token = fresh();
        let stored = Token {
            id: crate::util::mint_uuid(),
            label,
            scope: match request.scope {
                Scope::Read => "read",
                Scope::Write => "write",
            }
            .into(),
            token_hash: hex::encode(Sha256::digest(token.as_bytes())),
            created_at: gate::now_us(),
            last_used_at: None,
            revoked_at: None,
        };
        let shown = row(&stored);
        match gate::mint(stored).await {
            Err(()) => output(&no::<()>("the token was not stored")),
            Ok(None) => Err(OpError::Failed),
            Ok(Some(())) => output(&ok(Minted { row: shown, token })),
        }
    })
}

#[derive(Deserialize)]
struct RevokeRequest {
    id: String,
}

pub(in crate::service::web) fn revoke_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let request: RevokeRequest = input(v)?;
        super::super::machine_writes::GRANT
            .try_with(|g| g.actor.clone())
            .ok()
            .flatten()
            .ok_or(OpError::Failed)?;
        // Postgres refused a non-uuid id with an error, which the server
        // function let through as a 500.
        if !uuid(&request.id) {
            return Err(OpError::Failed);
        }
        match gate::revoke(request.id, gate::now_us()).await {
            Ok(Some(true)) => output(&ok(Value::Null)),
            Ok(Some(false)) => output(&no::<()>("No such token.")),
            _ => Err(OpError::Failed),
        }
    })
}

/// The text Postgres' `uuid` accepts in its canonical form (the app sends
/// what it listed, which is always canonical).
fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            _ => c.is_ascii_hexdigit(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_read_as_the_app_lists_them() {
        let t = Token {
            id: "0b8f3c1e-2a4d-4e6f-8a9b-0c1d2e3f4a5b".into(),
            label: "claude".into(),
            scope: "write".into(),
            token_hash: "0".repeat(64),
            created_at: 1_766_102_400_123_999,
            last_used_at: None,
            revoked_at: Some(1_766_102_401_000_000),
        };
        assert_eq!(
            serde_json::to_string(&row(&t)).unwrap(),
            r#"{"id":"0b8f3c1e-2a4d-4e6f-8a9b-0c1d2e3f4a5b","label":"claude","scope":"write","createdAt":"2025-12-19T00:00:00.123Z","lastUsedAt":null,"revokedAt":"2025-12-19T00:00:01.000Z"}"#
        );
        assert_eq!(
            serde_json::to_string(&no::<()>("No such token.")).unwrap(),
            r#"{"ok":false,"reason":"No such token."}"#
        );
        assert_eq!(
            serde_json::to_string(&ok(Value::Null)).unwrap(),
            r#"{"ok":true,"value":null}"#
        );
        let token = fresh();
        assert!(token.starts_with("dmcp_") && token.len() == 5 + 43);
        assert!(uuid(&crate::util::mint_uuid()) && !uuid("x"));
    }
}
