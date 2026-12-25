//! Wave 6.4.4: the recovery key and the console code at the door
//! (agent/people/src/recovery.rs holds the rules). The same JSON, origin and
//! cookie rules as the rest of `/access/api/`: nothing here asks Pocket ID, Node or a paired device.
//!
//! | endpoint                                    | who      | what                                              |
//! |---------------------------------------------|----------|---------------------------------------------------|
//! | `GET  /access/api/recover`                  | anyone   | whether the box can print a console code          |
//! | `POST /access/api/recover/key`              | anyone   | `{key, password}` → owner session + next key      |
//! | `POST /access/api/recover/console`          | anyone   | `{code, username, password}` → the same           |
//! | `POST /access/api/recover/console-print`    | anyone   | asks the box to print a code on its own console   |
//! | `GET  /access/api/recovery`                 | owner    | whether they hold a key; an outstanding code      |
//! | `POST /access/api/recovery/rotate`          | owner    | `{password}` → a new key, shown once              |
//! | `POST /access/api/recovery/revoke`          | owner    | `{password}`: their key ends now                  |
//! | `POST /access/api/recovery/console-cancel`  | owner    | any outstanding console code ends now             |
//!
//! A key is in an answer exactly once, under `recoveryKey`: the setup's, a
//! rotation's and each recovery's (the next key). Nothing logs it.
//!
//! **The console print** is a request, not a code: the controller touches
//! `DAEDALUS_CONSOLE_REQUEST`, and the host's root unit beside it
//! (nix/stacks/daedalus/recovery.nix) mints the code and writes it on the
//! box's screen, where only someone standing at the box can read it. Unset,
//! the endpoint is 404. At most one request per [`PRINT_EVERY`] seconds.
use super::*;
use daedalus_people::{RecoveryRefusal, Restored};

pub(super) const PRINT_EVERY: i64 = 120;
static LAST_PRINT: Mutex<i64> = Mutex::new(i64::MIN);

/// Whether `path` (below [`PREFIX`]) is one of these.
pub(super) fn owns(path: &str) -> bool {
    matches!(
        path,
        "recover"
            | "recover/key"
            | "recover/console"
            | "recover/console-print"
            | "recovery"
            | "recovery/rotate"
            | "recovery/revoke"
            | "recovery/console-cancel"
    )
}

/// Where the print request goes, when this host prints codes at all.
fn print_request() -> Option<std::path::PathBuf> {
    std::env::var_os("DAEDALUS_CONSOLE_REQUEST")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub(super) fn wrong_password(r: &RecoveryRefusal) -> bool {
    matches!(r, RecoveryRefusal::Password)
}

pub(super) fn refused(r: &RecoveryRefusal) -> Response<Body> {
    let status = match r {
        RecoveryRefusal::Key | RecoveryRefusal::Code | RecoveryRefusal::Password => {
            StatusCode::FORBIDDEN
        }
        RecoveryRefusal::NotOwner | RecoveryRefusal::WeakPassword => StatusCode::BAD_REQUEST,
        RecoveryRefusal::Forbidden => StatusCode::FORBIDDEN,
    };
    fail(status, r.code(), r.sentence())
}

impl Gate {
    /// The setup's answer: signed in, and the first owner's key once.
    pub(super) async fn set_up(
        &self,
        token: &Token,
        me: &Principal,
        people: Arc<People>,
    ) -> Result<Response<Body>> {
        let key = blocking({
            let me = me.clone();
            move || people.first_recovery_key(&me, now())
        })
        .await
        // The owner exists either way: one without a key makes it on /access.
        .unwrap_or_else(|error| {
            tracing::error!(%error, "first recovery key");
            None
        });
        self.signed_in_with(token, me, key.as_deref())
    }

    fn signed_in_with(
        &self,
        token: &Token,
        me: &Principal,
        key: Option<&str>,
    ) -> Result<Response<Body>> {
        let mut answer = session(Some(me), true);
        answer["recoveryKey"] = key.map_or(Value::Null, Value::from);
        let mut res = reply(StatusCode::OK, &answer);
        res.headers_mut()
            .insert(header::SET_COOKIE, self.cookie(Some(token))?);
        Ok(res)
    }

    pub(super) async fn hashing_slot(&self) -> Option<tokio::sync::SemaphorePermit<'_>> {
        tokio::time::timeout(Duration::from_secs(5), self.hashing.acquire())
            .await
            .ok()
            .and_then(|p| p.ok())
    }

    pub(super) async fn recovery(
        &self,
        parts: &Parts,
        path: &str,
        get: bool,
        post: bool,
        body: Incoming,
        people: Arc<People>,
    ) -> Result<Response<Body>> {
        if get && path == "recover" {
            return Ok(reply(
                StatusCode::OK,
                &json!({ "consolePrint": print_request().is_some() }),
            ));
        }
        if get && path == "recovery" {
            let Some(me) = self.principal(&parts.headers).await? else {
                return Ok(signed_out());
            };
            let status = blocking(move || people.recovery_status(&me, now())).await?;
            return Ok(match status {
                Ok(s) => reply(
                    StatusCode::OK,
                    &json!({
                        "keyMadeAt": s.key_made_at,
                        "consoleUntil": s.console_until,
                        "consolePrint": print_request().is_some(),
                    }),
                ),
                Err(r) => refused(&r),
            });
        }
        if !post {
            return Ok(fail(StatusCode::METHOD_NOT_ALLOWED, "method", "Use POST."));
        }
        let form = match self.form(&parts.headers, body).await {
            Ok(f) => f,
            Err(res) => return Ok(res),
        };
        match path {
            "recover/key" | "recover/console" => {
                let Some(_slot) = self.hashing_slot().await else {
                    return Ok(unavailable());
                };
                let (password, by_key) = (field(&form, "password"), path == "recover/key");
                let outcome = blocking(move || {
                    if by_key {
                        people.recover_with_key(&field(&form, "key"), &password, now())
                    } else {
                        people.recover_with_console(
                            &field(&form, "code"),
                            &field(&form, "username"),
                            &password,
                            now(),
                        )
                    }
                })
                .await?;
                match outcome {
                    Ok(Restored {
                        token,
                        principal,
                        next_key,
                    }) => {
                        tracing::warn!(
                            person = %principal.person.username,
                            by = if by_key { "recovery key" } else { "console code" },
                            "owner recovered: every earlier session of theirs ended"
                        );
                        self.signed_in_with(&token, &principal, Some(&next_key))
                    }
                    Err(r) => Ok(refused(&r)),
                }
            }
            "recover/console-print" => {
                let Some(file) = print_request() else {
                    return Ok(fail(
                        StatusCode::NOT_FOUND,
                        "no-console",
                        "This home does not print codes on a screen. Run `sudo daedalus-access-console` on it instead.",
                    ));
                };
                let at = now();
                {
                    let mut last = LAST_PRINT.lock().unwrap_or_else(|e| e.into_inner());
                    let wait = last.saturating_add(PRINT_EVERY).saturating_sub(at);
                    if wait > 0 {
                        let mut res = fail(
                            StatusCode::TOO_MANY_REQUESTS,
                            "waiting",
                            &format!("A code was printed a moment ago. Look at the home computer's screen, or ask again in {wait} s."),
                        );
                        res.headers_mut()
                            .insert(header::RETRY_AFTER, HeaderValue::from(wait));
                        return Ok(res);
                    }
                    *last = at;
                }
                blocking(move || Ok(std::fs::write(file, format!("{at}\n"))?)).await?;
                tracing::info!("console code asked for; the box prints it on its screen");
                Ok(reply(StatusCode::OK, &json!({ "printed": true })))
            }
            "recovery/rotate" | "recovery/revoke" | "recovery/console-cancel" => {
                let Some(me) = self.principal(&parts.headers).await? else {
                    return Ok(signed_out());
                };
                let (user, password) = (me.person.username.clone(), field(&form, "password"));
                let answer = match path {
                    "recovery/rotate" => {
                        self.guess(&user, wrong_password, move || {
                            Ok(people
                                .rotate_recovery_key(&me, &password, now())?
                                .map(|key| json!({ "recoveryKey": key })))
                        })
                        .await?
                    }
                    "recovery/revoke" => {
                        self.guess(&user, wrong_password, move || {
                            Ok(people
                                .revoke_recovery_key(&me, &password, now())?
                                .map(|ended| json!({ "revoked": ended })))
                        })
                        .await?
                    }
                    // No password: ending a code takes a right away.
                    _ => Ok(blocking(move || {
                        Ok(people
                            .cancel_console_code(&me, now())?
                            .map(|ended| json!({ "cancelled": ended })))
                    })
                    .await?),
                };
                Ok(match answer {
                    Ok(Ok(v)) => reply(StatusCode::OK, &v),
                    Ok(Err(r)) => refused(&r),
                    Err(res) => res,
                })
            }
            _ => Ok(fail(
                StatusCode::NOT_FOUND,
                "not-found",
                "No such endpoint.",
            )),
        }
    }
}

#[cfg(test)]
mod tests;
