//! A separate owner-only grant for build reports. No installation token or
//! raw upstream response leaves this adapter. App creation uses a disjoint
//! one-time exchange and must work before any grant exists.
use daedalus_queries::reporting::{Action, Ask, Probe, Reply, Target, FRAME};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read as _},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt},
    net::UnixStream,
};

pub(super) const SOCKET: &str = "/run/queries/reporter.sock";

pub(super) fn daemon() -> io::Result<()> {
    let uid: u32 = std::env::var("DAEDALUS_DEPLOY_PEER_UID")
        .ok()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| io::Error::other("no reporter peer uid"))?;
    super::listener::listen(SOCKET, 2, Duration::from_secs(15), move |client| {
        serve(client, uid)
    })
}
async fn serve(mut client: UnixStream, uid: u32) -> io::Result<()> {
    if client.peer_cred()?.uid() != uid {
        return Ok(());
    }
    let mut data = Vec::new();
    (&mut client)
        .take(FRAME as u64 + 1)
        .read_to_end(&mut data)
        .await?;
    if data.len() > FRAME {
        return Ok(());
    }
    if let Ok(code) = serde_json::from_slice::<ManifestCode>(&data) {
        if !code.valid() {
            return Ok(());
        }
        let reply = tokio::task::spawn_blocking(move || exchange(code))
            .await
            .unwrap_or(ManifestReply::Unreadable);
        let response = serde_json::to_vec(&reply)?;
        if response.len() <= FRAME {
            client.write_all(&response).await?;
        }
        return Ok(());
    }
    let Ok(ask) = serde_json::from_slice::<Ask>(&data) else {
        return Ok(());
    };
    if !ask.valid() {
        return Ok(());
    }
    let result = tokio::task::spawn_blocking(move || answer(ask))
        .await
        .unwrap_or(Reply::Unknown);
    client.write_all(&serde_json::to_vec(&result)?).await
}

fn grant(doc: &Value, now: i64, app: i64) -> Option<&str> {
    let grants = doc["grants"].as_array()?;
    let g = grants.first()?;
    if doc["version"] != 2
        || doc["app"] != app
        || grants.len() != 1
        || g["owner"] != true
        || g["installation"].as_i64()? <= 0
        || g["expiresAt"].as_i64()? <= now + 60
        || g["permissions"] != json!({"metadata":"read","checks":"write","deployments":"write"})
    {
        return None;
    }
    g["token"].as_str().filter(|s| {
        !s.is_empty()
            && s.len() <= 4096
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    })
}

fn answer(ask: Ask) -> Reply {
    let Some(doc) = std::fs::File::open("/run/binding/github.json")
        .ok()
        .and_then(|f| serde_json::from_reader::<_, Value>(f.take(65536)).ok())
    else {
        return Reply::Unavailable;
    };
    let Some(token) = grant(&doc, chrono::Utc::now().timestamp(), ask.target().app) else {
        return Reply::Unavailable;
    };
    let client = ureq::AgentBuilder::new()
        .https_only(true)
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout(Duration::from_secs(6))
        .max_idle_connections(0)
        .build();
    execute(ask, |method, path, body| {
        let r = client
            .request(method, &format!("https://api.github.com{path}"))
            .set("User-Agent", "daedalus")
            .set("Accept", "application/vnd.github+json")
            .set("X-GitHub-Api-Version", "2022-11-28")
            .set("Authorization", &format!("Bearer {token}"));
        let response = match body {
            Some(v) => r
                .set("Content-Type", "application/json")
                .send_string(&v.to_string()),
            None => r.call(),
        };
        let r = match response {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(_) => {
                return Err(if method == "GET" {
                    Reply::Unavailable
                } else {
                    Reply::Unknown
                })
            }
        };
        let code = r.status();
        if matches!(code, 403 | 429)
            && (code == 429
                || r.header("Retry-After").is_some()
                || r.header("X-RateLimit-Remaining") == Some("0"))
        {
            let now = chrono::Utc::now().timestamp();
            let wait = r
                .header("Retry-After")
                .and_then(|s| s.parse::<i64>().ok())
                .or_else(|| {
                    r.header("X-RateLimit-Reset")?
                        .parse::<i64>()
                        .ok()?
                        .checked_sub(now)
                })
                .unwrap_or(60);
            return Err(Reply::Blocked(wait.clamp(1, 86400) as u64));
        }
        if !(200..300).contains(&code) {
            return Err(if method != "GET" && code >= 500 {
                Reply::Unknown
            } else {
                Reply::Refused(code)
            });
        }
        let mut data = Vec::new();
        const LIMIT: u64 = 8 * 1024 * 1024;
        if r.into_reader()
            .take(LIMIT + 1)
            .read_to_end(&mut data)
            .is_err()
            || data.len() as u64 > LIMIT
        {
            return Err(Reply::Unknown);
        }
        Ok((code, serde_json::from_slice(&data).unwrap_or(Value::Null)))
    })
}

fn repo(v: &Value, id: i64) -> Option<&str> {
    let name = v["full_name"].as_str()?;
    let (owner, repo) = name.split_once('/')?;
    (v["id"] == id
        && [owner, repo].into_iter().all(|s| {
            !matches!(s, "" | "." | "..")
                && s.len() <= 100
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        }))
    .then_some(name)
}

fn execute(
    ask: Ask,
    mut call: impl FnMut(&str, &str, Option<Value>) -> Result<(u16, Value), Reply>,
) -> Reply {
    if !ask.valid() {
        return Reply::Refused(422);
    }
    let t = ask.target();
    let doc = match call("GET", &format!("/repositories/{}", t.repository), None) {
        Ok((200, v)) => v,
        Err(Reply::Blocked(n)) => return Reply::Blocked(n),
        _ => return Reply::Unavailable,
    };
    let Some(name) = repo(&doc, t.repository) else {
        return Reply::Unavailable;
    };
    let base = format!("/repos/{name}");
    match &ask {
        Ask::Find(_, probe) => {
            let path = match probe {
                Probe::Check { id: None, .. } => format!(
                    "commits/{}/check-runs?filter=all&check_name=daedalus&per_page=100",
                    t.sha
                ),
                Probe::Check { id: Some(id), .. } => format!("check-runs/{id}"),
                Probe::Deployment => format!(
                    "deployments?sha={}&environment=production&per_page=100",
                    t.sha
                ),
                Probe::Status { deployment, .. } => {
                    format!("deployments/{deployment}/statuses?per_page=100")
                }
            };
            match call("GET", &format!("{base}/{path}"), None) {
                Ok((200, v)) => find(t, probe, &v),
                Err(Reply::Blocked(n)) => Reply::Blocked(n),
                _ => Reply::Unknown,
            }
        }
        Ask::Send(_, action) => {
            let (path, method, body) = payload(t, action);
            match call(method, &format!("{base}/{path}"), Some(body)) {
                Ok((202, _)) => Reply::Refused(202),
                Ok((201, v)) if method == "POST" => v["id"]
                    .as_i64()
                    .filter(|i| *i > 0)
                    .map_or(Reply::Unknown, Reply::Posted),
                Ok((200, v)) if method == "PATCH" => match action {
                    Action::Check { id: Some(id), .. }
                        if *id > 0 && v["id"].as_i64() == Some(*id) =>
                    {
                        Reply::Posted(*id)
                    }
                    _ => Reply::Unknown,
                },
                Ok(_) => Reply::Unknown,
                Err(e) => e,
            }
        }
    }
}
fn find(t: &Target, p: &Probe, v: &Value) -> Reply {
    let one;
    let rows = match p {
        Probe::Check { id: Some(_), .. } => {
            one = vec![v.clone()];
            Some(&one)
        }
        Probe::Check { .. } => v["check_runs"].as_array(),
        _ => v.as_array(),
    };
    let mut ids = rows
        .into_iter()
        .flatten()
        .filter(|r| match p {
            Probe::Check {
                id,
                title_hash,
                conclusion,
            } => {
                r["app"]["id"] == t.app
                    && r["name"] == "daedalus"
                    && r["external_id"] == t.build
                    && r["head_sha"] == t.sha
                    && id.is_none_or(|id| r["id"] == id)
                    && r["conclusion"] == json!(conclusion)
                    && r["output"]["title"]
                        .as_str()
                        .is_some_and(|s| format!("{:x}", Sha256::digest(s)) == *title_hash)
            }
            Probe::Deployment => {
                r["performed_via_github_app"]["id"] == t.app
                    && r["sha"] == t.sha
                    && r["environment"] == "production"
                    && r["payload"]["buildId"] == t.build
            }
            Probe::Status {
                state,
                description,
                log,
                ..
            } => {
                r["performed_via_github_app"]["id"] == t.app
                    && r["state"] == *state
                    && r["description"] == *description
                    && r["log_url"].as_str().unwrap_or("") == log.as_deref().unwrap_or("")
            }
        })
        .filter_map(|r| r["id"].as_i64().filter(|id| *id > 0));
    match (ids.next(), ids.next()) {
        (Some(id), None) => Reply::Posted(id),
        _ => Reply::Unknown,
    }
}

fn payload(t: &Target, a: &Action) -> (String, &'static str, Value) {
    match a {
        Action::Check {
            id,
            start,
            end,
            conclusion,
            details,
            title,
            summary,
            text,
        } => {
            let mut body = json!({"output":{"title":title,"summary":summary}});
            if let Some(text) = text {
                body["output"]["text"] = json!(text)
            }
            if let Some(c) = conclusion {
                body["status"] = json!("completed");
                body["conclusion"] = json!(c);
                body["completed_at"] = json!(end);
            } else {
                body["status"] = json!("in_progress")
            }
            if let Some(id) = id {
                return (format!("check-runs/{id}"), "PATCH", body);
            }
            body["name"] = json!("daedalus");
            body["head_sha"] = json!(t.sha);
            body["external_id"] = json!(t.build);
            body["started_at"] = json!(start);
            if let Some(d) = details {
                body["details_url"] = json!(d)
            }
            ("check-runs".into(), "POST", body)
        }
        Action::Deployment { description } => (
            "deployments".into(),
            "POST",
            json!({"ref":t.sha,"environment":"production","required_contexts":[],"auto_merge":false,"transient_environment":false,"production_environment":true,"description":description,"payload":{"buildId":t.build}}),
        ),
        Action::Status {
            deployment,
            state,
            description,
            log,
            environment,
        } => {
            let mut body = json!({"state":state,"description":description});
            if let Some(v) = log {
                body["log_url"] = json!(v)
            }
            if let Some(v) = environment {
                body["environment_url"] = json!(v)
            }
            (format!("deployments/{deployment}/statuses"), "POST", body)
        }
    }
}

use daedalus_queries::reporting::{ManifestCode, ManifestReply};

/// Exactly one anonymous POST. No redirects, retries, bearer token or
/// upstream error text. The code is already spent if the reply is lost.
fn exchange(code: ManifestCode) -> ManifestReply {
    if !code.valid() {
        return ManifestReply::Unreadable;
    }
    let client = ureq::AgentBuilder::new()
        .https_only(true)
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout(Duration::from_secs(8))
        .max_idle_connections(0)
        .build();
    let response = match client
        .post(&format!(
            "https://api.github.com/app-manifests/{}/conversions",
            code.github_app_code
        ))
        .set("User-Agent", "daedalus")
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        .call()
    {
        Ok(r) if (200..300).contains(&r.status()) => r,
        Ok(r) | Err(ureq::Error::Status(_, r)) => return ManifestReply::Refused(r.status()),
        Err(_) => return ManifestReply::Timeout,
    };
    let mut bytes = Vec::new();
    if response
        .into_reader()
        .take(FRAME as u64 + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() > FRAME
    {
        return ManifestReply::Unreadable;
    }
    project_manifest(&bytes)
}

fn project_manifest(bytes: &[u8]) -> ManifestReply {
    let Ok(Value::Object(mut raw)) = serde_json::from_slice(bytes) else {
        return ManifestReply::Unreadable;
    };
    raw.retain(|k, _| {
        matches!(
            k.as_str(),
            "id" | "slug"
                | "client_id"
                | "html_url"
                | "owner"
                | "pem"
                | "webhook_secret"
                | "client_secret"
                | "permissions"
                | "events"
        )
    });
    if let Some(owner) = raw.get_mut("owner").and_then(Value::as_object_mut) {
        owner.retain(|k, _| matches!(k.as_str(), "id" | "login"))
    }
    ManifestReply::Converted(Value::Object(raw))
}

#[cfg(test)]
mod manifest_tests {
    use super::*;
    #[test]
    fn manifest_transport_has_no_other_targets_or_grants() {
        for s in ["", "../repo", "?x", "x/", "abc.def", &"x".repeat(129)] {
            assert!(!ManifestCode {
                github_app_code: s.into()
            }
            .valid());
        }
        assert!(ManifestCode {
            github_app_code: "ok-1_a".into()
        }
        .valid());
        assert!(
            serde_json::from_str::<ManifestCode>(r#"{"github_app_code":"a","grant":true}"#)
                .is_err()
        );
        let ManifestReply::Converted(v) =
            project_manifest(br#"{"owner":{"id":1,"irrelevant":true},"id":3,"token":true}"#)
        else {
            panic!()
        };
        assert_eq!(v, json!({"id":3,"owner":{"id":1}}));
        assert!(matches!(
            project_manifest(b"bad"),
            ManifestReply::Unreadable
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn target() -> Target {
        Target {
            repository: 123,
            build: "f-1".into(),
            app: 7,
            sha: "a".repeat(40),
        }
    }
    fn check(id: Option<i64>) -> Action {
        Action::Check {
            id,
            start: "2026-01-02T03:04:05Z".into(),
            end: None,
            conclusion: None,
            details: None,
            title: "Building".into(),
            summary: "summary".into(),
            text: None,
        }
    }
    #[test]
    fn grants_are_app_bound_owner_only_and_exact() {
        let mut v = json!({"version":2,"app":7,"grants":[{"owner":true,"permissions":{"metadata":"read","checks":"write","deployments":"write"},"token":"fixture","expiresAt":130,"installation":1}]});
        assert!(grant(&v, 69, 7).is_some());
        assert!(grant(&v, 70, 7).is_none());
        assert!(grant(&v, 69, 8).is_none());
        v["grants"][0]["owner"] = json!(false);
        assert!(grant(&v, 69, 7).is_none());
        v["grants"][0]["owner"] = json!(true);
        v["grants"][0]["permissions"]["contents"] = json!("read");
        assert!(grant(&v, 69, 7).is_none());
    }
    #[test]
    fn numeric_pin_and_path_validation_precede_writes() {
        for doc in [
            json!({"id":1,"full_name":"org/project"}),
            json!({"id":123,"full_name":"../project"}),
            json!({"id":123,"full_name":"org/p?q"}),
        ] {
            assert_eq!(
                execute(Ask::Send(target(), check(None)), |method, p, _| {
                    assert_eq!((method, p), ("GET", "/repositories/123"));
                    Ok((200, doc.clone()))
                }),
                Reply::Unavailable
            );
        }
        let mut bad = target();
        bad.sha = "../x".into();
        assert_eq!(
            execute(Ask::Send(bad, check(None)), |_, _, _| panic!()),
            Reply::Refused(422)
        );
    }
    #[test]
    fn typed_create_and_patch_carry_only_their_fields() {
        for id in [None, Some(17)] {
            let r = execute(Ask::Send(target(), check(id)), |method, p, body| {
                if method == "GET" {
                    return Ok((200, json!({"id":123,"full_name":"org/project"})));
                }
                let v = body.unwrap();
                if id.is_some() {
                    assert_eq!((method, p), ("PATCH", "/repos/org/project/check-runs/17"));
                    assert_eq!(
                        v,
                        json!({"status":"in_progress","output":{"title":"Building","summary":"summary"}})
                    );
                    Ok((200, json!({"id":17})))
                } else {
                    assert_eq!((method, p), ("POST", "/repos/org/project/check-runs"));
                    assert_eq!(v["external_id"], "f-1");
                    assert_eq!(v["head_sha"], target().sha);
                    Ok((201, json!({"id":17})))
                }
            });
            assert_eq!(r, Reply::Posted(17))
        }
    }
    #[test]
    fn a_patch_without_its_receipt_requires_read_only_reconciliation() {
        let action = check(Some(17));
        let repo = json!({"id":123,"full_name":"org/project"});
        for response in [
            Value::Null,
            json!({}),
            json!({"id":"17"}),
            json!({"id":0}),
            json!({"id":-1}),
            json!({"id":18}),
        ] {
            let reply = execute(Ask::Send(target(), action.clone()), |method, path, _| {
                if method == "GET" {
                    return Ok((200, repo.clone()));
                }
                assert_eq!(
                    (method, path),
                    ("PATCH", "/repos/org/project/check-runs/17")
                );
                Ok((200, response.clone()))
            });
            assert_eq!(reply, Reply::Unknown);
        }
        for (id, expected) in [(18, Reply::Unknown), (17, Reply::Posted(17))] {
            let reply = execute(Ask::Find(target(), action.probe()), |method, path, body| {
                assert_eq!(method, "GET");
                assert!(body.is_none());
                if path == "/repositories/123" {
                    return Ok((200, repo.clone()));
                }
                assert_eq!(path, "/repos/org/project/check-runs/17");
                Ok((
                    200,
                    json!({"id":id,"app":{"id":7},"name":"daedalus","external_id":"f-1","head_sha":target().sha,"output":{"title":"Building"}}),
                ))
            });
            assert_eq!(reply, expected);
        }
    }
    #[test]
    fn lost_reply_is_reconciled_by_reads_alone() {
        let probe = check(None).probe();
        for app in [7, 8] {
            let r = execute(Ask::Find(target(), probe.clone()), |m, p, _| {
                assert_eq!(m, "GET");
                if p.starts_with("/repositories/") {
                    return Ok((200, json!({"id":123,"full_name":"org/project"})));
                }
                Ok((
                    200,
                    json!({"check_runs":[{"id":9,"app":{"id":app},"name":"daedalus","external_id":"f-1","head_sha":target().sha,"output":{"title":"Building"}}]}),
                ))
            });
            assert_eq!(
                r,
                if app == 7 {
                    Reply::Posted(9)
                } else {
                    Reply::Unknown
                }
            );
        }
    }
    #[test]
    fn deployment_and_status_require_corresponding_receipt() {
        let d = Action::Deployment {
            description: "Built on host".into(),
        };
        let (_, _, body) = payload(&target(), &d);
        assert_eq!(body["payload"]["buildId"], "f-1");
        assert_eq!(body["auto_merge"], false);
        let receipt = json!({"id":13,"performed_via_github_app":{"id":7},"sha":target().sha,"environment":"production","payload":body["payload"]});
        assert_eq!(
            find(&target(), &d.probe(), &json!([receipt])),
            Reply::Posted(13)
        );
        assert_eq!(
            find(&target(), &d.probe(), &json!([receipt, receipt])),
            Reply::Unknown
        );
        let s = Action::Status {
            deployment: 13,
            state: "success".into(),
            description: "ready".into(),
            log: None,
            environment: None,
        };
        let (path, _, mut body) = payload(&target(), &s);
        assert_eq!(path, "deployments/13/statuses");
        assert!(body.get("environment_url").is_none());
        body["id"] = json!(22);
        body["performed_via_github_app"] = json!({"id":7});
        assert_eq!(
            find(&target(), &s.probe(), &json!([body])),
            Reply::Posted(22)
        );
    }
}
