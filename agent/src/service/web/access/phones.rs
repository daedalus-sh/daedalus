//! Wave 6.11.3: phones, for an owner. A phone joins with a code this page
//! shows and one approval, and every phone is listed, changed and revoked
//! here. The same JSON, origin and cookie rules as the rest of `/access/api/`.
//!
//! | endpoint                          | what                                                        |
//! |-----------------------------------|-------------------------------------------------------------|
//! | `GET  /access/api/phones`         | every phone, and this session's own code with its claim      |
//! | `POST /access/api/phones/add`     | `{username, level}` → the link the QR code holds, once       |
//! | `POST /access/api/phones/approve` | `{id, key, password}`: this claim, by this key, may join     |
//! | `POST /access/api/phones/decline` | `{id}`: not this one, or no longer                           |
//! | `POST /access/api/phones/level`   | `{id, level}`, and `password` to let it act                  |
//! | `POST /access/api/phones/revoke`  | `{id}`: its access ends now, its tunnel peer is removed      |
//!
//! `level` is `look` (the phone catalog's reads) or `act` (all of it). The
//! ticket's rules are controller/enrollment/tickets.rs, the grant's are
//! controller/enrollment/grants.rs. This file asks who is at the browser.
use super::enrollment::Enrollment;
use super::*;
use crate::controller::enrollment::tickets::For;
use daedalus_store::ownership::enrollment::grants::devices::Level;
use zeroize::Zeroizing;

/// Whether `path` (below [`PREFIX`]) is one of these.
pub(super) fn owns(path: &str) -> bool {
    path == "phones" || path.starts_with("phones/")
}

fn ok() -> Response<Body> {
    reply(StatusCode::OK, &json!({ "ok": true }))
}
fn conflict(message: &str) -> Response<Body> {
    fail(StatusCode::CONFLICT, "changed", message)
}

/// The owner behind a request: their session's digest is what a ticket and an
/// invitation are bound to.
struct Asker {
    me: Principal,
    session: Zeroizing<[u8; 32]>,
}

impl Gate {
    async fn asker(&self, headers: &HeaderMap) -> Result<Result<Asker, Response<Body>>> {
        let (Some(me), Some(token)) = (self.principal(headers).await?, self.token(headers)) else {
            return Ok(Err(signed_out()));
        };
        if me.person.role != Role::Owner {
            return Ok(Err(refused(&Refusal::Forbidden)));
        }
        Ok(Ok(Asker {
            me,
            session: Zeroizing::new(token.digest()),
        }))
    }

    /// The owner's password, asked again: what an open browser alone must
    /// not do. Counted with their failed sign-ins.
    async fn password_again(
        &self,
        people: &Arc<People>,
        asker: &Asker,
        password: String,
    ) -> Result<Option<Response<Body>>> {
        let user = asker.me.person.username.clone();
        if let Some(res) = self.must_wait(&user) {
            return Ok(Some(res));
        }
        let Some(_slot) = self.hashing_slot().await else {
            return Ok(Some(unavailable()));
        };
        let right = blocking({
            let (people, me) = (people.clone(), asker.me.clone());
            move || people.verify_own_password(&me, &password)
        })
        .await?;
        if right {
            self.failures.lock().unwrap().remove(&user);
            return Ok(None);
        }
        self.failed(&user);
        Ok(Some(recovery::refused(
            &daedalus_people::RecoveryRefusal::Password,
        )))
    }

    pub(super) async fn phones(
        &self,
        parts: &Parts,
        path: &str,
        get: bool,
        post: bool,
        body: Incoming,
        people: Arc<People>,
    ) -> Result<Response<Body>> {
        let Some(enrollment) = self.enrollment.clone() else {
            return Ok(fail(
                StatusCode::NOT_FOUND,
                "off",
                "This box cannot add phones yet.",
            ));
        };
        if get && path == "phones" {
            let asker = match self.asker(&parts.headers).await? {
                Ok(a) => a,
                Err(res) => return Ok(res),
            };
            let listed = blocking(move || {
                let Ok(everyone) = people.list(&asker.me, now())? else {
                    return Ok(None);
                };
                let names: Vec<_> = everyone.into_iter().map(|(p, _)| p).collect();
                enrollment.phones(&asker.session, &names).map(Some)
            })
            .await?;
            return Ok(listed.map_or_else(
                || refused(&Refusal::Forbidden),
                |v| reply(StatusCode::OK, &v),
            ));
        }
        if !post {
            return Ok(fail(StatusCode::METHOD_NOT_ALLOWED, "method", "Use POST."));
        }
        let form = match self.form(&parts.headers, body).await {
            Ok(f) => f,
            Err(res) => return Ok(res),
        };
        let asker = match self.asker(&parts.headers).await? {
            Ok(a) => a,
            Err(res) => return Ok(res),
        };
        let level = Level::parse(&field(&form, "level"));
        let choose = || {
            fail(
                StatusCode::BAD_REQUEST,
                "level",
                "Choose what the phone may do: look, or act.",
            )
        };
        let id = field(&form, "id");
        match path {
            "phones/add" => {
                let Some(level) = level else {
                    return Ok(choose());
                };
                let user = field(&form, "username");
                let origin = self.origin.clone();
                blocking(move || {
                    let Ok(everyone) = people.list(&asker.me, now())? else {
                        return Ok(refused(&Refusal::Forbidden));
                    };
                    let Some((person, _)) = everyone
                        .into_iter()
                        .find(|(p, _)| p.username == user && !p.disabled)
                    else {
                        return Ok(refused(&Refusal::NotFound));
                    };
                    let whom = For {
                        person: person.id,
                        role: person.role,
                        level,
                    };
                    enrollment.offer(&origin, *asker.session, whom)
                })
                .await
            }
            "phones/approve" => {
                let mut key = [0; 32];
                if hex::decode_to_slice(field(&form, "key"), &mut key).is_err() {
                    return Ok(fail(StatusCode::BAD_REQUEST, "key", "Which phone?"));
                }
                // The password first: a wrong one says nothing of the ticket,
                // and leaves it waiting.
                if let Some(res) = self
                    .password_again(&people, &asker, field(&form, "password"))
                    .await?
                {
                    return Ok(res);
                }
                blocking(move || enrollment.approve(&asker.session, &id, &key)).await
            }
            "phones/decline" => {
                blocking(move || {
                    Ok(if enrollment.decline(&asker.session, &id) {
                        ok()
                    } else {
                        conflict("That request is no longer waiting.")
                    })
                })
                .await
            }
            "phones/level" => {
                let Some(level) = level else {
                    return Ok(choose());
                };
                // Letting it act is a new right; taking one away is not.
                if level == Level::Act {
                    if let Some(res) = self
                        .password_again(&people, &asker, field(&form, "password"))
                        .await?
                    {
                        return Ok(res);
                    }
                }
                blocking(move || enrollment.set_level(&asker.session, &id, level)).await
            }
            "phones/revoke" => blocking(move || enrollment.revoke(&asker.session, &id)).await,
            _ => Ok(fail(
                StatusCode::NOT_FOUND,
                "not-found",
                "No such endpoint.",
            )),
        }
    }
}

const GONE: &str = "That phone is no longer in the list. Load the page again.";

fn exchange(id: &str) -> Option<[u8; 32]> {
    let mut exchange = [0; 32];
    hex::decode_to_slice(id, &mut exchange).ok()?;
    Some(exchange)
}

impl Enrollment {
    fn phones(&self, session: &[u8; 32], people: &[daedalus_people::Person]) -> Result<Value> {
        let grants = self.patient(|host| host.grants(session))?;
        let phones: Vec<Value> = grants
            .iter()
            .filter(|g| g.device && g.state != "preparing")
            .map(|g| {
                let facts = g.device_facts.as_ref();
                json!({
                    "id": hex::encode(g.exchange),
                    "username": g.username,
                    "name": facts.map_or("Phone", |f| &f.name),
                    "level": facts.map(|f| f.level.name()),
                    "seenAt": facts.and_then(|f| f.seen),
                    "addedAt": g.started,
                    // Revoked, its tunnel peer not yet confirmed gone.
                    "leaving": g.state != "active",
                })
            })
            .collect();
        let joining = self.tickets().view(session, now()).map(|v| {
            json!({
                "id": v.id,
                "username": people.iter().find(|p| p.id == v.person).map(|p| &p.username),
                "level": v.level.name(),
                "expiresAt": v.expires,
                "state": v.state,
                "phone": v.joiner.map(|(key, name, digits)| json!({
                    "key": key,
                    "name": name,
                    "digits": digits,
                })),
            })
        });
        Ok(json!({ "canAdd": self.has_tunnels(), "phones": phones, "joining": joining }))
    }

    fn offer(&self, origin: &str, session: [u8; 32], whom: For) -> Result<Response<Body>> {
        if !self.has_tunnels() {
            return Ok(conflict("This box cannot make tunnels yet."));
        }
        let at = now();
        let ticket = daedalus_core::joining::Ticket::new(origin, self.identity())?;
        let Ok(id) = self.tickets().open(session, whom, ticket.id(), at) else {
            return Ok(fail(
                StatusCode::TOO_MANY_REQUESTS,
                "waiting",
                "Too many phones are being added. Try again in a few minutes.",
            ));
        };
        Ok(reply(
            StatusCode::OK,
            &json!({
                "id": id,
                "link": ticket.link()?.as_str(),
                "expiresAt": at + daedalus_core::joining::TICKET_SECONDS,
            }),
        ))
    }

    fn approve(&self, session: &[u8; 32], id: &str, key: &[u8; 32]) -> Result<Response<Body>> {
        use crate::controller::enrollment::Approval;
        use daedalus_core::invitation::Purpose;
        let mut tickets = self.tickets();
        let approved = tickets.approve(session, id, key, now(), |whom, key, name| {
            self.patient(|host| {
                host.issue_device(
                    session,
                    Approval {
                        person: whom.person,
                        role: whom.role,
                        purpose: Purpose::Device,
                        key: *key,
                        remote: true,
                    },
                    whom.level,
                    name,
                )
            })
        });
        Ok(match approved {
            Ok(()) => ok(),
            Err(error) => {
                tracing::warn!(%error, "a phone's approval was refused");
                conflict("This request can no longer be approved. Show a new code and scan it.")
            }
        })
    }

    fn decline(&self, session: &[u8; 32], id: &str) -> bool {
        self.tickets().decline(session, id, now())
    }

    fn set_level(&self, session: &[u8; 32], id: &str, level: Level) -> Result<Response<Body>> {
        let Some(exchange) = self.phone(session, id)? else {
            return Ok(conflict(GONE));
        };
        self.patient(|host| host.set_level(session, &exchange, level))?;
        Ok(ok())
    }

    /// The grant ends first, and with it every open link and token. The peer
    /// is removed in the same request, or by the cleanup worker until the
    /// provider confirms it.
    fn revoke(&self, session: &[u8; 32], id: &str) -> Result<Response<Body>> {
        let Some(exchange) = self.phone(session, id)? else {
            return Ok(conflict(GONE));
        };
        self.patient(|host| host.revoke(session, &exchange))?;
        let removed = self.remove_peers();
        if let Err(error) = &removed {
            tracing::warn!(%error, "a revoked phone's tunnel peer is still to be removed");
        }
        Ok(reply(
            StatusCode::OK,
            &json!({ "ok": true, "tunnelRemoved": removed.is_ok() }),
        ))
    }

    /// The active grant `id` names, a phone's and never a machine's.
    fn phone(&self, session: &[u8; 32], id: &str) -> Result<Option<[u8; 32]>> {
        let Some(exchange) = exchange(id) else {
            return Ok(None);
        };
        let grants = self.patient(|host| host.grants(session))?;
        Ok(grants
            .iter()
            .any(|g| g.device && g.exchange == exchange && g.state == "active")
            .then_some(exchange))
    }
}

#[cfg(test)]
mod tests;
