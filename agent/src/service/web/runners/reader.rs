//! The run reader's client: what started a workflow run, asked of the
//! sealed reader the host runs for the controller (`DAEDALUS_RUNNER_READER`,
//! a socket served to this uid alone; agent/edge/src/runners.rs). The
//! reader holds the GitHub App's installation tokens the `github-token`
//! verb mints, and sends exactly one kind of request with them: `GET
//! /repos/<account>/<name>/actions/runs/<id>`. Without it the job waits, as
//! Node's does with no token.
use super::{Judged, RunFacts};
use crate::os::neighbours::blocking::UnixStream;
use daedalus_queries::runners::REPLY;
use daedalus_queries::runners::{Answer, Ask};
use std::io::{BufRead, BufReader, Read, Write};
use std::time::Duration;

/// The reader's two tries of four seconds, and slack.
const WAIT: Duration = Duration::from_secs(10);

pub(super) fn judge(owner: i64, repo: &str, run: i64) -> Judged {
    let Some(socket) = std::env::var_os("DAEDALUS_RUNNER_READER").filter(|v| !v.is_empty()) else {
        return Judged::NoAnswer;
    };
    let Some(ask) = Ask::run(owner, repo, run) else {
        return Judged::NoAnswer;
    };
    let answer = (|| -> Option<Answer> {
        let mut s = UnixStream::connect(&socket).ok()?;
        // The reader is the adapter nix names, never whoever took the path.
        let uid: u32 = std::env::var("DAEDALUS_RUNNERS_UID").ok()?.parse().ok()?;
        if crate::os::neighbours::peer_uid(&s) != Some(uid) {
            return None;
        }
        s.set_read_timeout(Some(WAIT)).ok()?;
        s.set_write_timeout(Some(WAIT)).ok()?;
        let mut line = serde_json::to_string(&ask).ok()?;
        line.push('\n');
        s.write_all(line.as_bytes()).ok()?;
        let mut back = String::new();
        BufReader::new(s.take(REPLY as u64))
            .read_line(&mut back)
            .ok()?;
        serde_json::from_str(&back).ok()
    })();
    match answer {
        Some(Answer::Run {
            event,
            repository_id,
            head_repository_id,
        }) => Judged::Facts(RunFacts {
            event,
            repository_id,
            head_repository_id,
        }),
        Some(Answer::NoToken { account }) => Judged::NoToken(account),
        _ => Judged::NoAnswer,
    }
}
