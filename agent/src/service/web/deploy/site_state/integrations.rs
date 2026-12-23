//! `settings.integration_status` (`fetchIntegrationStatus` → core/settings
//! integrations.ts `integrationStatus`): each credential asked of the service
//! that issued it, through the reader that holds it. The Cloudflare token is
//! asked of Cloudflare by the Cloudflare reader (`user/tokens/verify`, the
//! zone and the tunnel, each proving the scope it uses); the Vercel token by
//! the deploy reader (who it is, the scopes it reaches, `tokens/current` for
//! its expiry). Neither token reaches the controller.
//!
//! The two checks are kept five minutes, as the app kept them: a settings page
//! refreshed must not ask Cloudflare again for an answer that changes yearly.
//! The installations are read fresh (two local files and the site draft), so
//! a Trust click shows at once. The relay's last send is filled in after,
//! like the app's answer was (daily/direct.rs `settings-mail`): this says
//! `logState: "pending"` with an empty `mail`.
//!
//! One difference, kept: the app served a stale check at once and refreshed it
//! behind; this asks again on the first read after the five minutes.
//!
//! A Settings write that can change the answer (a token replaced, an Apply)
//! drops the kept checks ([`invalidate`]), and for [`AFTER_WRITE`] after it
//! every read asks again: the new token reaches its reader only once its
//! Apply has switched, so a check kept in between would hold the old answer
//! five minutes more. The five minutes apply only otherwise.
use super::super::reader::Reader;
use daedalus_deploy::github_app::TrustedAccount;
use daedalus_deploy::offbox::{self, OffboxHost};
use daedalus_deploy::ojson::OJson as J;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const TTL: Duration = Duration::from_secs(5 * 60);
/// How long after a write every read asks again: longer than an Apply runs.
const AFTER_WRITE: Duration = Duration::from_secs(15 * 60);
/// A check that threw: asked again within the five minutes.
const CHECK_FAILED: &str = "the check failed; it is asked again within five minutes";

/// `{ ok: false, reason: null }`: no credential to ask about.
fn not_configured() -> J {
    J::obj(vec![("ok", J::Bool(false)), ("reason", J::Null)])
}
fn refused(reason: Option<String>) -> J {
    J::obj(vec![
        ("ok", J::Bool(false)),
        ("reason", reason.map_or(J::Null, J::str)),
    ])
}
fn verified(status: &str, expires: Option<String>) -> J {
    J::obj(vec![
        ("ok", J::Bool(true)),
        (
            "value",
            J::obj(vec![
                ("status", J::str(status)),
                ("expiresOn", expires.map_or(J::Null, J::str)),
            ]),
        ),
    ])
}

// ── Cloudflare ──────────────────────────────────────────────────────────────

/// One read of the Cloudflare reader: its reply, or None when the reader is
/// not there or did not answer.
async fn cloudflare_read(read: daedalus_queries::cloudflare::Read) -> Option<Value> {
    use daedalus_queries::cloudflare::REPLY;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let socket = std::env::var_os("DAEDALUS_CLOUDFLARE_SOCKET")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())?;
    let ask = async {
        let mut s = crate::os::neighbours::UnixStream::connect(&socket)
            .await
            .ok()?;
        let peer = crate::service::edge::adapter_uid("CLOUDFLARE");
        if peer.is_none() || Some(s.peer_cred().ok()?.uid()) != peer {
            return None;
        }
        s.write_all(&read.frame()).await.ok()?;
        let mut body = Vec::new();
        (&mut s)
            .take(REPLY as u64 + 1)
            .read_to_end(&mut body)
            .await
            .ok()?;
        (body.len() <= REPLY)
            .then(|| serde_json::from_slice(&body).ok())
            .flatten()
    };
    tokio::time::timeout(Duration::from_secs(8), ask)
        .await
        .ok()
        .flatten()
}

/// The answer's value when the read came back 2xx (`getJson`'s non-null).
fn answered(reply: &Option<Value>) -> Option<&Value> {
    let r = reply.as_ref()?;
    (r["status"].is_null() && r["error"].is_null()).then_some(&r["value"])
}

/// `verifyCloudflare` over the reader's reply.
fn verify_of(reply: &Option<Value>) -> J {
    let Some(body) = answered(reply) else {
        return refused(Some(
            "Cloudflare rejected the token, or did not answer".into(),
        ));
    };
    let status = body["result"]["status"].as_str().map(str::to_owned);
    if body["success"] != true {
        let message = body["errors"][0]["message"]
            .as_str()
            .unwrap_or("verification failed");
        return refused(Some(message.to_owned()));
    }
    match status.as_deref() {
        Some("active") => verified(
            "active",
            body["result"]["expires_on"].as_str().map(str::to_owned),
        ),
        _ => refused(status),
    }
}

/// A zone or tunnel: its name and status, or null when unread or unnamed.
fn named(reply: &Option<Value>) -> J {
    let Some(result) = answered(reply).map(|b| &b["result"]) else {
        return J::Null;
    };
    match result["name"].as_str() {
        Some(name) => J::obj(vec![
            ("name", J::str(name)),
            ("status", J::str(result["status"].as_str().unwrap_or(""))),
        ]),
        None => J::Null,
    }
}

async fn cloudflare() -> J {
    use daedalus_queries::cloudflare::Read;
    let ids =
        |name: &str| std::env::var(format!("DAEDALUS_SETTINGS_CF_{name}")).unwrap_or_default();
    let (zone_id, account_id, tunnel_id) = (ids("ZONE_ID"), ids("ACCOUNT_ID"), ids("TUNNEL_ID"));
    let (verify, zone, tunnel) = tokio::join!(
        cloudflare_read(Read::Verify),
        async {
            if zone_id.is_empty() {
                None
            } else {
                cloudflare_read(Read::Zone).await
            }
        },
        async {
            if account_id.is_empty() || tunnel_id.is_empty() {
                None
            } else {
                cloudflare_read(Read::Tunnel).await
            }
        },
    );
    // No reader on this box, or a reader holding no token: nothing to ask about.
    let no_reader = std::env::var_os("DAEDALUS_CLOUDFLARE_SOCKET").is_none();
    if no_reader || verify.as_ref().is_some_and(|r| r["error"] == "token") {
        return J::obj(vec![
            ("token", not_configured()),
            ("zone", J::Null),
            ("tunnel", J::Null),
        ]);
    }
    J::obj(vec![
        ("token", verify_of(&verify)),
        ("zone", named(&zone)),
        ("tunnel", named(&tunnel)),
    ])
}

// ── Vercel ──────────────────────────────────────────────────────────────────

/// `vercel(ctx)`: who the token is, its scopes and its expiry.
fn vercel(host: &mut dyn OffboxHost) -> J {
    let empty = |token: J| {
        J::obj(vec![
            ("token", token),
            ("user", J::Null),
            ("scopes", J::Array(Vec::new())),
        ])
    };
    if !host.vercel_configured() {
        return empty(not_configured());
    }
    let who = match offbox::vercel_scopes(host) {
        Err(_) => return empty(refused(Some(CHECK_FAILED.into()))),
        Ok(Err(reason)) => return empty(refused(Some(reason))),
        Ok(Ok(who)) => who,
    };
    let expiry = host
        .vercel("/v5/user/tokens/current")
        .ok()
        .and_then(|v| v["token"]["expiresAt"].as_f64())
        .filter(|at| at.is_finite())
        .and_then(|at| chrono::DateTime::from_timestamp_millis(at as i64))
        .map(|t| t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string());
    J::obj(vec![
        ("token", verified("active", expiry)),
        ("user", J::str(who.0)),
        (
            "scopes",
            J::Array(who.1.into_iter().map(|s| J::str(s.slug)).collect()),
        ),
    ])
}

// ── the installations ───────────────────────────────────────────────────────

fn trusted(doc: Option<&Value>) -> Vec<TrustedAccount> {
    doc.and_then(|d| d.get("github"))
        .and_then(|g| g.get("trustedAccounts"))
        .and_then(|t| serde_json::from_value(t.clone()).ok())
        .unwrap_or_default()
}
fn pending(id: Option<i64>, committed: &BTreeSet<i64>, desired: &BTreeSet<i64>) -> J {
    match id {
        Some(id) if committed.contains(&id) != desired.contains(&id) => {
            J::str(if desired.contains(&id) {
                "trust"
            } else {
                "untrust"
            })
        }
        _ => J::Null,
    }
}
fn strings(v: &[String]) -> J {
    J::Array(v.iter().map(|s| J::str(s.clone())).collect())
}
fn opt_int(v: Option<i64>) -> J {
    v.map_or(J::Null, J::int)
}
fn opt_str(v: &Option<String>) -> J {
    v.clone().map_or(J::Null, J::str)
}

/// `installations(ctx)`: the owner's, the others, then the accounts trusted
/// but not installed.
fn installations(
    host: &mut dyn OffboxHost,
    committed_doc: Option<&Value>,
    desired_doc: &Value,
) -> J {
    let owner = host.owner_installation();
    let others = host.other_installations();
    let (committed_accounts, desired_accounts) =
        (trusted(committed_doc), trusted(Some(desired_doc)));
    let committed: BTreeSet<i64> = committed_accounts.iter().map(|a| a.id).collect();
    let desired: BTreeSet<i64> = desired_accounts.iter().map(|a| a.id).collect();
    let mut out = Vec::new();
    if owner.available {
        if let Some(account) = &owner.data.account {
            let d = &owner.data;
            out.push(J::obj(vec![
                ("installationId", opt_int(d.installation_id)),
                ("account", J::str(account.login.clone())),
                ("accountId", J::int(account.id)),
                ("owner", J::Bool(true)),
                ("selection", opt_str(&d.repository_selection)),
                (
                    "state",
                    J::str(if d.state == "ok" { "ok" } else { "error" }),
                ),
                ("reason", opt_str(&d.reason)),
                ("pending", J::Null),
                ("missing", strings(&d.missing_permissions)),
            ]));
        }
    }
    for i in &others {
        let id = i.account.as_ref().map(|a| a.id);
        let account = i.account.as_ref().map_or_else(
            || {
                i.installation_id
                    .map_or_else(|| "null".to_owned(), |n| n.to_string())
            },
            |a| a.login.clone(),
        );
        let state = match i.state.as_str() {
            "untrusted" => "untrusted",
            "ok" => "ok",
            _ => "error",
        };
        out.push(J::obj(vec![
            ("installationId", opt_int(i.installation_id)),
            ("account", J::str(account)),
            ("accountId", opt_int(id)),
            ("owner", J::Bool(false)),
            ("selection", opt_str(&i.repository_selection)),
            ("state", J::str(state)),
            ("reason", opt_str(&i.reason)),
            ("pending", pending(id, &committed, &desired)),
            ("missing", strings(&i.missing_permissions)),
        ]));
    }
    let installed: BTreeSet<Option<i64>> = others
        .iter()
        .map(|i| i.account.as_ref().map(|a| a.id))
        .collect();
    let mut seen = BTreeSet::new();
    for a in committed_accounts.iter().chain(&desired_accounts) {
        if installed.contains(&Some(a.id)) || !seen.insert(a.id) {
            continue;
        }
        out.push(J::obj(vec![
            ("installationId", J::Null),
            ("account", J::str(a.login.clone())),
            ("accountId", J::int(a.id)),
            ("owner", J::Bool(false)),
            ("selection", J::Null),
            ("state", J::str("not-installed")),
            ("reason", J::Null),
            ("pending", pending(Some(a.id), &committed, &desired)),
            ("missing", J::Array(Vec::new())),
        ]));
    }
    J::Array(out)
}

// ── the answer ──────────────────────────────────────────────────────────────

/// The checks as last asked: `(when, checkedAt, cloudflare, vercel)`.
type Checks = (Instant, String, J, J);
static CHECKS: Mutex<Option<Checks>> = Mutex::new(None);
/// When the last write that can change the checks' answer happened.
static WRITTEN: Mutex<Option<Instant>> = Mutex::new(None);

/// A Settings write that can change the answer: the kept checks go, and
/// every read within [`AFTER_WRITE`] asks the providers again.
pub(in crate::service::web) fn invalidate() {
    if let Ok(mut c) = CHECKS.lock() {
        *c = None;
    }
    if let Ok(mut w) = WRITTEN.lock() {
        *w = Some(Instant::now());
    }
}

/// Whether a check this old may answer now, that long after the last write.
fn keep(age: Duration, since_write: Option<Duration>) -> bool {
    age < TTL && since_write.is_none_or(|w| w >= AFTER_WRITE)
}

async fn checks() -> (String, J, J) {
    let written = WRITTEN.lock().ok().and_then(|w| *w);
    if let Some((at, when, cf, v)) = CHECKS.lock().ok().and_then(|c| c.clone()) {
        if keep(at.elapsed(), written.map(|w| w.elapsed())) {
            return (when, cf, v);
        }
    }
    let when = daedalus_deploy::builds::iso(chrono::Utc::now().timestamp_millis());
    let vercel = tokio::task::spawn_blocking(|| vercel(&mut Reader::new()));
    let (cf, v) = tokio::join!(cloudflare(), vercel);
    let v = v.unwrap_or_else(|_| {
        J::obj(vec![
            ("token", refused(Some(CHECK_FAILED.into()))),
            ("user", J::Null),
            ("scopes", J::Array(Vec::new())),
        ])
    });
    if let Ok(mut c) = CHECKS.lock() {
        *c = Some((Instant::now(), when.clone(), cf.clone(), v.clone()));
    }
    (when, cf, v)
}

/// What the issuer of a token says of its end.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::service::web) enum TokenEnd {
    /// It has one, as RFC 3339, or none.
    Said(Option<String>),
    /// It was not said, and why when that is known.
    Unsaid(Option<String>),
}
fn end_of(check: &J) -> TokenEnd {
    let v: Value = serde_json::from_str(&check.compact()).unwrap_or_default();
    let (token, text) = (&v["token"], |v: &Value| v.as_str().map(str::to_owned));
    if token["ok"] == true {
        TokenEnd::Said(text(&token["value"]["expiresOn"]))
    } else {
        TokenEnd::Unsaid(text(&token["reason"]))
    }
}
/// By account (nix/lib/manifest/accounts.nix), from the checks above.
pub(in crate::service::web) async fn token_ends() -> [(&'static str, TokenEnd); 2] {
    let (_, cloudflare, vercel) = checks().await;
    [
        ("cloudflare", end_of(&cloudflare)),
        ("vercel", end_of(&vercel)),
    ]
}

/// `integrationStatus`, as the app answers it.
pub(in crate::service::web) async fn integration_status() -> String {
    let fresh = tokio::task::spawn_blocking(|| {
        let edit = crate::service::web::machines::api()?.site_edit().ok()?;
        Some(installations(
            &mut Reader::new(),
            edit.committed.as_ref(),
            &edit.desired,
        ))
    });
    let ((when, cf, v), inst) = tokio::join!(checks(), fresh);
    J::obj(vec![
        ("checkedAt", J::str(when)),
        ("cloudflare", cf),
        (
            "mail",
            J::obj(vec![("lastSentAt", J::Null), ("lastRecipient", J::Null)]),
        ),
        ("vercel", v),
        (
            "installations",
            inst.ok().flatten().unwrap_or(J::Array(Vec::new())),
        ),
        ("logState", J::str("pending")),
    ])
    .compact()
}

#[cfg(test)]
mod tests {
    /// The five minutes keep a check unless a write came in the last
    /// fifteen; `invalidate` drops what is kept.
    #[test]
    fn a_write_drops_the_kept_checks() {
        use std::time::{Duration, Instant};
        // Ages, not moments: a machine that just started has no moment twenty
        // minutes ago.
        let minute = Duration::from_secs(60);
        assert!(super::keep(Duration::ZERO, None));
        assert!(!super::keep(minute + super::TTL, None));
        assert!(super::keep(Duration::ZERO, Some(20 * minute)));
        assert!(!super::keep(Duration::ZERO, Some(minute)));
        *super::CHECKS.lock().unwrap() = Some((
            Instant::now(),
            String::new(),
            super::J::Null,
            super::J::Null,
        ));
        super::invalidate();
        assert!(super::CHECKS.lock().unwrap().is_none());
        assert!(super::WRITTEN.lock().unwrap().is_some());
    }
    use super::*;
    use serde_json::json;

    #[test]
    fn a_verify_reads_as_the_app_reads_it() {
        let ok = Some(
            json!({"status": null, "error": null, "value": {"success": true, "result": {"status": "active", "expires_on": null}}}),
        );
        assert_eq!(
            verify_of(&ok).compact(),
            r#"{"ok":true,"value":{"status":"active","expiresOn":null}}"#
        );
        let expired = Some(
            json!({"status": null, "error": null, "value": {"success": true, "result": {"status": "expired"}}}),
        );
        assert_eq!(
            verify_of(&expired).compact(),
            r#"{"ok":false,"reason":"expired"}"#
        );
        let refused = Some(
            json!({"status": null, "error": null, "value": {"success": false, "errors": [{"message": "Invalid API Token"}]}}),
        );
        assert_eq!(
            verify_of(&refused).compact(),
            r#"{"ok":false,"reason":"Invalid API Token"}"#
        );
        let status = Some(json!({"status": 401, "error": null, "value": null}));
        assert_eq!(
            verify_of(&status).compact(),
            r#"{"ok":false,"reason":"Cloudflare rejected the token, or did not answer"}"#
        );
        let zone = Some(
            json!({"status": null, "error": null, "value": {"result": {"name": "example.test", "status": "active"}}}),
        );
        assert_eq!(
            named(&zone).compact(),
            r#"{"name":"example.test","status":"active"}"#
        );
        assert_eq!(
            named(&Some(
                json!({"status": null, "error": null, "value": {"result": {}}})
            )),
            J::Null
        );
    }

    #[test]
    fn a_trusted_account_not_installed_carries_its_install_row() {
        let committed = json!({"github": {"trustedAccounts": [{"login": "a", "id": 1}]}});
        let desired = json!({"github": {"trustedAccounts": [{"login": "a", "id": 1}, {"login": "b", "id": 2}]}});
        let mut host = offbox_fake();
        let rows = installations(&mut host, Some(&committed), &desired).compact();
        assert_eq!(
            rows,
            concat!(
                r#"[{"installationId":null,"account":"a","accountId":1,"owner":false,"selection":null,"state":"not-installed","reason":null,"pending":null,"missing":[]},"#,
                r#"{"installationId":null,"account":"b","accountId":2,"owner":false,"selection":null,"state":"not-installed","reason":null,"pending":"trust","missing":[]}]"#
            )
        );
    }

    /// A host with no installation files and no Vercel token.
    fn offbox_fake() -> super::super::super::reads::Unsourced {
        super::super::super::reads::Unsourced
    }
}
