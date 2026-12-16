//! Operator-only installation check. The isolated role has one read-only
//! repository grant. Never mount the general installation directory here.
use daedalus_queries::actions::{Binding, Read as Operation};
use serde::Deserialize;
use serde_json::Value;
use std::{
    fs::File,
    io::{self, Read},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const SLOT: &str = "/run/actions/grant.json";
const LIMIT: usize = 4 * 1024 * 1024;

// This is a contract with the trusted minter, not proof about an arbitrary
// bearer token. The minter must restrict the actual GitHub grant as well.
#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Grant {
    repo: String,
    installation: u64,
    generation: u64,
    expires_at: u64,
    permissions: std::collections::BTreeMap<String, String>,
    token: String,
}

impl Grant {
    fn binding(&self) -> Binding<'_> {
        Binding {
            repo: &self.repo,
            installation: self.installation,
            generation: self.generation,
        }
    }

    fn valid(&self, now: u64) -> bool {
        self.expires_at.saturating_sub(now) > 10
            && (1..=4096).contains(&self.token.len())
            && self.token.bytes().all(|b| b.is_ascii_graphic())
            && self.permissions.contains_key("actions")
            && self.permissions.iter().all(|(key, value)| {
                matches!(key.as_str(), "metadata" | "actions" | "contents") && value == "read"
            })
            && self.binding().request(Operation::Workflows).is_some()
    }
}

#[derive(Debug, PartialEq)]
enum Failure {
    Revoked,
    Limited,
    Unavailable,
    Invalid,
}

fn load() -> Result<Grant, Failure> {
    let mut bytes = Vec::new();
    File::open(SLOT)
        .and_then(|f| f.take(8193).read_to_end(&mut bytes))
        .map_err(|_| Failure::Revoked)?;
    if bytes.len() > 8192 {
        return Err(Failure::Invalid);
    }
    serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)
}

fn fetch(path: &str, token: &str) -> Result<Vec<u8>, Failure> {
    let client = ureq::AgentBuilder::new()
        .https_only(true)
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout(Duration::from_secs(6))
        .build();
    let response = match client
        .get(&format!("https://api.github.com{path}"))
        .set("Authorization", &format!("Bearer {token}"))
        .set("User-Agent", "daedalus-actions-reader")
        .set("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(_) => return Err(Failure::Unavailable),
    };
    match response.status() {
        200 => {}
        403 if response.header("Retry-After").is_some()
            || response.header("X-RateLimit-Remaining") == Some("0") =>
        {
            return Err(Failure::Limited)
        }
        429 => return Err(Failure::Limited),
        401 | 403 | 404 => return Err(Failure::Revoked),
        500..=599 => return Err(Failure::Unavailable),
        _ => return Err(Failure::Invalid),
    }
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::Unavailable)?;
    if bytes.len() > LIMIT {
        return Err(Failure::Invalid);
    }
    Ok(bytes)
}

fn read(
    op: Operation,
    mut current: impl FnMut() -> Result<Grant, Failure>,
    now: impl Fn() -> u64,
    exchange: impl FnOnce(&str, &str) -> Result<Vec<u8>, Failure>,
) -> Result<Value, Failure> {
    let grant = current()?;
    if !grant.valid(now()) {
        return Err(Failure::Revoked);
    }
    let request = grant.binding().request(op).ok_or(Failure::Invalid)?;
    let bytes = exchange(&request.path(), &grant.token)?;
    let page = request
        .project(Some(grant.binding()), &bytes)
        .ok_or(Failure::Invalid)?;
    if current()? != grant || !grant.valid(now()) {
        return Err(Failure::Revoked);
    }
    Ok(page)
}

pub fn check() -> io::Result<()> {
    if std::env::args_os().len() != 2 {
        return Err(io::Error::other("unexpected Actions parameters"));
    }
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(u64::MAX, |t| t.as_secs())
    };
    let projected = read(Operation::Workflows, load, now, fetch)
        .map_err(|e| io::Error::other(format!("Actions check: {e:?}")))?;
    println!(
        "workflows={} total={}",
        projected["workflows"].as_array().map_or(0, Vec::len),
        projected["total_count"]
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn grant() -> Grant {
        Grant {
            repo: "org/app".into(),
            installation: 12,
            generation: 1,
            expires_at: 100,
            permissions: [("actions".into(), "read".into())].into(),
            token: "fixture".into(),
        }
    }
    fn reply(path: &str, token: &str) -> Result<Vec<u8>, Failure> {
        assert_eq!(path, "/repos/org/app/actions/workflows?per_page=100");
        assert_eq!(token, "fixture");
        Ok(br#"{"total_count":0,"workflows":[],"extra":"discard"}"#.to_vec())
    }

    #[test]
    fn only_a_current_read_grant_can_return_data() {
        let op = Operation::Workflows;
        let page = read(op, || Ok(grant()), || 1, reply).unwrap();
        assert!(page.get("extra").is_none());
        for change in [
            "repo",
            "installation",
            "generation",
            "token",
            "expired",
            "write",
        ] {
            let mut new = grant();
            match change {
                "repo" => new.repo = "other/app".into(),
                "installation" => new.installation += 1,
                "generation" => new.generation += 1,
                "token" => new.token = "rotated".into(),
                "expired" => new.expires_at = 1,
                _ => {
                    new.permissions.insert("checks".into(), "write".into());
                }
            }
            let mut grants = [grant(), new].into_iter();
            assert_eq!(
                read(op, || Ok(grants.next().unwrap()), || 1, reply),
                Err(Failure::Revoked)
            );
        }
    }

    #[test]
    fn refuse_before_fetch_and_never_retry_anonymously() {
        let op = Operation::Workflows;
        let mut broad = grant();
        broad
            .permissions
            .insert("deployments".into(), "write".into());
        assert!(!broad.valid(1));
        for bad in [
            broad,
            Grant {
                repo: "org/../other".into(),
                ..grant()
            },
            Grant {
                expires_at: 11,
                ..grant()
            },
        ] {
            let mut single = Some(bad);
            assert_eq!(
                read(op, || Ok(single.take().unwrap()), || 1, |_, _| panic!()),
                Err(Failure::Revoked)
            );
        }
        assert_eq!(
            read(op, || Ok(grant()), || 1, |_, _| Err(Failure::Limited)),
            Err(Failure::Limited)
        );
        assert_eq!(
            read(op, || Ok(grant()), || 1, |_, _| Ok(vec![0; LIMIT + 1])),
            Err(Failure::Invalid)
        );
    }
}
