//! Passkeys at the door (agent/people/src/passkey.rs holds the rules). The
//! same JSON, origin and cookie rules as the rest of `/access/api/`. Making
//! the first owner and signing in take `passkey` in the password's place, at
//! their own endpoints.
//!
//! | endpoint                          | who       | what                                       |
//! |-----------------------------------|-----------|--------------------------------------------|
//! | `POST /access/api/passkey/start`  | anyone    | `{code?}` → a question for the browser; with a setup code, only while that one works |
//! | `POST /access/api/passkey/again`  | signed in | `{passkey}` → a word that is their password once |
//! | `GET  /access/api/passkeys`       | signed in | whether they have a password, and their passkeys |
//! | `POST /access/api/passkey/add`    | signed in | `{password, passkey}`                      |
//! | `POST /access/api/passkey/remove` | signed in | `{id}`, never their last way in            |
use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use daedalus_people::passkey::Page;

pub(super) fn owns(path: &str) -> bool {
    path == "passkeys" || path.starts_with("passkey/")
}

impl Gate {
    /// The page behind a request whose Host was checked.
    pub(super) fn page(&self, headers: &HeaderMap) -> Page {
        let origin = self.names.of(headers);
        let host = origin.split_once("://").map_or("", |(_, h)| h);
        let name = host
            .rsplit_once(':')
            .filter(|(_, port)| port.parse::<u16>().is_ok())
            .map_or(host, |(name, _)| name)
            .to_owned();
        Page { origin, name }
    }

    pub(super) async fn passkeys(
        &self,
        parts: &Parts,
        path: &str,
        get: bool,
        post: bool,
        body: Incoming,
        people: Arc<People>,
    ) -> Result<Response<Body>> {
        if get && path == "passkeys" {
            let Some(me) = self.principal(&parts.headers).await? else {
                return Ok(signed_out());
            };
            let (password, keys) = blocking(move || people.ways_in(&me)).await?;
            let keys: Vec<Value> = keys
                .iter()
                .map(|k| {
                    json!({
                        "id": URL_SAFE_NO_PAD.encode(&k.id),
                        "createdAt": k.created_at,
                        "usedAt": k.used_at,
                    })
                })
                .collect();
            return Ok(reply(
                StatusCode::OK,
                &json!({ "password": password, "passkeys": keys }),
            ));
        }
        if !post {
            return Ok(fail(StatusCode::METHOD_NOT_ALLOWED, "method", "Use POST."));
        }
        let form = match self.form(&parts.headers, body).await {
            Ok(f) => f,
            Err(res) => return Ok(res),
        };
        let page = self.page(&parts.headers);
        if path == "passkey/start" {
            let (code, name) = (form.get("code").cloned(), page.name);
            let asked = blocking(move || {
                let at = now();
                if let Some(code) = code {
                    if let Err(r) = people.setup_code_works(&code, at)? {
                        return Ok(Err(r));
                    }
                }
                Ok(Ok(people.passkey_challenge(at)))
            })
            .await?;
            return Ok(match asked {
                Ok(challenge) => reply(
                    StatusCode::OK,
                    &json!({ "challenge": challenge, "name": name }),
                ),
                Err(r) => refused(&r),
            });
        }
        let Some(me) = self.principal(&parts.headers).await? else {
            return Ok(signed_out());
        };
        let answer = field(&form, "passkey");
        let done = match path {
            "passkey/again" => blocking(move || people.passkey_again(&me, &answer, &page, now()))
                .await?
                .map(|word| json!({ "word": word })),
            "passkey/add" => {
                let (user, password) = (me.person.username.clone(), field(&form, "password"));
                let added = self
                    .guess(
                        &user,
                        |r| *r == Refusal::Credentials,
                        move || people.add_passkey(&me, &password, &answer, &page, now()),
                    )
                    .await?;
                match added {
                    Ok(Err(Refusal::Credentials)) => {
                        return Ok(recovery::refused(
                            &daedalus_people::RecoveryRefusal::Password,
                        ))
                    }
                    Ok(done) => done.map(|()| json!({ "ok": true })),
                    Err(res) => return Ok(res),
                }
            }
            "passkey/remove" => {
                let id = field(&form, "id");
                blocking(move || people.remove_passkey(&me, &id, now()))
                    .await?
                    .map(|()| json!({ "ok": true }))
            }
            _ => {
                return Ok(fail(
                    StatusCode::NOT_FOUND,
                    "not-found",
                    "No such endpoint.",
                ))
            }
        };
        Ok(match done {
            Ok(v) => reply(StatusCode::OK, &v),
            Err(r) => refused(&r),
        })
    }
}
