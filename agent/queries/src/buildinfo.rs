//! The version a monitoring server reports about its own binary, from its
//! HTTP API: Prometheus's and Loki's `status/buildinfo`
//! (`app/src/modules/monitoring/data/{metrics,logs}.ts`). A fixed frame per
//! server, a fixed path, and a closed projection: the version string alone,
//! or `null` where the server did not answer one, as `getJson` and the
//! loaders' `?.version ?? null` give.
use serde_json::{json, Value};

/// The reply crossing the reader's socket, at most.
pub const REPLY: usize = 512;
/// A version longer than this is not one.
const TEXT: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Build {
    /// `GET /api/v1/status/buildinfo` → `data.version`.
    Prometheus,
    /// `GET /loki/api/v1/status/buildinfo` → `version`.
    Loki,
}

const ALL: [Build; 2] = [Build::Prometheus, Build::Loki];

impl Build {
    pub const fn frame(self) -> [u8; 16] {
        match self {
            Self::Prometheus => *b"BUILDINFO\nprom\0\0",
            Self::Loki => *b"BUILDINFO\nloki\0\0",
        }
    }
    pub fn decode(frame: [u8; 16]) -> Option<Self> {
        ALL.into_iter().find(|b| b.frame() == frame)
    }
    pub const fn path(self) -> &'static str {
        match self {
            Self::Prometheus => "/api/v1/status/buildinfo",
            Self::Loki => "/loki/api/v1/status/buildinfo",
        }
    }
    /// `{"version": "<string>"}`, or `null`.
    pub fn project(self, body: Option<&[u8]>) -> Vec<u8> {
        let body = body.and_then(|b| serde_json::from_slice::<Value>(b).ok());
        let version = body.as_ref().and_then(|b| match self {
            Self::Prometheus => b.get("data")?.get("version"),
            Self::Loki => b.get("version"),
        });
        let reply = match version {
            Some(Value::String(v)) if v.len() <= TEXT => json!({ "version": v }),
            _ => Value::Null,
        };
        serde_json::to_vec(&reply).unwrap_or_else(|_| b"null".to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_distinct_and_decode() {
        for b in ALL {
            assert_eq!(Build::decode(b.frame()), Some(b));
        }
        assert_ne!(Build::Prometheus.frame(), Build::Loki.frame());
        assert_eq!(Build::decode(*b"BUILDINFO\nother\0"), None);
    }

    #[test]
    fn the_version_alone_or_null() {
        let prom = br#"{"status":"success","data":{"version":"3.8.0","revision":"abc","goVersion":"go1.25"}}"#;
        assert_eq!(
            Build::Prometheus.project(Some(prom)),
            br#"{"version":"3.8.0"}"#
        );
        let loki = br#"{"version":"3.6.3","revision":"x","branch":"HEAD"}"#;
        assert_eq!(Build::Loki.project(Some(loki)), br#"{"version":"3.6.3"}"#);
        // The other's shape, a number, no answer, not JSON: what `?? null` gives.
        assert_eq!(Build::Loki.project(Some(prom)), b"null");
        assert_eq!(
            Build::Prometheus.project(Some(br#"{"data":{"version":3}}"#)),
            b"null"
        );
        assert_eq!(Build::Prometheus.project(None), b"null");
        assert_eq!(Build::Loki.project(Some(b"<html>")), b"null");
    }
}
