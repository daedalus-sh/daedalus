//! Registered service reads for the network proxy. The caller has no
//! transport parameters. One binding per isolated role, no credential slot.
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProxyRead {
    pub operation: Operation,
    pub overview: OptionalInput,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
pub enum Operation {
    #[serde(rename = "network.proxy.traefik.v1")]
    Traefik,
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
