//! The deploy reader's client (wave 6.8.2): GitHub as the App, Vercel, the
//! registry and the apps' icons, asked of the sealed reader the host runs
//! for the controller (`DAEDALUS_DEPLOY_READER`, a socket served to this uid
//! alone; agent/edge/src/deploy.rs). The reader holds read-only grants of
//! its own, one per installation, and the Vercel token; this side holds
//! neither, and the installation facts it reads carry no token.
//!
//! With no reader configured (`fleet.daedalus.deployReader.enable` off),
//! every source answers as [`Unsourced`] does.
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use daedalus_deploy::github_app::{Installation, Snapshot, TrustedAccount};
use daedalus_deploy::offbox::{self, Got, OffboxHost};
use daedalus_deploy::sweep::GhAnswer;
use daedalus_queries::deploy::{Answer, Ask, REPLY};
use serde_json::Value;

use super::reads::Unsourced;

/// The reader's own four seconds a read, and slack.
const WAIT: Duration = Duration::from_secs(8);
/// `GITHUB_TOKEN_MAX_AGE_MS` (host/github-token.ts): an installation file
/// older than this reads as stale.
const MAX_AGE_MS: f64 = 70.0 * 60_000.0;
/// What stands for a token the facts say the file holds. Only its presence
/// is ever read (`publicInstallation`'s `hasToken`); no request is made with
/// it.
const WITHHELD: &str = "withheld";

/// Whether the host runs the reader for this controller.
pub(super) fn configured() -> bool {
    std::env::var_os("DAEDALUS_DEPLOY_READER").is_some_and(|v| !v.is_empty())
}

/// One ask, its answer; None when the reader is not there, is not the
/// adapter nix names, or drops the ask (one it does not allow).
pub(super) fn ask(a: &Ask) -> Option<Answer> {
    let socket = std::env::var_os("DAEDALUS_DEPLOY_READER").filter(|v| !v.is_empty())?;
    let uid: u32 = std::env::var("DAEDALUS_DEPLOY_READER_UID")
        .ok()?
        .parse()
        .ok()?;
    let mut s = UnixStream::connect(socket).ok()?;
    // The reader is the adapter nix names, never whoever took the path.
    if crate::os::peer_uid(&s) != Some(uid) {
        return None;
    }
    s.set_read_timeout(Some(WAIT)).ok()?;
    s.set_write_timeout(Some(WAIT)).ok()?;
    s.write_all(&a.frame()).ok()?;
    s.shutdown(std::net::Shutdown::Write).ok()?;
    let mut back = Vec::new();
    s.take(REPLY as u64 + 1).read_to_end(&mut back).ok()?;
    if back.len() > REPLY {
        return None;
    }
    serde_json::from_slice(&back).ok()
}

// ── the installation files, as Node decodes them ───────────────────────────

/// `NO_INSTALLATION` (host/github-token.ts).
fn no_installation() -> Installation {
    Installation {
        version: 1,
        state: "error".into(),
        reason: Some("the token minter has not published an installation file".into()),
        installation_id: None,
        account: None,
        repository_selection: None,
        token: None,
        expires_at: None,
        missing_permissions: Vec::new(),
        minted_at: String::new(),
    }
}

/// `optional(nullable(str), null)`: absent or null is None; anything but a
/// string fails the decode.
fn opt_str(v: &Value, k: &str) -> Result<Option<String>, ()> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(()),
    }
}

fn account(v: &Value) -> Result<TrustedAccount, ()> {
    Ok(TrustedAccount {
        login: v.get("login").and_then(Value::as_str).ok_or(())?.to_owned(),
        id: v.get("id").and_then(Value::as_i64).ok_or(())?,
    })
}

/// One installation entry; `states` are the ones its decoder admits, and
/// `listed` whether it is an entry of the others' file (its id and account
/// required there, optional in the owner's).
fn installation(v: &Value, states: &[&str], listed: bool) -> Result<Installation, ()> {
    if !v.is_object() {
        return Err(());
    }
    let state = v.get("state").and_then(Value::as_str).ok_or(())?;
    if !states.contains(&state) {
        return Err(());
    }
    let installation_id = match v.get("installationId") {
        Some(Value::Number(n)) => Some(n.as_i64().ok_or(())?),
        None | Some(Value::Null) if !listed => None,
        _ => return Err(()),
    };
    let account = match v.get("account") {
        Some(a @ Value::Object(_)) => Some(account(a)?),
        None | Some(Value::Null) if !listed => None,
        _ => return Err(()),
    };
    let missing_permissions = match v.get("missingPermissions") {
        None => Vec::new(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|p| p.as_str().map(str::to_owned).ok_or(()))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(()),
    };
    Ok(Installation {
        version: 1,
        state: state.to_owned(),
        reason: opt_str(v, "reason")?,
        installation_id,
        account,
        repository_selection: opt_str(v, "repositorySelection")?,
        token: (v.get("hasToken") == Some(&Value::Bool(true))).then(|| WITHHELD.to_owned()),
        expires_at: opt_str(v, "expiresAt")?,
        missing_permissions,
        minted_at: v
            .get("mintedAt")
            .and_then(Value::as_str)
            .ok_or(())?
            .to_owned(),
    })
}

/// `readGithubInstallation` over the published owner's file
/// (`{ mtimeMs, document }` or null).
fn owner_snapshot(file: Option<&Value>, now_ms: f64) -> Snapshot {
    let decoded = file.filter(|f| !f.is_null()).and_then(|f| {
        let doc = f.get("document")?;
        if doc.get("version") != Some(&Value::from(1)) {
            return None;
        }
        let data = installation(doc, &["ok", "not-installed", "error"], false).ok()?;
        Some((data, f.get("mtimeMs").and_then(Value::as_f64)))
    });
    match decoded {
        Some((data, mtime)) => Snapshot {
            available: true,
            stale: mtime.is_some_and(|m| (now_ms - m).max(0.0) > MAX_AGE_MS),
            data,
        },
        None => Snapshot {
            available: false,
            stale: false,
            data: no_installation(),
        },
    }
}

/// `readOtherInstallations(...).data` over the published others' file.
fn others(file: Option<&Value>) -> Vec<Installation> {
    file.and_then(|f| f.get("document"))
        .filter(|d| d.get("version") == Some(&Value::from(1)))
        .and_then(|d| d.get("installations")?.as_array().cloned())
        .and_then(|list| {
            list.iter()
                .map(|i| installation(i, &["ok", "error", "untrusted"], true))
                .collect::<Result<Vec<_>, _>>()
                .ok()
        })
        .unwrap_or_default()
}

// ── the host ───────────────────────────────────────────────────────────────

/// The off-box platforms through the reader; [`Unsourced`] without one. The
/// installation facts are asked once a host, as Node reads its files once a
/// page.
pub(super) struct Reader {
    on: bool,
    facts: Option<Option<Value>>,
}

impl Reader {
    pub(super) fn new() -> Self {
        Reader {
            on: configured(),
            facts: None,
        }
    }

    fn facts(&mut self) -> Option<&Value> {
        if self.facts.is_none() {
            let got = ask(&Ask::Installations).and_then(|a| a.json);
            if got.is_none() {
                Unsourced::note("deploy-reader");
            }
            self.facts = Some(got);
        }
        self.facts.as_ref().and_then(Option::as_ref)
    }

    fn published(&mut self, k: &str) -> Option<Value> {
        self.facts()
            .filter(|f| f.get("published") == Some(&Value::Bool(true)))
            .and_then(|f| f.get(k).cloned())
    }
}

/// `ghFetch`'s answer from the reader's.
fn gh_of(a: Option<Answer>) -> GhAnswer {
    match a {
        None => GhAnswer {
            status: 0,
            body: None,
            error: Some("unreachable".into()),
            retry_after_ms: None,
        },
        Some(a) => GhAnswer {
            status: a.status.unwrap_or(0),
            body: a.json,
            error: a.error,
            retry_after_ms: a.retry_after_ms,
        },
    }
}

/// `getJsonResult`'s answer from the reader's: the body of a 2xx, the
/// status of any other, or why nothing usable came back.
fn got_of(a: Option<Answer>) -> Got {
    let Some(a) = a else {
        return Err(offbox::Failure {
            status: None,
            error: Some("unreachable".into()),
        });
    };
    match (a.status, a.error, a.json) {
        (Some(s), None, Some(json)) if (200..300).contains(&s) => Ok(json),
        (Some(s), None, _) if !(200..300).contains(&s) => Err(offbox::Failure {
            status: Some(s),
            error: None,
        }),
        (_, error, _) => Err(offbox::Failure {
            status: None,
            error: Some(error.unwrap_or_else(|| "malformed".into())),
        }),
    }
}

impl OffboxHost for Reader {
    fn now(&mut self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }
    fn owner_installation(&mut self) -> Snapshot {
        if !self.on {
            return Unsourced.owner_installation();
        }
        let file = self.published("owner");
        owner_snapshot(file.as_ref(), self.now() as f64)
    }
    fn other_installations(&mut self) -> Vec<Installation> {
        if !self.on {
            return Unsourced.other_installations();
        }
        others(self.published("others").as_ref())
    }
    fn gh(&mut self, path: &str, as_: Option<i64>) -> GhAnswer {
        if !self.on {
            return Unsourced.gh(path, as_);
        }
        // `ghFetch`'s own refusal: a path, never a URL.
        if !path.starts_with('/') || path.starts_with("//") {
            return GhAnswer {
                status: 0,
                body: None,
                error: Some("invalid-path".into()),
                retry_after_ms: None,
            };
        }
        let a = Ask::Github {
            path: path.to_owned(),
            installation: as_,
        };
        if !a.allowed() {
            Unsourced::note("github-path-not-allowed");
            return gh_of(None);
        }
        gh_of(ask(&a))
    }
    fn app_names(&mut self) -> Option<Vec<String>> {
        Unsourced.app_names()
    }
    fn vercel_configured(&mut self) -> bool {
        if !self.on {
            return Unsourced.vercel_configured();
        }
        self.facts()
            .and_then(|f| f.get("vercel"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }
    fn vercel(&mut self, path_and_query: &str) -> Got {
        if !self.on {
            return Unsourced.vercel(path_and_query);
        }
        let a = Ask::Vercel {
            path: path_and_query.to_owned(),
        };
        if !a.allowed() {
            Unsourced::note("vercel-path-not-allowed");
            return got_of(None);
        }
        got_of(ask(&a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_owner_s_file_decodes_as_node_s_and_its_age_is_its_staleness() {
        let doc = json!({"version": 1, "state": "ok", "installationId": 9,
            "account": {"login": "o", "id": 1}, "repositorySelection": "all",
            "hasToken": true, "expiresAt": "2030-01-01T00:00:00Z", "mintedAt": "m"});
        let now = 10.0 * MAX_AGE_MS;
        let fresh = owner_snapshot(
            Some(&json!({"mtimeMs": now - 1000.0, "document": doc})),
            now,
        );
        assert!(fresh.available && !fresh.stale);
        assert_eq!(fresh.data.token.as_deref(), Some(WITHHELD));
        assert_eq!(fresh.data.missing_permissions, Vec::<String>::new());
        assert_eq!(fresh.data.reason, None);
        let old = owner_snapshot(Some(&json!({"mtimeMs": 0.0, "document": doc})), now);
        assert!(old.available && old.stale);

        for bad in [
            json!({"mtimeMs": 1, "document": {"version": 2, "state": "ok", "mintedAt": "m"}}),
            json!({"mtimeMs": 1, "document": {"version": 1, "state": "untrusted", "mintedAt": "m"}}),
            json!({"mtimeMs": 1, "document": {"version": 1, "state": "ok"}}),
            json!({"mtimeMs": 1, "document": {"version": 1, "state": "ok", "mintedAt": "m", "reason": 3}}),
            Value::Null,
        ] {
            let s = owner_snapshot(Some(&bad), now);
            assert!(!s.available && !s.stale, "{bad}");
            assert_eq!(s.data, no_installation());
        }
        assert!(!owner_snapshot(None, now).available);
    }

    #[test]
    fn the_others_file_is_all_or_nothing() {
        let entry = |state: &str| {
            json!({"state": state, "installationId": 4, "account": {"login": "x", "id": 2},
                   "hasToken": false, "mintedAt": "m"})
        };
        let file = |list: Vec<Value>| json!({"mtimeMs": 1, "document": {"version": 1, "installations": list}});
        let got = others(Some(&file(vec![entry("ok"), entry("untrusted")])));
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].token, None);
        assert_eq!(got[1].state, "untrusted");
        assert!(others(Some(&file(vec![entry("ok"), entry("not-installed")]))).is_empty());
        assert!(others(None).is_empty());
    }

    #[test]
    fn answers_map_as_node_s_fetches() {
        let answer = |status: Option<u16>, error: Option<&str>, json: Option<Value>| Answer {
            status,
            error: error.map(str::to_owned),
            retry_after_ms: None,
            digest: None,
            json,
            bytes: None,
        };
        assert_eq!(
            got_of(Some(answer(Some(200), None, Some(json!([]))))),
            Ok(json!([]))
        );
        assert_eq!(
            got_of(Some(answer(Some(404), None, Some(json!({}))))),
            Err(offbox::Failure {
                status: Some(404),
                error: None
            })
        );
        assert_eq!(
            got_of(Some(answer(Some(200), Some("malformed"), None))),
            Err(offbox::Failure {
                status: None,
                error: Some("malformed".into())
            })
        );
        assert_eq!(
            got_of(Some(answer(None, Some("timeout"), None))),
            Err(offbox::Failure {
                status: None,
                error: Some("timeout".into())
            })
        );
        assert_eq!(
            got_of(None),
            Err(offbox::Failure {
                status: None,
                error: Some("unreachable".into())
            })
        );
        let gh = gh_of(Some(answer(None, Some("no-token"), None)));
        assert_eq!((gh.status, gh.error.as_deref()), (0, Some("no-token")));
        let gh = gh_of(Some(answer(Some(401), None, None)));
        assert_eq!((gh.status, gh.error, gh.body), (401, None, None));
    }
}
