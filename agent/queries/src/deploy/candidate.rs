//! The check of a candidate Vercel token (wave 6.5.6): Settings ›
//! Integrations › Vercel › Replace token, the app's
//! `core/settings/vercel-token.ts` `check` (with `core/offbox/vercel.ts`
//! `vercelScopes` and `vercelProjectsReadable`), asked of the sealed deploy
//! reader (agent/edge/src/deploy.rs), which alone may dial Vercel.
//!
//! The candidate is read with as the off-box list reads: naming its user,
//! listing its teams, and listing one project in a scope it reaches. GETs
//! only, each a path [`super::vercel_path`] admits. The candidate is used for
//! these calls alone: never stored, logged or answered.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The candidate as it crosses the reader's socket. Its `Debug` never shows it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Candidate(pub String);
impl std::fmt::Debug for Candidate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Candidate(..)")
    }
}

/// `vercelTokenShapeError`, on the trimmed candidate.
pub fn shape_error(value: &str) -> Option<&'static str> {
    let v = value.trim();
    if v.is_empty() {
        return Some("paste the token.");
    }
    if v.chars().any(char::is_whitespace) {
        return Some("a token has no spaces or line breaks.");
    }
    let ok = (20..=256).contains(&v.len())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    (!ok).then_some("that does not look like a Vercel token.")
}

/// A GET's outcome: the JSON of a 2xx, or the refusal's status (`None` when
/// nothing usable answered: the app's `status: null`).
pub type Got = Result<Value, Option<u16>>;

/// The GETs, made by whoever holds the network.
pub trait Provider {
    fn get(&mut self, path: &str) -> Got;
}

/// `describeVercelFailure`, for a status.
fn failure(status: Option<u16>) -> String {
    match status {
        None => "Vercel did not answer".into(),
        Some(401) => "Vercel does not recognise the token (expired or revoked?)".into(),
        Some(403) => "the token is not allowed to read this".into(),
        Some(429) => "Vercel’s rate limit is spent; it is asked again shortly".into(),
        Some(s) => format!("Vercel answered {s}"),
    }
}

fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}
/// A query value Vercel's ids may carry, as `URLSearchParams` would leave it.
fn team_query(id: &str) -> Option<String> {
    (!id.is_empty()
        && id.len() <= 200
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    .then(|| format!("&teamId={id}"))
}

/// The app's `check`: who the token reads as, or the sentence refusing it.
pub fn check(p: &mut impl Provider) -> Result<String, String> {
    let user = p.get("/v2/user");
    let teams = p.get("/v2/teams?limit=50");
    // `None` is the personal scope (or a scoped token's inferred one).
    let mut scopes: Vec<(Option<String>, String)> = Vec::new();
    if let Ok(t) = &teams {
        for team in t["teams"].as_array().into_iter().flatten() {
            if let (Some(id), Some(slug)) = (text(&team["id"]), text(&team["slug"])) {
                scopes.push((Some(id), slug));
            }
        }
    }
    let username = user
        .as_ref()
        .ok()
        .and_then(|u| text(&u["user"]["username"]));
    let who = if let Some(name) = username {
        scopes.push((None, name.clone()));
        name
    } else if let Some((_, slug)) = scopes.first() {
        slug.clone()
    } else {
        if let Err(probe) = p.get("/v10/projects?limit=1") {
            let reason = match &user {
                Ok(_) => probe,
                Err(u) => *u,
            };
            return Err(format!("Not applied: {}.", failure(reason)));
        }
        scopes.push((None, "scoped".into()));
        "scoped token".into()
    };
    for (team, _) in &scopes {
        let path = match team {
            None => "/v10/projects?limit=1".to_owned(),
            Some(id) => match team_query(id) {
                Some(q) => format!("/v10/projects?limit=1{q}"),
                None => continue,
            },
        };
        if p.get(&path).is_ok() {
            return Ok(who);
        }
    }
    Err("The token cannot list projects in any scope it reaches.".into())
}

/// What the reader answers in its reply's `json`: `{"ok":true,"user":…}` or
/// `{"ok":false,"reason":…}`. Never the candidate.
pub fn reply(outcome: &Result<String, String>) -> Value {
    match outcome {
        Ok(user) => json!({"ok": true, "user": user}),
        Err(reason) => json!({"ok": false, "reason": reason}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Fake(HashMap<&'static str, Got>, Vec<String>);
    impl Provider for Fake {
        fn get(&mut self, path: &str) -> Got {
            assert!(super::super::vercel_path(path), "{path}");
            self.1.push(path.into());
            self.0.get(path).cloned().unwrap_or(Err(Some(403)))
        }
    }

    #[test]
    fn a_full_account_token_names_its_user() {
        let mut p = Fake(
            HashMap::from([
                ("/v2/user", Ok(json!({"user":{"username":"me"}}))),
                (
                    "/v2/teams?limit=50",
                    Ok(json!({"teams":[{"id":"team_1","slug":"t"}]})),
                ),
                ("/v10/projects?limit=1&teamId=team_1", Err(Some(403))),
                ("/v10/projects?limit=1", Ok(json!({"projects":[]}))),
            ]),
            vec![],
        );
        assert_eq!(check(&mut p).unwrap(), "me");
        assert_eq!(p.1.last().unwrap(), "/v10/projects?limit=1");
    }

    #[test]
    fn a_scoped_token_and_the_refusals() {
        let mut p = Fake(
            HashMap::from([("/v10/projects?limit=1", Ok(json!({})))]),
            vec![],
        );
        assert_eq!(check(&mut p).unwrap(), "scoped token");
        let mut p = Fake(HashMap::from([("/v2/user", Err(Some(401)))]), vec![]);
        assert_eq!(
            check(&mut p).unwrap_err(),
            "Not applied: Vercel does not recognise the token (expired or revoked?)."
        );
        let mut p = Fake(HashMap::from([("/v2/user", Err(None))]), vec![]);
        assert_eq!(
            check(&mut p).unwrap_err(),
            "Not applied: Vercel did not answer."
        );
        let mut p = Fake(
            HashMap::from([("/v2/user", Ok(json!({"user":{"username":"me"}})))]),
            vec![],
        );
        assert_eq!(
            check(&mut p).unwrap_err(),
            "The token cannot list projects in any scope it reaches."
        );
    }

    #[test]
    fn shapes_and_the_candidate_never_shows() {
        assert_eq!(shape_error(""), Some("paste the token."));
        assert_eq!(
            shape_error("a b"),
            Some("a token has no spaces or line breaks.")
        );
        assert_eq!(
            shape_error("short"),
            Some("that does not look like a Vercel token.")
        );
        assert_eq!(shape_error(&"v".repeat(24)), None);
        assert_eq!(format!("{:?}", Candidate("secret".into())), "Candidate(..)");
        assert_eq!(
            serde_json::to_string(&Candidate("x".into())).unwrap(),
            "\"x\""
        );
    }
}
