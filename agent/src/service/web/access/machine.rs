//! An owner lets a waiting machine in: `POST /access/api/machine/approve`
//! `{id, publicKey, password}`.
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
    pub(super) async fn approve_machine(
        &self,
        parts: &Parts,
        body: Incoming,
        people: Arc<People>,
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
        let Some(_slot) = self.hashing_slot().await else {
            return Ok(unavailable());
        };
        // Read once a slot is held: guesses sent together wait too.
        let user = me.person.username.clone();
        if let Some(wait) = self.waiting(&user) {
            return Ok(too_many(wait));
        }
        let password = field(&form, "password");
        if !blocking(move || people.verify_own_password(&me, &password)).await? {
            self.failed(&user);
            return Ok(recovery::refused(
                &daedalus_people::RecoveryRefusal::Password,
            ));
        }
        self.failures.lock().unwrap().remove(&user);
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
