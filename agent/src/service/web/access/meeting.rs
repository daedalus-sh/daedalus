//! Joining by a code, for an owner: the page shows the home's code, says who
//! came by it, and takes the owner's answer (controller/meeting.rs). The same
//! JSON, origin and cookie rules as the rest of `/access/api/`.
//!
//! | endpoint                          | what                                                        |
//! |-----------------------------------|-------------------------------------------------------------|
//! | `GET  /access/api/meeting`        | whether codes can be used now, and the one there is          |
//! | `POST /access/api/meeting/show`   | the code there is, or a new one                              |
//! | `POST /access/api/meeting/mine`   | `{id, key, password}`, and `level` for a phone: it is theirs |
//! | `POST /access/api/meeting/refuse` | `{id, key}`: it is not                                       |
//!
//! `id` and `key` are what the page showed, so the answer is about that one or
//! nobody. The password is asked again as machine.rs says. A computer is let in
//! as an approval there lets it in; a phone gets its grant as phones.rs gives
//! one, for the person who answers.
use super::phones::Asker;
use super::*;
use crate::controller::{
    enrollment::tickets::For,
    link::Registry,
    meeting::{Heard, Meetings, View, Yes},
};
use daedalus_store::ownership::enrollment::grants::devices::Level;

/// Whether `path` (below [`PREFIX`]) is one of these.
pub(super) fn owns(path: &str) -> bool {
    path == "meeting" || path.starts_with("meeting/")
}

fn shown(on: bool, view: Option<View>) -> Response<Body> {
    let now = view.map(|v| {
        json!({
            "id": v.id,
            "stage": v.stage.name(),
            "code": v.code,
            "link": v.link,
            "until": v.until,
            "why": v.why,
            "them": v.them.map(|c| json!({
                "name": c.name,
                "system": c.system.name(),
                "phone": c.system.phone(),
                "key": hex::encode(c.key.0),
            })),
        })
    });
    reply(StatusCode::OK, &json!({ "on": on, "now": now }))
}
fn off() -> Response<Body> {
    fail(
        StatusCode::SERVICE_UNAVAILABLE,
        "off",
        "Codes cannot be used right now. Join without one, or try again later.",
    )
}

impl Gate {
    pub(super) fn registry(&self) -> Option<Arc<Registry>> {
        #[cfg(test)]
        if let Some(registry) = &self.registry {
            return Some(registry.clone());
        }
        super::super::machines::api()?.registry().cloned()
    }

    pub(super) async fn meeting(
        &self,
        parts: &Parts,
        path: &str,
        get: bool,
        post: bool,
        body: Incoming,
        people: Arc<People>,
    ) -> Result<Response<Body>> {
        let form = match post {
            true => match self.form(&parts.headers, body).await {
                Ok(f) => f,
                Err(res) => return Ok(res),
            },
            false => HashMap::new(),
        };
        let asker = match self.asker(&parts.headers).await? {
            Ok(a) => a,
            Err(res) => return Ok(res),
        };
        let registry = self.registry();
        let Some((registry, meetings)) =
            registry.and_then(|r| r.meetings().cloned().map(|m| (r, m)))
        else {
            return Ok(if get { shown(false, None) } else { off() });
        };
        match (path, get, post) {
            ("meeting", true, _) => {
                blocking(move || Ok(shown(meetings.on(), meetings.view()))).await
            }
            ("meeting/show", _, true) => {
                blocking(move || {
                    Ok(match meetings.show() {
                        Ok(view) => shown(true, Some(view)),
                        Err(error) => {
                            tracing::warn!(%error, "a code was not made");
                            off()
                        }
                    })
                })
                .await
            }
            ("meeting/mine" | "meeting/refuse", _, true) => {
                let mut key = [0; 32];
                let Ok(()) = hex::decode_to_slice(field(&form, "key"), &mut key) else {
                    return Ok(fail(StatusCode::BAD_REQUEST, "key", "Which one?"));
                };
                let id = field(&form, "id");
                let yes = if path == "meeting/mine" {
                    let password = field(&form, "password");
                    if let Some(res) = self.password_again(&people, &asker.me, password).await? {
                        return Ok(res);
                    }
                    let origin = self.names.for_phones(&parts.headers);
                    match self.yes(&registry, &meetings, &asker, &form, origin) {
                        Ok(yes) => Some(yes),
                        Err(res) => return Ok(res),
                    }
                } else {
                    None
                };
                Ok(match meetings.answer(&id, &key, yes) {
                    Ok(()) => shown(true, meetings.view()),
                    Err(_) => fail(
                        StatusCode::CONFLICT,
                        "changed",
                        "It is not waiting any more. Show a new code and try again.",
                    ),
                })
            }
            _ => Ok(fail(
                StatusCode::NOT_FOUND,
                "not-found",
                "No such endpoint.",
            )),
        }
    }

    /// What this owner's yes does, for the one the page shows.
    fn yes(
        &self,
        registry: &Arc<Registry>,
        meetings: &Meetings,
        asker: &Asker,
        form: &HashMap<String, String>,
        origin: String,
    ) -> Result<Yes, Response<Body>> {
        let (session, user) = (*asker.session, asker.me.person.username.clone());
        let phone = meetings
            .view()
            .and_then(|v| v.them)
            .is_some_and(|c| c.system.phone());
        if !phone {
            let Yes { before, after } = registry.welcome(session);
            return Ok(Yes {
                before,
                after: Box::new(move |card, heard| {
                    after(card, heard)?;
                    if heard == Heard::Same {
                        tracing::warn!(name = %card.name, person = %user, "a computer joined by a code");
                        if let Some(api) = super::super::machines::api() {
                            crate::service::machines_owner::tail::after_decision(&api);
                        }
                    }
                    Ok(())
                }),
            });
        }
        let Some(enrollment) = self.enrollment.clone() else {
            return Err(fail(
                StatusCode::NOT_FOUND,
                "off",
                "This home cannot add phones or tablets yet.",
            ));
        };
        let Some(level) = Level::parse(&field(form, "level")) else {
            return Err(fail(
                StatusCode::BAD_REQUEST,
                "level",
                "Choose what the phone may do: look, or act.",
            ));
        };
        let whom = For {
            person: asker.me.person.id,
            role: asker.me.person.role,
            level,
        };
        let (origin, first) = (origin, enrollment.clone());
        let (theirs, over) = (registry.clone(), registry.clone());
        let ticket = Arc::new(Mutex::new(None));
        let made = ticket.clone();
        Ok(Yes {
            before: Box::new(move |card, secret| {
                let id = first.expect_met(&origin, session, whom, card.key.0, secret)?;
                *made.lock().unwrap() = Some(id);
                theirs.expect_phone(card.key.0, true);
                Ok(())
            }),
            after: Box::new(move |card, heard| {
                if heard != Heard::No {
                    tracing::warn!(name = %card.name, person = %user, "a phone joined by a code");
                } else if let Some(id) = ticket.lock().unwrap().take() {
                    enrollment.decline(&session, &id);
                    over.expect_phone(card.key.0, false);
                }
                Ok(())
            }),
        })
    }
}
