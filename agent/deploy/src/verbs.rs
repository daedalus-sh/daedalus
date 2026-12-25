//! The deploy platform's root verbs (`secret-set`, `task-run`,
//! `workspace-clone`, `github-token`) and the checks that stand in front of
//! each: lib/apps/secrets.ts, tasks.ts, workspaces.ts, host/{secret-set,
//! task-run,workspaces,root}.ts and core/github-app.ts's token refresh. Also
//! the variable reveal, which spec 4's operation map narrows (below).
//!
//! A verb is asked as the controller's `root.run`: [`RootCall`] is that
//! request. The helper and the host agent check every selector again; these
//! checks exist so a refusal is a sentence on the page.

use serde::Serialize;

use crate::apps::App;
use crate::ojson::OJson;
use crate::registry::secret_key_error;

/// One `root.run` request, as host/root.ts `runRoot` sends it.
#[derive(Clone, Debug, PartialEq)]
pub struct RootCall {
    pub verb: &'static str,
    /// In Node's order: the helper reads them by name, a recording by bytes.
    pub selectors: Vec<(&'static str, String)>,
    pub payload: Option<String>,
    pub wait_ms: u64,
}

impl RootCall {
    /// The controller call's params: `{verb, selectors, payload?}`.
    pub fn params(&self) -> OJson {
        let mut p = vec![
            ("verb", OJson::str(self.verb)),
            (
                "selectors",
                OJson::Object(
                    self.selectors
                        .iter()
                        .map(|(k, v)| ((*k).to_owned(), OJson::str(v)))
                        .collect(),
                ),
            ),
        ];
        if let Some(payload) = &self.payload {
            p.push(("payload", OJson::str(payload)));
        }
        OJson::obj(p)
    }
}

/// A verb's answer, or a refusal before any verb ran (`RootAnswer`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RootAnswer {
    pub outcome: String,
    pub detail: String,
}

impl RootAnswer {
    pub fn refused(detail: impl Into<String>) -> Self {
        RootAnswer {
            outcome: "refused".into(),
            detail: detail.into(),
        }
    }
}

/// `rootActor`: the verbs' actor pattern takes 1 to 128 of
/// `[A-Za-z0-9 ._@+-]`, no leading `-`; anything else becomes `_`.
pub fn root_actor(label: &str) -> String {
    let mut kept: String = label
        .encode_utf16()
        .map(|u| match char::from_u32(u32::from(u)) {
            Some(c) if c.is_ascii_alphanumeric() || " ._@+-".contains(c) => c,
            _ => '_',
        })
        .collect();
    if kept.starts_with('-') {
        kept.replace_range(..1, "_");
    }
    // `.slice(0, 128)` counts UTF-16 units; every unit is one ASCII char here.
    kept.truncate(128);
    if kept.trim().is_empty() {
        "unknown".into()
    } else {
        kept
    }
}

// ── secrets ─────────────────────────────────────────────────────────────────

/// What `requestSecretSet` refuses to send.
pub const SECRET_PAYLOAD_MAX: usize = 65_536;
const SECRET_WAIT_MS: u64 = 200_000;

/// `requestError`: the key's shape, then whether this box has a secrets file
/// for the app at all. `writable` is the committed registry's apps; the
/// control plane's own name is added, as the verb's list adds it.
pub fn secret_request_error(name: &str, key: &str, writable: &[String]) -> Option<String> {
    if let Some(bad) = secret_key_error(Some(&serde_json::Value::String(key.to_owned()))) {
        return Some(bad);
    }
    if name != "daedalus" && !writable.iter().any(|w| w == name) {
        return Some(format!(
            "{name} is not in the applied registry, so this home has no secrets file for it yet. Apply first."
        ));
    }
    None
}

/// `setAppSecret` after sealing: the `secret-set` request, or the refusal.
/// The value never reaches this function; only its sealed form does.
pub fn secret_set(
    app: &str,
    key: &str,
    ciphertext: &str,
    actor: &str,
) -> Result<RootCall, RootAnswer> {
    if ciphertext.len() > SECRET_PAYLOAD_MAX {
        return Err(RootAnswer::refused(format!(
            "Nothing was sent: the sealed value is over {} KiB. Shorten the value.",
            SECRET_PAYLOAD_MAX / 1024
        )));
    }
    Ok(RootCall {
        verb: "secret-set",
        selectors: vec![
            ("app", app.into()),
            ("action", "set".into()),
            ("key", key.into()),
            ("actor", root_actor(actor)),
        ],
        payload: Some(ciphertext.into()),
        wait_ms: SECRET_WAIT_MS,
    })
}

/// `requestSecretRemove`.
pub fn secret_remove(app: &str, key: &str, actor: &str) -> RootCall {
    RootCall {
        verb: "secret-set",
        selectors: vec![
            ("app", app.into()),
            ("action", "remove".into()),
            ("key", key.into()),
            ("actor", root_actor(actor)),
        ],
        payload: None,
        wait_ms: SECRET_WAIT_MS,
    }
}

// ── the variable reveal ─────────────────────────────────────────────────────

/// `lib/env-groups.ts` `isSecret`: a name that reads as a credential.
pub fn is_secret_name(key: &str) -> bool {
    let k = key.to_ascii_uppercase();
    [
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "TOKEN",
        "APIKEY",
        "API_KEY",
        "PEPPER",
        "CREDENTIAL",
        "DATABASE_URL",
        "CONNECTION_STRING",
        "DSN",
    ]
    .iter()
    .any(|w| k.contains(w))
        || k.ends_with("_PASS")
        || k.ends_with("_KEY")
        || k == "KEY"
}

/// `apps.variable_reveal` as spec 4's operation map and card 6.8's hazard
/// write it: "an owner read of a regular variable only". Node reveals the
/// opposite set (masked variables only, to any admin); this is the explained
/// difference, and the answers that differ are recorded in the replay.
///
/// Allowed: the owner, asking for a key the app's registry entry declares
/// (positive provenance), whose name is not a credential's, with the value
/// from the container's environment snapshot. Everything else is denied,
/// and the refusal never carries a value.
pub fn reveal(
    owner: bool,
    app: Option<&App>,
    name: &str,
    key: &str,
    snapshot: Option<&[(String, String)]>,
) -> Result<String, String> {
    let Some(app) = app else {
        return Err(format!("no app named {name}"));
    };
    if !owner {
        return Err("only the owner can reveal a variable".into());
    }
    if is_secret_name(key) {
        return Err(format!("{key} is a secret and is never revealed"));
    }
    if !app.env_vars.iter().any(|e| e.key == key) {
        return Err(format!(
            "{key} is not a variable {name} declares, so where it comes from is unknown"
        ));
    }
    snapshot
        .and_then(|vars| vars.iter().find(|(k, _)| k == key))
        .map(|(_, v)| v.clone())
        .ok_or_else(|| format!("no variable {key} in {name}"))
}

// ── tasks ───────────────────────────────────────────────────────────────────

const TASK_WAIT_MS: u64 = 24 * 60 * 60 * 1000;

/// `runAppTaskNow`: Err is what Node throws; Ok is the `task-run` request and
/// the line Node logs before it.
pub fn task_run(
    app: Option<&App>,
    name: &str,
    task: &str,
    actor: &str,
) -> Result<(RootCall, String), String> {
    let Some(app) = app else {
        return Err(format!("no app named {name}"));
    };
    if !app.tasks.iter().any(|t| t.task_id == task) {
        return Err(format!("{name} declares no task called {task}"));
    }
    if app.awaiting_image {
        return Err(format!(
            "{name} is not set up yet — a task runs inside its container, and there is none yet"
        ));
    }
    Ok((
        RootCall {
            verb: "task-run",
            selectors: vec![("task", format!("{name}-task-{task}"))],
            payload: None,
            wait_ms: TASK_WAIT_MS,
        },
        format!("[task-run] {name} {task}, asked by {actor}"),
    ))
}

// ── workspaces ──────────────────────────────────────────────────────────────

const CLONE_WAIT_MS: u64 = 980_000;

/// `cloneOfferedWorkspace`: only the repos the Apps page offers a button for,
/// the registry's `<owner>/<name>` and the off-box sites' repos, compared
/// without case.
pub fn workspace_clone(
    owner: &str,
    apps: &[App],
    site_repos: &[Option<String>],
    repo: &str,
    actor: &str,
) -> Result<RootCall, RootAnswer> {
    let want = repo.to_lowercase();
    let offered = apps
        .iter()
        .map(|a| format!("{owner}/{}", a.name).to_lowercase())
        .chain(site_repos.iter().flatten().map(|r| r.to_lowercase()))
        .any(|r| r == want);
    if !offered {
        return Err(RootAnswer::refused(format!(
            "{repo} is not one of this home's project repos"
        )));
    }
    Ok(RootCall {
        verb: "workspace-clone",
        selectors: vec![("repo", repo.into()), ("actor", root_actor(actor))],
        payload: None,
        wait_ms: CLONE_WAIT_MS,
    })
}

// ── the GitHub token ────────────────────────────────────────────────────────

const REFRESH_DEBOUNCE_MS: i64 = 60_000;
const REFRESH_WAIT_MS: u64 = 170_000;

/// `requestTokenRefresh`: at most one mint a minute per process. `last` is
/// the time of the last ask; Some is the call to make, and the new `last`.
pub fn token_refresh(now: i64, last: Option<i64>) -> Option<RootCall> {
    if now - last.unwrap_or(0) < REFRESH_DEBOUNCE_MS {
        return None;
    }
    Some(RootCall {
        verb: "github-token",
        selectors: Vec::new(),
        payload: None,
        wait_ms: REFRESH_WAIT_MS,
    })
}

/// The log line for a refresh that did not end `done`.
pub fn token_refresh_log(answer: &RootAnswer) -> Option<String> {
    (answer.outcome != "done").then(|| {
        format!(
            "[github] token refresh {}: {}",
            answer.outcome, answer.detail
        )
    })
}

/// `runRoot`'s reading of the controller's answer: a missing outcome (a
/// detached run, which these calls never ask for) and a failed call both
/// read as `failed`.
pub fn root_answer(reply: Result<&serde_json::Value, String>) -> RootAnswer {
    match reply {
        Ok(r) => RootAnswer {
            outcome: r["outcome"].as_str().unwrap_or("failed").to_owned(),
            detail: r["detail"].as_str().unwrap_or_default().to_owned(),
        },
        Err(e) => RootAnswer {
            outcome: "failed".into(),
            detail: e,
        },
    }
}
