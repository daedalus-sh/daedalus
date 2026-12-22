//! Settings › Integrations › Cloudflare and Vercel › Replace token (wave
//! 6.5.6): `settings.replace_cloudflare_token` and
//! `settings.replace_vercel_token`, the app's
//! `core/settings/{cloudflare,vercel}-token.ts`.
//!
//! The order is the app's, and the design: the candidate's shape, then a
//! check against the provider by the sealed reader that alone may dial it
//! (the Cloudflare reader, `daedalus_queries::cloudflare::candidate`; the
//! deploy reader, `daedalus_queries::deploy::candidate`), which also refuses
//! the token the box already uses. Only a token that passed is encrypted,
//! here, for the box's key (the controller holds no key that can decrypt it),
//! and the ciphertext goes to its own Apply (`Api::token_apply`). The
//! candidate is never stored, logged or answered; every refusal below is a
//! sentence without it.
use super::{actor, api, jobj, jstr, not_ok, ok_with, raw_j, Boxed};
use crate::controller::api::{apply::Token, Api};
use crate::service::web::operations::{input, Context, OpError, Reply};
use crate::service::web::reports::J;
use daedalus_controller_core::vault;
use daedalus_queries::cloudflare::candidate as cf;
use daedalus_queries::deploy::candidate as vc;
use serde_json::Value;
use std::io::{Read, Write};
use std::time::Duration;

/// The check's five calls end within 19 s (agent/edge/src/cloudflare.rs).
const CF_WAIT: Duration = Duration::from_secs(20);
/// The Vercel check's few GETs (agent/edge/src/deploy.rs).
const VC_WAIT: Duration = Duration::from_secs(20);

/// `obj({ token: str })`: the app's validator, whose refusal is its 500.
fn token_of(value: Value) -> Result<String, OpError> {
    #[derive(serde::Deserialize)]
    struct In {
        token: Value,
    }
    let In { token } = input(value)?;
    token.as_str().map(str::to_owned).ok_or(OpError::Failed)
}

/// The candidate checked by the Cloudflare reader: the zone names, or why not.
async fn check_cloudflare(token: String) -> Result<Vec<String>, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    const NO_ANSWER: &str = "Cloudflare did not answer; nothing was changed.";
    let socket = std::env::var_os("DAEDALUS_CLOUDFLARE_SOCKET")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(NO_ANSWER)?;
    let ask = async {
        let mut s = crate::os::neighbours::UnixStream::connect(&socket)
            .await
            .ok()?;
        let peer = crate::service::edge::adapter_uid("CLOUDFLARE");
        if peer.is_none() || Some(s.peer_cred().ok()?.uid()) != peer {
            return None;
        }
        s.write_all(&cf::FRAME).await.ok()?;
        s.write_all(token.as_bytes()).await.ok()?;
        s.shutdown().await.ok()?;
        let mut body = Vec::new();
        (&mut s)
            .take(cf::REPLY as u64 + 1)
            .read_to_end(&mut body)
            .await
            .ok()?;
        (body.len() <= cf::REPLY).then_some(body)
    };
    let body = tokio::time::timeout(CF_WAIT, ask)
        .await
        .ok()
        .flatten()
        .ok_or(NO_ANSWER)?;
    let reply: Value = serde_json::from_slice(&body).map_err(|_| NO_ANSWER)?;
    match (&reply["ok"], &reply["zones"], &reply["reason"]) {
        (Value::Bool(true), Value::Array(z), _) => Ok(z
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()),
        (Value::Bool(false), _, Value::String(r)) => Err(r.clone()),
        _ => Err(NO_ANSWER.into()),
    }
}

/// The candidate checked by the deploy reader: who it reads as, or why not.
fn check_vercel(token: String) -> Result<String, String> {
    use daedalus_queries::deploy::{Answer, Ask, REPLY};
    const NO_ANSWER: &str = "Not applied: Vercel did not answer.";
    let ask = || -> Option<Answer> {
        let socket = std::env::var_os("DAEDALUS_DEPLOY_READER").filter(|v| !v.is_empty())?;
        let uid: u32 = std::env::var("DAEDALUS_DEPLOY_READER_UID")
            .ok()?
            .parse()
            .ok()?;
        let mut s = crate::os::neighbours::blocking::UnixStream::connect(socket).ok()?;
        if crate::os::neighbours::peer_uid(&s) != Some(uid) {
            return None;
        }
        s.set_read_timeout(Some(VC_WAIT)).ok()?;
        s.set_write_timeout(Some(VC_WAIT)).ok()?;
        let frame = Ask::VercelCandidate {
            token: vc::Candidate(token),
        }
        .frame();
        s.write_all(&frame).ok()?;
        s.shutdown(std::net::Shutdown::Write).ok()?;
        let mut back = Vec::new();
        s.take(REPLY as u64 + 1).read_to_end(&mut back).ok()?;
        (back.len() <= REPLY)
            .then(|| serde_json::from_slice(&back).ok())
            .flatten()
    };
    let json = ask().and_then(|a| a.json).ok_or(NO_ANSWER)?;
    match (&json["ok"], &json["user"], &json["reason"]) {
        (Value::Bool(true), Value::String(u), _) => Ok(u.clone()),
        (Value::Bool(false), _, Value::String(r)) => Err(r.clone()),
        _ => Err(NO_ANSWER.into()),
    }
}

/// `sealForVault`: the token encrypted for the box's key by the static sops
/// the host names, checked to be a sops file of the site's recipients that
/// does not hold the value. The reason is the app's wording when it fails.
fn seal(token: &str, kind: Token) -> Result<String, String> {
    let input = match kind {
        Token::Cloudflare => vault::Input::Cloudflare(token),
        Token::Vercel => vault::Input::Vercel(token),
    };
    let failed =
        || "the token could not be encrypted for the vault; nothing was changed".to_owned();
    let path = |name: &str| {
        std::env::var_os(name)
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let pins = Api::deploy_recipients().map_err(|_| failed())?;
    let config = path("DAEDALUS_DEPLOY_SOPS_CONFIG").ok_or_else(failed)?;
    let mut command = std::process::Command::new(path("DAEDALUS_DEPLOY_SOPS").ok_or_else(failed)?);
    command
        .env_clear()
        .env("HOME", "/nonexistent")
        .current_dir(config.parent().ok_or_else(failed)?)
        .arg("--config")
        .arg(&config)
        .args([
            "encrypt",
            "--input-type",
            input.format(),
            "--output-type",
            input.format(),
            "--filename-override",
            input.path(),
        ]);
    let encrypted =
        super::super::deploy::writes::secret::encrypt(command, token, Duration::from_secs(30))
            .map_err(|_| failed())?;
    if !input.accepts(&encrypted, &pins)
        || vault::check_app_secret(&encrypted, &pins, token).is_err()
    {
        return Err(failed());
    }
    String::from_utf8(encrypted).map_err(|_| failed())
}

/// The sealed token's own Apply: its run id, or why it was not started. It
/// drops the kept integration checks, which would answer for the old token
/// (deploy/site_state/integrations.rs `invalidate`).
async fn publish(actor: String, kind: Token, ciphertext: String) -> Result<String, String> {
    let started = api(move |a| a.token_apply(&actor, kind, &ciphertext)).await;
    crate::service::web::deploy::site_state::invalidate_integrations();
    match started {
        Ok(Ok(Ok(id))) => Ok(id),
        Ok(Ok(Err(reason))) => Err(reason),
        Ok(Err(e)) => Err(e.msg),
        Err(_) => Err("the apply could not be started".into()),
    }
}

/// `settings.replace_cloudflare_token` (`replaceCloudflareTokenFn`):
/// `{ ok: true, value: { id, zones } }` or `{ ok: false, reason }`.
pub(in crate::service::web) fn replace_cloudflare_entry(_: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let raw = token_of(value)?;
        let actor = actor()?;
        let token = raw.trim().to_owned();
        if let Some(shape) = cf::shape_error(&token) {
            return raw_j(&not_ok(shape));
        }
        let zones = match check_cloudflare(token.clone()).await {
            Ok(z) => z,
            Err(reason) => return raw_j(&not_ok(&reason)),
        };
        let sealed = tokio::task::spawn_blocking(move || seal(&token, Token::Cloudflare))
            .await
            .map_err(|_| OpError::Failed)?;
        let ciphertext = match sealed {
            Ok(c) => c,
            Err(reason) => return raw_j(&not_ok(&reason)),
        };
        answer(
            publish(actor, Token::Cloudflare, ciphertext).await,
            "zones",
            J::Arr(zones.iter().map(|z| jstr(z)).collect()),
        )
    })
}

/// `settings.replace_vercel_token` (`replaceVercelTokenFn`):
/// `{ ok: true, value: { id, user } }` or `{ ok: false, reason }`.
pub(in crate::service::web) fn replace_vercel_entry(_: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let raw = token_of(value)?;
        let actor = actor()?;
        let token = raw.trim().to_owned();
        if let Some(shape) = vc::shape_error(&token) {
            return raw_j(&not_ok(shape));
        }
        let checked = {
            let token = token.clone();
            tokio::task::spawn_blocking(move || check_vercel(token))
                .await
                .map_err(|_| OpError::Failed)?
        };
        let user = match checked {
            Ok(u) => u,
            Err(reason) => return raw_j(&not_ok(&reason)),
        };
        let sealed = tokio::task::spawn_blocking(move || seal(&token, Token::Vercel))
            .await
            .map_err(|_| OpError::Failed)?;
        let ciphertext = match sealed {
            Ok(c) => c,
            Err(reason) => return raw_j(&not_ok(&reason)),
        };
        answer(
            publish(actor, Token::Vercel, ciphertext).await,
            "user",
            jstr(&user),
        )
    })
}

fn answer(started: Result<String, String>, key: &str, extra: J) -> Reply {
    match started {
        Ok(id) => raw_j(&ok_with(vec![(
            "value",
            jobj(vec![("id", jstr(&id)), (key, extra)]),
        )])),
        Err(reason) => raw_j(&not_ok(&reason)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_validator_is_the_apps() {
        assert_eq!(token_of(serde_json::json!({"token": "x"})).unwrap(), "x");
        assert!(token_of(serde_json::json!({"token": 1})).is_err());
        assert!(token_of(serde_json::json!({})).is_err());
    }

    #[test]
    fn an_apply_started_answers_its_id_and_what_was_proven() {
        let ok = answer(Ok("run1".into()), "user", jstr("me")).unwrap();
        assert_eq!(ok.get(), r#"{"ok":true,"value":{"id":"run1","user":"me"}}"#);
        let refused = answer(Err("busy".into()), "user", jstr("me")).unwrap();
        assert_eq!(refused.get(), r#"{"ok":false,"reason":"busy"}"#);
    }
}
