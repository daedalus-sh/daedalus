//! An owner lets a waiting machine in: `POST /access/api/machine/approve`
//! `{id, publicKey, password}`. Or says it is not theirs: `machine/refuse`
//! `{id, publicKey}` ends its wait and keeps its address from asking again
//! for ten minutes. That gives nobody a right, so it asks no password.
//!
//! Here and not among the operations, because it reads a password: nothing
//! that passes this door is journalled, logged or kept with a run.
//!
//! The password is asked again so that a browser left open, or a session
//! taken from one, cannot add a machine. A wrong one changes nothing and
//! counts with the sign-in's failures for that name. `publicKey` is the
//! whole key the page showed: the registry approves that key or none
//! (link/registry.rs `approve`), so a row that changed under the owner's
//! eyes is never what they approve. The store reads the session, the role
//! and the authority once more in the transaction that writes the grant.
use super::*;
use anyhow::Context as _;
use daedalus_core::identity::node_id_of;
use sha2::{Digest, Sha256};

/// The key an approval names, when it is the key of `id`.
fn key_of(id: &str, public_key: &str) -> Option<[u8; 32]> {
    let mut key = [0; 32];
    if public_key.bytes().any(|b| b.is_ascii_uppercase()) {
        return None;
    }
    hex::decode_to_slice(public_key, &mut key).ok()?;
    (node_id_of(&key) == id).then_some(key)
}

impl Gate {
    pub(super) async fn decide_machine(
        &self,
        parts: &Parts,
        body: Incoming,
        people: Arc<People>,
        approve: bool,
    ) -> Result<Response<Body>> {
        let form = match self.form(&parts.headers, body).await {
            Ok(f) => f,
            Err(res) => return Ok(res),
        };
        let (Some(me), Some(token)) = (
            self.principal(&parts.headers).await?,
            self.token(&parts.headers),
        ) else {
            return Ok(signed_out());
        };
        if me.person.role != Role::Owner {
            return Ok(refused(&Refusal::Forbidden));
        }
        let id = field(&form, "id");
        let Some(key) = key_of(&id, &field(&form, "publicKey")) else {
            return Ok(fail(
                StatusCode::BAD_REQUEST,
                "machine",
                "That is not a machine and its key.",
            ));
        };
        let user = me.person.username.clone();
        if !approve {
            let ended = blocking(move || {
                let api = super::super::machines::api().context("the controller is starting")?;
                let ended = api.turn_away_machine(&id, &key)?;
                if ended {
                    tracing::warn!(node = %id, person = %user, "a machine was turned away");
                }
                Ok(ended)
            })
            .await?;
            return Ok(if ended {
                reply(StatusCode::OK, &json!({ "ok": true }))
            } else {
                fail(
                    StatusCode::CONFLICT,
                    "changed",
                    "This computer is not waiting any more. Look at the list again.",
                )
            });
        }
        if let Some(res) = self
            .password_again(&people, &me, field(&form, "password"))
            .await?
        {
            return Ok(res);
        }
        let session = Sha256::digest(token.as_str()).into();
        let approved = blocking(move || {
            let api = super::super::machines::api().context("the controller is starting")?;
            let approved = api.approve_machine(&id, &key, &session)?;
            if approved {
                tracing::warn!(node = %id, person = %user, "a machine was let in");
                crate::service::machines_owner::tail::after_decision(&api);
            }
            Ok(approved)
        })
        .await;
        Ok(match approved {
            Ok(true) => reply(StatusCode::OK, &json!({ "ok": true })),
            Ok(false) => fail(
                StatusCode::CONFLICT,
                "changed",
                "This computer is not waiting any more, or it came back with another key. Nothing was approved. Look at the list again.",
            ),
            Err(error) => {
                tracing::error!(error = %format!("{error:#}"), "a machine was not approved");
                fail(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "unavailable",
                    "The computer was not approved. Look at the list, and try again.",
                )
            }
        })
    }
}
