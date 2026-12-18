//! The run reader's one read (wave 6.3.4): what started a workflow run, for
//! the controller's runner pass (agent/src/service/web/runners.rs), asked
//! of the sealed `daedalus-runner-reader` container
//! (`agent/edge/src/runners.rs`). It is Node's `judgeNew` read: `GET
//! /repos/<account>/<name>/actions/runs/<id>` with the GitHub App's
//! installation token for that account, the one the host's `github-token`
//! verb mints (the owner's) or one of the trusted accounts' it mints beside
//! it. Nothing else is sent, and only three fields of the answer come back.
//!
//! The request crosses the socket as one JSON line of at most [`FRAME`]
//! bytes, the answer as one of at most [`REPLY`].
use serde::{Deserialize, Serialize};

pub const GITHUB: &str = "api.github.com";
/// One request frame, at most.
pub const FRAME: usize = 512;
/// One answer crossing the socket, at most.
pub const REPLY: usize = 4096;
/// One body from GitHub, at most: a run's JSON is a few tens of KiB.
pub const BODY: usize = 1024 * 1024;

/// What the controller asks: one run of one repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub account: String,
    pub name: String,
    pub run: u64,
}

/// What the reader answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Answer {
    /// The run's facts: what started it, its repository, and the
    /// repository its code came from (None when GitHub gives none).
    Run {
        event: String,
        repository_id: i64,
        head_repository_id: Option<i64>,
    },
    /// The App has no token for the account: the job waits.
    NoToken { account: String },
    /// GitHub did not say: no answer, a refusal, or a body without the
    /// fields. The job waits for the next pass.
    Failed { reason: String },
}

impl Ask {
    /// The read for `<account>/<name>` and a run, if it is one the reader
    /// may send.
    pub fn run(repo: &str, run: i64) -> Option<Ask> {
        let (account, name) = repo.split_once('/')?;
        let ask = Ask {
            account: account.to_owned(),
            name: name.to_owned(),
            run: u64::try_from(run).ok()?,
        };
        ask.allowed().then_some(ask)
    }

    /// Whether the reader may send this read at all.
    pub fn allowed(&self) -> bool {
        account(&self.account)
            && repository(&self.name)
            && (1..=9_007_199_254_740_991).contains(&self.run)
    }

    /// The path sent; None when the read is not allowed.
    pub fn path(&self) -> Option<String> {
        self.allowed().then(|| {
            format!(
                "/repos/{}/{}/actions/runs/{}",
                self.account, self.name, self.run
            )
        })
    }
}

/// A GitHub login: letters, digits and single hyphens, at most 39.
fn account(s: &str) -> bool {
    (1..=39).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !s.starts_with('-')
}

/// A repository name: letters, digits, `.`, `_`, `-`, at most 100, never
/// a dot segment.
fn repository(s: &str) -> bool {
    (1..=100).contains(&s.len())
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The three fields of a run's JSON the pass reads (`judgeNew`), or why
/// there are none.
pub fn facts(body: &serde_json::Value) -> Answer {
    let event = body.get("event").and_then(serde_json::Value::as_str);
    let repository = body
        .get("repository")
        .and_then(|r| r.get("id"))
        .and_then(serde_json::Value::as_i64);
    match (event, repository) {
        (Some(event), Some(repository_id)) => Answer::Run {
            event: event.chars().take(64).collect(),
            repository_id,
            head_repository_id: body
                .get("head_repository")
                .and_then(|r| r.get("id"))
                .and_then(serde_json::Value::as_i64),
        },
        _ => Answer::Failed {
            reason: "GitHub did not say what started the run".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_run_of_a_plain_repository_is_read() {
        let ask = Ask::run("daedalus-sh/daedalus", 42).unwrap();
        assert_eq!(
            ask.path().as_deref(),
            Some("/repos/daedalus-sh/daedalus/actions/runs/42")
        );
        for bad in [
            "daedalus-sh",
            "daedalus-sh/..",
            "a/b/c",
            "-x/y",
            "x/y?z=1",
            "x/y%2e",
            "x/y\\z",
            "/y",
        ] {
            assert_eq!(Ask::run(bad, 1), None, "{bad}");
        }
        assert_eq!(Ask::run("a/b", 0), None);
        assert_eq!(Ask::run("a/b", -1), None);
        let wire: Ask = serde_json::from_str(r#"{"account":"a","name":"b","run":3}"#).unwrap();
        assert!(wire.allowed());
        assert!(
            serde_json::from_str::<Ask>(r#"{"account":"a","name":"b","run":3,"path":"/x"}"#)
                .is_err()
        );
    }

    #[test]
    fn three_fields_come_back() {
        let body = json!({"event": "push", "repository": {"id": 7, "name": "x"},
            "head_repository": {"id": 7}, "head_commit": {"message": "secret"}});
        assert_eq!(
            facts(&body),
            Answer::Run {
                event: "push".into(),
                repository_id: 7,
                head_repository_id: Some(7)
            }
        );
        assert_eq!(
            facts(
                &json!({"event": "pull_request", "repository": {"id": 7}, "head_repository": null})
            ),
            Answer::Run {
                event: "pull_request".into(),
                repository_id: 7,
                head_repository_id: None
            }
        );
        assert!(matches!(
            facts(&json!({"message": "Not Found"})),
            Answer::Failed { .. }
        ));
        let line = serde_json::to_string(&Answer::NoToken {
            account: "a".into(),
        })
        .unwrap();
        assert_eq!(line, r#"{"kind":"no-token","account":"a"}"#);
    }
}
