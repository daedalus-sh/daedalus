//! Registered service projections. Credentials and destinations stay in the outbound role.
pub mod ai;
mod arr;
pub mod calls;
mod clock;
pub mod downloads;
pub mod gateway;
pub mod home;
pub mod indexer;
pub mod library;
pub mod open_webui;
pub mod pantry;
mod projection;
pub mod reader;
pub mod registries;
pub mod registry;
pub mod routes;
pub mod seerr;
pub mod wanted;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "operation", deny_unknown_fields)]
pub enum ProxyRead {
    #[serde(rename = "network.proxy.traefik.v1")]
    Traefik { overview: OptionalInput },
    #[serde(rename = "network.proxy.routers.v1")]
    Routers {},
    #[serde(rename = "network.dns.served-hosts.v1")]
    ServedHosts {},
}

pub const ROUTER_BODY: usize = 512 * 1024;
pub const ROUTER_REPLY: usize = 256 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Router {
    name: String,
    rule: Option<String>,
    status: Option<String>,
    #[serde(default)]
    entry_points: Vec<String>,
    #[serde(default)]
    middlewares: Vec<String>,
}

/// Only inputs needed for the proxy display join. Never forward rules,
/// backend targets or unrelated middleware names.
#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub name: String,
    pub host: String,
    pub remote: bool,
    pub via: Option<String>,
    pub disabled: bool,
}

/// The DNS tab needs every alias across both tables. Only names cross
/// the local socket, never complete router rules or service targets.
pub fn host_names(bytes: &[u8]) -> Option<std::collections::BTreeSet<String>> {
    #[derive(Deserialize)]
    struct Rule {
        rule: String,
    }
    if bytes.len() > ROUTER_BODY {
        return None;
    }
    let rows: Vec<Rule> = serde_json::from_slice(bytes).ok()?;
    if rows.len() > 1024 {
        return None;
    }
    let mut names = std::collections::BTreeSet::new();
    for row in rows {
        for marker in ["Host(`", "HostSNI(`"] {
            for entry in row.rule.split(marker).skip(1) {
                let Some((name, _)) = entry.split_once("`)") else {
                    continue;
                };
                if name.is_empty()
                    || name.len() > 256
                    || name.contains('`')
                    || name.chars().any(char::is_control)
                {
                    return None;
                }
                names.insert(name.to_owned());
                if names.len() > 2048 {
                    return None;
                }
            }
        }
    }
    Some(names)
}

pub fn routes(bytes: &[u8]) -> Option<Vec<Route>> {
    if bytes.len() > ROUTER_BODY {
        return None;
    }
    let rows: Vec<Router> = serde_json::from_slice(bytes).ok()?;
    if rows.len() > 1024 {
        return None;
    }
    let mut out = vec![];
    for r in rows {
        let rule = r.rule.as_deref().unwrap_or_default();
        let Some(host) = rule.split("Host(`").skip(1).find_map(|v| {
            let (name, _) = v.split_once("`)")?;
            (!name.is_empty() && !name.contains('`')).then_some(name)
        }) else {
            continue;
        };
        let via = r
            .middlewares
            .iter()
            .find(|m| m.starts_with("oidc-"))
            .map(|m| m.strip_suffix("@file").unwrap_or(m).to_owned());
        if [&r.name[..], host]
            .into_iter()
            .chain(via.as_deref())
            .any(|s| s.is_empty() || s.len() > 256 || s.chars().any(char::is_control))
        {
            return None;
        }
        out.push(Route {
            name: r.name,
            host: host.to_owned(),
            remote: r.entry_points.iter().any(|e| e == "cfweb"),
            disabled: r.status.as_deref().is_some_and(|s| s != "enabled"),
            via,
        });
    }
    Some(out)
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum OptionalInput {
    Absent,
    Disabled,
    Enabled,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(
    tag = "state",
    content = "value",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum Input<T> {
    Absent,
    Disabled,
    Failed,
    Ready(T),
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Proxy {
    pub version: Input<Version>,
    pub overview: Input<Counts>,
}
#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Version {
    pub version: String,
    pub codename: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Counts {
    pub routers: u64,
    pub services: u64,
    pub middlewares: u64,
    pub errors: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct VersionResponse {
    version: String,
    codename: Option<String>,
}

fn safe(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_+ ".contains(&b))
}
pub fn version(bytes: &[u8]) -> Option<Version> {
    let v: VersionResponse = serde_json::from_slice(bytes).ok()?;
    if !safe(&v.version)
        || !v.version.as_bytes()[0].is_ascii_digit()
        || !v.codename.as_deref().is_none_or(safe)
    {
        return None;
    }
    Some(Version {
        version: v.version,
        codename: v.codename,
    })
}

#[derive(Deserialize)]
struct Overview {
    http: Http,
}
#[derive(Deserialize)]
struct Http {
    routers: Count,
    services: Count,
    middlewares: Count,
}
#[derive(Deserialize)]
struct Count {
    total: u64,
    #[serde(default)]
    errors: u64,
}

pub fn counts(bytes: &[u8]) -> Option<Counts> {
    let http = serde_json::from_slice::<Overview>(bytes).ok()?.http;
    let mut errors = 0u64;
    for count in [&http.routers, &http.services, &http.middlewares] {
        if count.errors > count.total || count.total > u32::MAX.into() {
            return None;
        }
        errors += count.errors;
    }
    Some(Counts {
        routers: http.routers.total,
        services: http.services.total,
        middlewares: http.middlewares.total,
        errors,
    })
}

impl ProxyRead {
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 128 {
            return None;
        }
        serde_json::from_slice(bytes).ok()
    }
}
impl Proxy {
    pub fn encode(&self) -> Option<Vec<u8>> {
        serde_json::to_vec(self).ok().filter(|v| v.len() <= 1024)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn route_projection_is_closed_and_preserves_both_entries() {
        let rows=routes(br#"[
        {"name":"internal","rule":"PathPrefix(`/`)"},
        {"name":"a","rule":"Host(`a.example`) && Path(`/private`)","middlewares":["secret","oidc-test@file"],"service":"hidden"},
        {"name":"b","rule":"Host(`a.example`)","entryPoints":["cfweb"],"status":"disabled"}
        ]"#).unwrap();
        assert_eq!(
            serde_json::to_value(rows).unwrap(),
            serde_json::json!([
        {"name":"a","host":"a.example","remote":false,"via":"oidc-test","disabled":false},
        {"name":"b","host":"a.example","remote":true,"via":null,"disabled":true}])
        );
        assert!(routes(&vec![b' '; ROUTER_BODY + 1]).is_none());
        assert!(
            ProxyRead::decode(br#"{"operation":"network.proxy.routers.v1","url":"x"}"#).is_none()
        );
        assert!(ProxyRead::decode(br#"{"operation":"network.proxy.routers.v1"}"#).is_some());
    }
    #[test]
    fn dns_names_include_aliases_and_tcp_without_paths() {
        let rows=br#"[{"rule":"Host(`a.example`) || Host(`b.example`) && Path(`/private`)"},{"rule":"HostSNI(`db.example`)"},{"rule":"Host(`a.example`)"}]"#;
        assert_eq!(
            host_names(rows).unwrap().into_iter().collect::<Vec<_>>(),
            ["a.example", "b.example", "db.example"]
        );
        assert!(host_names(br#"[{}]"#).is_none());
        assert!(host_names(b"[]").unwrap().is_empty());
        assert!(ProxyRead::decode(
            br#"{"operation":"network.dns.served-hosts.v1","path":"other"}"#
        )
        .is_none());
    }
    #[test]
    fn closed_contract() {
        for input in [
            r#"{"operation":"network.proxy.traefik.v2","overview":"enabled"}"#,
            r#"{"operation":"network.proxy.traefik.v1","overview":"enabled","url":"https://other.invalid"}"#,
            r#"{"operation":"network.proxy.traefik.v1","overview":"enabled","method":"POST"}"#,
            r#"{"operation":"network.proxy.traefik.v1","overview":"enabled","token":"unexpected"}"#,
        ] {
            assert!(serde_json::from_str::<ProxyRead>(input).is_err());
        }
        assert!(serde_json::from_str::<Version>(r#"{"version":"3","secret":1}"#).is_err());
        assert!(version(br#"{"Version":"3\n"}"#).is_none());
        let v = version(br#"{"Version":"3.2.1","Codename":"test","token":"private"}"#).unwrap();
        assert_eq!(
            serde_json::to_value(v).unwrap(),
            serde_json::json!({"version":"3.2.1","codename":"test"})
        );
        assert!(counts(br#"{"http":{"routers":{"total":0,"errors":1},"services":{"total":0},"middlewares":{"total":1}}}"#).is_none());
    }
}
