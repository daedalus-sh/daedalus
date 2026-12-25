//! The run reader (wave 6.3.4): what started a workflow run, for the
//! controller's runner pass (agent/src/service/web/runners.rs), the one read
//! of Node's `judgeNew`. It reads the installation tokens the host's
//! `github-token` verb already publishes (`/run/binding/installation.json`,
//! the owner's, and `/run/binding/installations.json`, each trusted
//! account's), mounted read-only into this container alone: nothing new
//! holds a token. Each request reads them again, so an hourly mint needs no
//! restart.
//!
//! What goes out is fixed: GET, `api.github.com`, the one path
//! `daedalus_queries::runners::Ask::path` allows
//! (`/repos/<account>/<name>/actions/runs/<id>`), with the token of the
//! account whose number it holds; HTTPS only, no proxy, no redirect, four seconds, a
//! capped body. Only the controller may ask, one JSON line a connection, and
//! three fields of the run come back.
use daedalus_queries::runners::{facts, Answer, Ask, BODY, FRAME, GITHUB, REPLY};
use std::{io, io::Read as _, path::Path, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
};

pub(super) const SOCKET: &str = "/run/queries/runners.sock";
const TIME: Duration = Duration::from_secs(4);

struct Binding {
    /// The only uid whose connections are answered: the controller's.
    peer: u32,
    dir: &'static Path,
}

/// A token as the verb writes it: token characters only.
fn plain(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= 512
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

/// The current name and the token of account number `owner` in the verb's two
/// files, if one is ok.
fn token(dir: &Path, owner: u64) -> Option<(String, String)> {
    let read = |f: &str| -> Option<serde_json::Value> {
        let mut text = String::new();
        std::fs::File::open(dir.join(f))
            .ok()?
            .take(1 << 20)
            .read_to_string(&mut text)
            .ok()?;
        serde_json::from_str(&text).ok()
    };
    let usable = |e: &serde_json::Value| -> Option<(String, String)> {
        let ok = e["state"] == "ok" && e["account"]["id"].as_u64() == Some(owner);
        let (login, t) = (e["account"]["login"].as_str()?, e["token"].as_str()?);
        (ok && plain(t)).then(|| (login.to_owned(), t.to_owned()))
    };
    if let Some(t) = read("installation.json").as_ref().and_then(usable) {
        return Some(t);
    }
    read("installations.json")?["installations"]
        .as_array()?
        .iter()
        .find_map(usable)
}

pub(super) fn daemon() -> io::Result<()> {
    let peer = std::env::var("DAEDALUS_RUNNERS_PEER_UID")
        .ok()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| io::Error::other("no DAEDALUS_RUNNERS_PEER_UID"))?;
    let binding = Arc::new(Binding {
        peer,
        dir: Path::new("/run/binding"),
    });
    let base = format!("https://{GITHUB}");
    super::listener::listen(SOCKET, 4, Duration::from_secs(9), move |client| {
        let binding = binding.clone();
        let base = base.clone();
        async move { serve(client, binding, base, true).await }
    })
}

async fn serve(
    client: UnixStream,
    binding: Arc<Binding>,
    base: String,
    https_only: bool,
) -> io::Result<()> {
    if client.peer_cred()?.uid() != binding.peer {
        return Ok(());
    }
    let mut reader = BufReader::new(client);
    let mut line = Vec::new();
    (&mut reader)
        .take(FRAME as u64 + 1)
        .read_until(b'\n', &mut line)
        .await?;
    if line.len() > FRAME {
        return Ok(());
    }
    let Some(ask) = serde_json::from_slice::<Ask>(&line)
        .ok()
        .filter(Ask::allowed)
    else {
        return Ok(());
    };
    let answer = tokio::task::spawn_blocking(move || answer(&ask, binding.dir, &base, https_only))
        .await
        .unwrap_or_else(|_| failed("the read did not finish"));
    let mut reply = serde_json::to_vec(&answer).unwrap_or_default();
    if reply.len() > REPLY {
        reply = serde_json::to_vec(&failed("the answer was too long")).unwrap_or_default();
    }
    reply.push(b'\n');
    reader.into_inner().write_all(&reply).await
}

fn failed(reason: &str) -> Answer {
    Answer::Failed {
        reason: reason.to_owned(),
    }
}

fn answer(ask: &Ask, dir: &Path, base: &str, https_only: bool) -> Answer {
    let Some((login, token)) = token(dir, ask.owner) else {
        return Answer::NoToken {
            account: ask.account.clone(),
        };
    };
    // The name in the delivery, then the one in the hourly token file: after a
    // rename one of them is the old one, whichever came first.
    let first = read(ask, &ask.account, &token, base, https_only);
    if matches!(first, Answer::Failed { .. }) && !login.eq_ignore_ascii_case(&ask.account) {
        return read(ask, &login, &token, base, https_only);
    }
    first
}

fn read(ask: &Ask, login: &str, token: &str, base: &str, https_only: bool) -> Answer {
    let Some(path) = ask.path(login) else {
        return failed("not a run this reader reads");
    };
    let response = ureq::AgentBuilder::new()
        .https_only(https_only)
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout(TIME)
        .build()
        .get(&format!("{base}{path}"))
        .set("Authorization", &format!("Bearer {token}"))
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        .call();
    let response = match response {
        Ok(r) if (200..300).contains(&r.status()) => r,
        Ok(r) => return failed(&format!("GitHub answered {}", r.status())),
        Err(ureq::Error::Status(status, _)) => return failed(&format!("GitHub answered {status}")),
        Err(ureq::Error::Transport(_)) => return failed("GitHub did not answer"),
    };
    let mut body = Vec::new();
    if response
        .into_reader()
        .take(BODY as u64 + 1)
        .read_to_end(&mut body)
        .is_err()
        || body.len() > BODY
    {
        return failed("GitHub's answer was cut");
    }
    match serde_json::from_slice(&body) {
        Ok(v) => facts(&v, ask.owner),
        Err(_) => failed("GitHub's answer was no JSON"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        io::{BufRead, BufReader as StdReader, Write},
        net::TcpListener,
    };

    fn dir(name: &str, owner: serde_json::Value, others: serde_json::Value) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("runner-reader-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("installation.json"), owner.to_string()).unwrap();
        std::fs::write(d.join("installations.json"), others.to_string()).unwrap();
        d
    }

    #[test]
    fn the_token_is_the_numbered_accounts() {
        let d = dir(
            "tokens",
            json!({"state": "ok", "account": {"login": "Owner", "id": 1}, "token": "ghs_owner"}),
            json!({"version": 1, "installations": [
                {"state": "untrusted", "account": {"login": "stranger", "id": 2}, "token": "ghs_x"},
                {"state": "ok", "account": {"login": "new-friend", "id": 3}, "token": "ghs_friend"},
                {"state": "ok", "account": {"login": "odd", "id": 4}, "token": "ghs bad"},
            ]}),
        );
        let some = |l: &str, t: &str| Some((l.to_owned(), t.to_owned()));
        assert_eq!(token(&d, 1), some("Owner", "ghs_owner"));
        assert_eq!(token(&d, 3), some("new-friend", "ghs_friend"));
        for none in [2, 4, 5] {
            assert_eq!(token(&d, none), None, "{none}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    /// One HTTP answer on a local port; the request's head comes back.
    fn github(status: &str, body: &'static str) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let status = status.to_owned();
        let t = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut r = StdReader::new(s.try_clone().unwrap());
            let mut head = vec![];
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                head.push(line.trim().to_owned());
            }
            let mut s = s;
            write!(
                s,
                "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            head
        });
        (base, t)
    }

    #[test]
    fn a_run_is_read_with_the_accounts_token_and_cut_to_three_fields() {
        let d = dir(
            "read",
            json!({"state": "ok", "account": {"login": "o", "id": 1}, "token": "ghs_t"}),
            json!({"installations": []}),
        );
        let (base, t) = github(
            "200 OK",
            r#"{"event":"push","repository":{"id":3,"owner":{"id":1}},"head_repository":{"id":3},"head_commit":{"message":"x"}}"#,
        );
        let ask = Ask::run(1, "o/r", 9).unwrap();
        assert_eq!(
            answer(&ask, &d, &base, false),
            Answer::Run {
                event: "push".into(),
                repository_id: 3,
                head_repository_id: Some(3)
            }
        );
        let head = t.join().unwrap();
        assert_eq!(head[0], "GET /repos/o/r/actions/runs/9 HTTP/1.1");
        assert!(head.iter().any(|h| h == "Authorization: Bearer ghs_t"));

        let (base, t) = github("302 Found", "");
        assert!(matches!(
            answer(&ask, &d, &base, false),
            Answer::Failed { .. }
        ));
        t.join().unwrap();
        assert_eq!(
            answer(
                &Ask::run(8, "x/r", 9).unwrap(),
                &d,
                "http://127.0.0.1:9",
                false
            ),
            Answer::NoToken {
                account: "x".into()
            }
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    /// A rename: the job was queued under the old name, the token file holds the
    /// new one. And the old name, taken by somebody else, is refused.
    #[test]
    fn a_renamed_account_is_read_under_its_new_name() {
        let d = dir(
            "renamed",
            json!({"state": "ok", "account": {"login": "new", "id": 1}, "token": "ghs_t"}),
            json!({"installations": []}),
        );
        let ask = Ask::run(1, "old/r", 9).unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let t = std::thread::spawn(move || {
            let stranger = r#"{"event":"push","repository":{"id":4,"owner":{"id":2}},"head_repository":{"id":4}}"#;
            let ours = r#"{"event":"push","repository":{"id":3,"owner":{"id":1}},"head_repository":{"id":3}}"#;
            [stranger, ours].map(|body| {
                let (mut s, _) = l.accept().unwrap();
                let mut head = String::new();
                let mut r = StdReader::new(s.try_clone().unwrap());
                r.read_line(&mut head).unwrap();
                let mut line = String::new();
                while r.read_line(&mut line).unwrap() > 2 {
                    line.clear();
                }
                write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                head
            })
        });
        assert!(matches!(
            answer(&ask, &d, &base, false),
            Answer::Run {
                repository_id: 3,
                ..
            }
        ));
        let [first, second] = t.join().unwrap();
        assert!(first.starts_with("GET /repos/old/r/"), "{first}");
        assert!(second.starts_with("GET /repos/new/r/"), "{second}");
        std::fs::remove_dir_all(d).unwrap();
    }
}
