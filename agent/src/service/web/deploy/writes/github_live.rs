//! Owner-only GitHub operations. Authorization, intent and execution stay
//! distinct. Neither a comparison nor an unclaimed generation can mutate.
use super::super::{files, hook, reader, reads, reporting, site};
use super::{now_ms, owned, secret, OJson, Reply, Value};
use crate::{
    controller::api::Api,
    service::web::{self, access, machine_writes, machines, viewer},
};
use anyhow::{Context, Result};
use daedalus_controller_core::{operations::Access, vault};
use daedalus_deploy::{
    github_app::{
        self as gh, Conversion, Credentials, Done, GithubAppHost, Installation, JsonReply, Key,
        SiteGithub, SiteGithubApp, Snapshot, Threw, TrustHost, TrustedAccount,
    },
    ledger::Ledger,
    offbox::OffboxHost,
    webhook::owned::Host as _,
};
use daedalus_queries::{
    deploy::Ask,
    reporting::{ManifestCode, ManifestReply, FRAME},
};
use hyper::{header, HeaderMap, Response, StatusCode};
use std::{
    io::{Read, Write},
    process::Command,
    sync::Mutex,
    time::Duration,
};

// No two callbacks, key changes, setup starts or pending retries race one
// another in this controller. The durable finish lock and writer fence
// also cover process replacement.
static EDIT: Mutex<()> = Mutex::new(());
fn active() -> Result<std::sync::MutexGuard<'static, ()>> {
    EDIT.lock()
        .map_err(|_| anyhow::anyhow!("GitHub editor unavailable"))
}

pub(super) fn public_user(login: &str) -> (u16, Option<Value>) {
    let ask = Ask::GithubAnonymous {
        path: format!("/users/{login}"),
    };
    if !ask.allowed() {
        return (0, None);
    }
    match reader::ask(&ask) {
        None => (0, None),
        Some(reply) => (reply.status.unwrap_or(0), reply.json),
    }
}

/// Retry transport failures and malformed successes only, exactly once.
/// A non-2xx response is final. Conversion never uses this retry path.
fn lookup_owner(
    login: &str,
    mut ask: impl FnMut(&Ask) -> Option<daedalus_queries::deploy::Answer>,
) -> JsonReply {
    for retry in [false, true] {
        let req = Ask::GithubOwner {
            path: format!("/users/{login}"),
            retry,
        };
        if !req.allowed() {
            break;
        }
        if let Some(reply) = ask(&req) {
            if let Some(status) = reply.status {
                if !(200..300).contains(&status) {
                    return JsonReply::Status(Some(status));
                }
                if let Some(body) = reply.json {
                    return JsonReply::Ok(body);
                }
            }
        }
    }
    JsonReply::Status(None)
}

pub(super) fn others() -> Done<Vec<Installation>> {
    if !reader::configured() {
        return Err(Threw);
    }
    Ok(reader::Reader::new().other_installations())
}

pub(super) enum Edit {
    Installation(i64),
    Account(String),
    Remove(i64),
}
struct Trust<'a> {
    api: &'a Api,
    actor: &'a str,
    prior: Option<(i64, SiteGithub)>,
    conflict: bool,
}
impl TrustHost for Trust<'_> {
    fn user(&mut self, login: &str) -> Done<(u16, Option<Value>)> {
        Ok(public_user(login))
    }
    fn other_installations(&mut self) -> Done<Vec<Installation>> {
        others()
    }
    fn desired(&mut self) -> Done<(Vec<TrustedAccount>, Option<SiteGithubApp>)> {
        let (revision, site) = self.api.github_trust().map_err(|_| Threw)?;
        let desired = (site.trusted_accounts.clone(), site.app.clone());
        self.prior = Some((revision, site));
        Ok(desired)
    }
    fn save_trusted(&mut self, list: &[TrustedAccount]) -> Done<()> {
        let (revision, prior) = self.prior.take().ok_or(Threw)?;
        self.conflict = !self
            .api
            .github_save_trust(revision, &prior, list, self.actor)
            .map_err(|_| Threw)?;
        Ok(())
    }
}
pub(super) async fn trust(operation: &'static str, input: Value, edit: Edit) -> Reply {
    owned::outcome(operation, "github/trust".into(), input, move |_, actor| {
        let api = machines::api().context("controller unavailable")?;
        for _ in 0..3 {
            let mut host = Trust {
                api: &api,
                actor,
                prior: None,
                conflict: false,
            };
            let result = match &edit {
                Edit::Installation(id) => gh::trust_installation(&mut host, *id),
                Edit::Account(login) => gh::trust_account(&mut host, login),
                Edit::Remove(id) => gh::untrust_account(&mut host, *id),
            }
            .map_err(|_| anyhow::anyhow!("GitHub trust edit unavailable"))?;
            if !host.conflict {
                return Ok(result.map(|()| OJson::Null));
            }
        }
        Ok(Err(
            "the site draft kept changing while this edit was saved; try again".into(),
        ))
    })
    .await
}

pub(super) async fn landed() -> Reply {
    owned::execute(
        "settings.github_install_landed",
        "github/refresh".into(),
        Value::Null,
        |_, _| {
            // Use the same fixed minter and one-minute debounce as the webhook.
            gh::install_landed(&mut || {
                if hook::Inputs::new().refresh().is_err() {
                    tracing::warn!("GitHub token refresh unavailable")
                }
            });
            Ok(Ok(OJson::Null))
        },
    )
    .await
}

struct Host<'a> {
    api: &'a Api,
    ledger: &'a mut Ledger,
    prior: Option<SiteGithub>,
}

async fn execute<T, F>(operation: &'static str, input: Value, step: F) -> Reply
where
    T: serde::Serialize,
    F: FnOnce(&mut Host<'_>, &str) -> Done<Result<T, String>> + Send + 'static,
{
    owned::execute(
        operation,
        "github/app".into(),
        input,
        move |ledger, actor| {
            let _guard = active()?;
            let api = machines::api().context("controller unavailable")?;
            let mut host = Host {
                api: &api,
                ledger,
                prior: None,
            };
            let result = step(&mut host, actor)
                .map_err(|_| anyhow::anyhow!("GitHub App operation unavailable"))?;
            Ok(result.map(|v| reads::ordered(&v)))
        },
    )
    .await
}

pub(super) async fn start(input: Value, start: gh::StartInput) -> Reply {
    execute("settings.start_github_app", input, move |host, actor| {
        gh::start(host, actor, &start)
    })
    .await
}
pub(super) async fn discard() -> Reply {
    execute(
        "settings.discard_github_pending_apply",
        Value::Null,
        |host, actor| gh::discard(host, actor),
    )
    .await
}
pub(super) async fn retry() -> Reply {
    execute("settings.retry_github_apply", Value::Null, |host, actor| {
        gh::retry(host, actor)
    })
    .await
}
pub(super) async fn paste(credentials: Credentials) -> Reply {
    // The claim includes no private key, secret or hash of operator input.
    execute("settings.paste_app_key", Value::Null, move |host, actor| {
        gh::paste_key(host, actor, &credentials)
    })
    .await
}

fn key_name(key: Key) -> &'static str {
    match key {
        Key::PendingApply => "github.app.pendingApply",
        Key::Creation => "github.app.creation",
    }
}

fn convert(code: &str) -> Option<Conversion> {
    let ask = ManifestCode {
        github_app_code: code.into(),
    };
    if !ask.valid() {
        return Some(Conversion::Unreadable);
    }
    let mut socket = reporting::reporter_socket()?;
    socket.write_all(&serde_json::to_vec(&ask).ok()?).ok()?;
    socket.shutdown(std::net::Shutdown::Write).ok()?;
    let mut back = Vec::new();
    socket.take(FRAME as u64 + 1).read_to_end(&mut back).ok()?;
    if back.len() > FRAME {
        return Some(Conversion::Unreadable);
    }
    Some(match serde_json::from_slice(&back).ok()? {
        ManifestReply::Converted(v) => Conversion::Body(v),
        ManifestReply::Timeout => Conversion::Timeout,
        ManifestReply::Unreadable => Conversion::Unreadable,
        ManifestReply::Refused(s) => Conversion::Status(s),
    })
}

fn seal(credentials: &Credentials) -> Option<String> {
    let input = vault::Input::Github(vault::Github {
        pem: &credentials.pem,
        webhook_secret: &credentials.webhook_secret,
        client_secret: &credentials.client_secret,
    });
    let pins = Api::deploy_recipients().ok()?;
    let config = files::path("DAEDALUS_DEPLOY_SOPS_CONFIG")?;
    let mut command = Command::new(files::path("DAEDALUS_DEPLOY_SOPS")?);
    command
        .env_clear()
        .env("HOME", "/nonexistent")
        .current_dir(config.parent()?)
        .arg("--config")
        .arg(config)
        .args([
            "encrypt",
            "--input-type",
            input.format(),
            "--output-type",
            input.format(),
            "--filename-override",
            input.path(),
        ]);
    let data = String::from_utf8(input.plaintext()?).ok()?;
    let encrypted = secret::encrypt(command, &data, Duration::from_secs(30)).ok()?;
    if !input.accepts(&encrypted, &pins) {
        return None;
    }
    String::from_utf8(encrypted).ok()
}
impl GithubAppHost for Host<'_> {
    fn now(&mut self) -> i64 {
        now_ms()
    }
    fn random_state(&mut self) -> String {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        use rand_core::{OsRng, RngCore};
        let mut state = [0u8; 32];
        OsRng.fill_bytes(&mut state);
        URL_SAFE_NO_PAD.encode(state)
    }
    fn site_owner(&mut self) -> String {
        site().owner
    }
    fn site_base_domain(&mut self) -> String {
        site().base_domain
    }
    fn read(&mut self, key: Key) -> Done<Option<Value>> {
        self.ledger.owned_setting(key_name(key)).map_err(|_| Threw)
    }
    fn write(&mut self, key: Key, value: Value) -> Done<()> {
        self.ledger
            .write_owned_setting(key_name(key), Some(&value), now_ms())
            .map_err(|_| Threw)
    }
    fn delete(&mut self, key: Key) -> Done<()> {
        self.ledger
            .write_owned_setting(key_name(key), None, now_ms())
            .map_err(|_| Threw)
    }
    fn committed_site(&mut self) -> Done<Option<SiteGithub>> {
        self.prior = self.api.github_committed().map_err(|_| Threw)?;
        Ok(self.prior.clone())
    }
    fn control_plane_hostname(&mut self) -> Done<Option<String>> {
        Ok(std::env::var("DAEDALUS_CONTROL_PLANE_HOST")
            .ok()
            .filter(|s| !s.is_empty()))
    }
    fn secret_apply_blocker(&mut self) -> Done<Option<String>> {
        self.api.github_blocker().map_err(|_| Threw)
    }
    fn owner(&mut self, login: &str) -> Done<JsonReply> {
        Ok(lookup_owner(login, reader::ask))
    }
    fn convert(&mut self, code: &str) -> Conversion {
        convert(code).unwrap_or(Conversion::Timeout)
    }
    fn seal(&mut self, credentials: &Credentials) -> Done<Result<String, String>> {
        Ok(seal(credentials).ok_or_else(|| "The GitHub credentials could not be sealed.".into()))
    }
    fn secret_apply(
        &mut self,
        actor: &str,
        ciphertext: &str,
        site: Option<&SiteGithub>,
    ) -> Done<Result<String, String>> {
        self.api
            .github_apply(actor, ciphertext, self.prior.as_ref().ok_or(Threw)?, site)
            .map_err(|_| Threw)
    }
    fn installation(&mut self) -> Done<Snapshot> {
        Ok(reader::Reader::new().owner_installation())
    }
    fn log(&mut self, _: &str) {
        tracing::info!("GitHub App operation processed");
    }
    fn take_finish(&mut self, holder: &str, now: i64) -> Done<Option<i64>> {
        self.ledger
            .take_lock(gh::FINISH_LOCK, holder, now, gh::FINISH_LOCK_MS)
            .map_err(|_| Threw)
    }
    fn holds_finish(&mut self, holder: &str) -> Done<bool> {
        self.ledger
            .holds_lock(gh::FINISH_LOCK, holder)
            .map_err(|_| Threw)
    }
    fn release_finish(&mut self, holder: &str) -> Done<()> {
        self.ledger
            .release_lock(gh::FINISH_LOCK, holder)
            .map_err(|_| Threw)
    }
    fn sleep(&mut self, ms: i64) {
        std::thread::sleep(Duration::from_millis(ms.max(0) as u64))
    }
}

async fn admin(web: &web::Web, headers: &HeaderMap) -> Result<Option<String>> {
    if let Some(gate) = &web.access {
        match gate.decide(headers, Access::Owner).await? {
            access::Decision::Allowed { actor } => return Ok(actor),
            access::Decision::Denied => return Ok(None),
            // The legacy sign-in is off (6.4.5): nobody else to ask.
            access::Decision::Absent if gate.sole() => return Ok(None),
            access::Decision::Absent => {}
        }
    }
    // The same nonce-bound identity check as log viewing. Never forward
    // the callback query, state, conversion code or a client-supplied actor.
    let Ok(mut identity) = viewer::identity(web, headers) else {
        return Ok(None);
    };
    if web.access.is_some() {
        let cookies: Vec<_> = identity
            .get_all(header::COOKIE)
            .iter()
            .filter_map(access::without_ours)
            .collect();
        identity.remove(header::COOKIE);
        for cookie in cookies {
            identity.append(header::COOKIE, cookie);
        }
    }
    Ok(viewer::administrator(web.legacy.clone(), identity).await)
}

pub(in crate::service::web) async fn callback(
    web: &web::Web,
    headers: &HeaderMap,
    query: &str,
) -> Result<Response<web::Body>> {
    let location = if let Some(actor) = admin(web, headers).await? {
        let grant = machine_writes::Grant::own(Some(actor), &crate::util::mint_id());
        let query = query.to_owned();
        let answer = machine_writes::GRANT
            .scope(
                grant,
                owned::execute_raw(
                    "settings.github_callback",
                    "github/app".into(),
                    Value::Null,
                    move |ledger, actor| {
                        let _guard = active()?;
                        let api = machines::api().context("controller unavailable")?;
                        let mut host = Host {
                            api: &api,
                            ledger,
                            prior: None,
                        };
                        Ok(Ok(OJson::str(gh::callback(&mut host, Some(actor), &query))))
                    },
                ),
            )
            .await;
        answer
            .ok()
            .and_then(|v| serde_json::from_str::<String>(v.get()).ok())
    } else {
        Some("/settings?tab=accounts&github=failed&reason=other-actor".into())
    };
    redirect(location.as_deref())
}
fn redirect(location: Option<&str>) -> Result<Response<web::Body>> {
    let fallback = "/settings?tab=accounts&github=failed&reason=unknown";
    let location = location
        .filter(|s| {
            matches!(
                s.strip_prefix("/settings?tab=accounts&github="),
                Some(
                    "created"
                        | "pending&reason=apply-refused"
                        | "failed&reason=conversion-failed"
                        | "failed&reason=conversion-timeout"
                        | "failed&reason=state-mismatch"
                        | "failed&reason=other-actor"
                        | "failed&reason=state-expired"
                        | "failed&reason=already-created"
                        | "failed&reason=owner-mismatch"
                        | "failed&reason=seal-failed"
                        | "failed&reason=unknown"
                )
            )
        })
        .unwrap_or(fallback);
    Ok(Response::builder()
        .status(StatusCode::FOUND)
        .header(header::LOCATION, location)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::REFERRER_POLICY, "no-referrer")
        .body(web::full(""))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_queries::deploy::Answer;
    use serde_json::json;
    #[test]
    fn github_owner_lookup_retries_once_and_never_sends_a_grant() {
        let mut calls = vec![];
        let found = lookup_owner("org", |req| {
            let Ask::GithubOwner { path, retry } = req else {
                panic!()
            };
            assert_eq!(path, "/users/org");
            calls.push(*retry);
            Some(if *retry {
                Answer {
                    status: Some(200),
                    json: Some(json!({"id":7})),
                    ..Default::default()
                }
            } else {
                Answer::failed("timeout")
            })
        });
        assert_eq!(calls, [false, true]);
        assert_eq!(found, JsonReply::Ok(json!({"id":7})));
        let refused = lookup_owner("org", |req| {
            assert!(matches!(req, Ask::GithubOwner { retry: false, .. }));
            Some(Answer {
                status: Some(404),
                ..Default::default()
            })
        });
        assert_eq!(refused, JsonReply::Status(Some(404)));
        assert_eq!(
            lookup_owner("../org", |_| panic!()),
            JsonReply::Status(None)
        );
    }
    #[test]
    fn github_callback_is_relative_uncached_and_strips_referrers() {
        for location in [
            None,
            Some("https://example.com/"),
            Some("/settings?tab=accounts&github=created&code=test"),
            Some("/settings?tab=accounts&github=created"),
        ] {
            let reply = redirect(location).unwrap();
            assert_eq!(reply.status(), 302);
            assert!(!reply.headers()[header::LOCATION]
                .to_str()
                .unwrap()
                .contains("code="));
            assert_eq!(reply.headers()[header::CACHE_CONTROL], "no-store");
            assert_eq!(reply.headers()[header::REFERRER_POLICY], "no-referrer");
            assert!(reply.headers()[header::LOCATION]
                .to_str()
                .unwrap()
                .starts_with("/settings?tab=accounts&github="));
        }
    }
}
