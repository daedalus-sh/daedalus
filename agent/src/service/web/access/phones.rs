//! The paired devices, phones and computers' apps, for an owner. One joins with a
//! code this page shows and one approval, and every one is listed, changed and revoked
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
pub(super) struct Asker {
    pub(super) me: Principal,
    pub(super) session: Zeroizing<[u8; 32]>,
}

impl Gate {
    pub(super) async fn asker(&self, headers: &HeaderMap) -> Result<Result<Asker, Response<Body>>> {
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
                "This home cannot add phones or tablets yet.",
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
            "phones/add" if !self.names.found() => Ok(fail(
                StatusCode::CONFLICT,
                "code",
                "Scan your home's code with the phone.",
            )),
            "phones/add" => {
                let Some(level) = level else {
                    return Ok(choose());
                };
                let user = field(&form, "username");
                let origin = self.names.of(&parts.headers);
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
                    .password_again(&people, &asker.me, field(&form, "password"))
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
                        conflict(
                            "That request is over. If the phone is in the list, revoke it there.",
                        )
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
                        .password_again(&people, &asker.me, field(&form, "password"))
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
                    // Its row in machine.list, once it has reported.
                    "node": crate::identity::node_id_of(&g.subject),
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
        Ok(json!({ "tunnels": self.has_tunnels(), "phones": phones, "joining": joining }))
    }

    fn offer(&self, origin: &str, session: [u8; 32], whom: For) -> Result<Response<Body>> {
        let at = now();
        let ticket = daedalus_core::joining::Ticket::new(origin, &self.identity())?;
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
        Ok(match self.issue(session, id, key) {
            Ok(()) => ok(),
            Err(error) => {
                tracing::warn!(%error, "a phone's approval was refused");
                conflict("This request can no longer be approved. Show a new code and scan it.")
            }
        })
    }

    /// The owner said this phone, met by a code, is theirs: it may claim one
    /// ticket, whose secret only the two of them know.
    pub(super) fn expect_met(
        &self,
        origin: &str,
        session: [u8; 32],
        whom: For,
        key: [u8; 32],
        secret: Zeroizing<[u8; 32]>,
    ) -> Result<String> {
        let home = self.identity().public_key().to_bytes();
        let pin = crate::identity::digest(&home);
        let ticket = daedalus_core::joining::Ticket::shared(origin, pin, secret)?;
        self.tickets()
            .open_met(session, whom, ticket.id(), key, now())
    }
    /// It claimed that ticket: approved at once, or told no.
    pub(super) fn approve_met(&self, session: &[u8; 32], id: &str, key: &[u8; 32]) -> Result<()> {
        self.issue(session, id, key).inspect_err(|error| {
            tracing::warn!(%error, "a phone met by a code was not let in");
            self.decline(session, id);
        })
    }

    fn issue(&self, session: &[u8; 32], id: &str, key: &[u8; 32]) -> Result<()> {
        use crate::controller::enrollment::Approval;
        use daedalus_core::invitation::Purpose;
        let mut tickets = self.tickets();
        tickets.approve(session, id, key, now(), |whom, claimant| {
            self.patient(|host| {
                host.issue_device(
                    session,
                    Approval {
                        person: whom.person,
                        role: whom.role,
                        purpose: Purpose::Device,
                        key: *claimant.key,
                        remote: claimant.tunnel,
                    },
                    whom.level,
                    claimant.name,
                )
            })
        })
    }

    pub(super) fn decline(&self, session: &[u8; 32], id: &str) -> bool {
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

#[cfg(all(test, target_os = "linux"))]
mod tests;
