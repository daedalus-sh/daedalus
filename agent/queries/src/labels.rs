//! Version labels from Prometheus: a series whose value is always 1 and
//! whose labels carry what a service reports about itself (`pg_static`,
//! `garage_build_info`). A fixed frame per series, a fixed instant query,
//! and a closed projection: the series' rows in Prometheus's order, each
//! holding only the labels its tab reads.
//!
//! Each projection is the `ctx.prom.vector(query)` rows the Node loader
//! reads, cut to those labels, so the controller can compute the same value.
use serde_json::{Map, Value};

/// The reply crossing the reader's socket, at most.
pub const REPLY: usize = 16 * 1024;
/// Prometheus's answer for one of these series, with room.
pub const BODY: usize = 256 * 1024;
/// Rows kept: Node reads the first; a few more keep the order observable.
const ROWS: usize = 16;
/// A label value longer than this is not a version.
const VALUE: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Series {
    /// `pg_static` (`database/data/postgres.ts`, `pgVersion`).
    PgStatic,
    /// `garage_build_info{job="garage"}` (`database/data/garage.ts`).
    GarageBuild,
    /// `zot_info` (`lib/apps/registries.ts`, loadImages): the `commit` label
    /// carries the build's version.
    ZotInfo,
}

const ALL: [Series; 3] = [Series::PgStatic, Series::GarageBuild, Series::ZotInfo];

impl Series {
    pub const fn frame(self) -> [u8; 16] {
        match self {
            Self::PgStatic => *b"PROMLABEL\npgstat",
            Self::GarageBuild => *b"PROMLABEL\ngarage",
            Self::ZotInfo => *b"PROMLABEL\nzotinf",
        }
    }
    pub fn decode(frame: [u8; 16]) -> Option<Self> {
        ALL.into_iter().find(|s| s.frame() == frame)
    }
    fn query(self) -> &'static str {
        match self {
            Self::PgStatic => "pg_static",
            Self::GarageBuild => "garage_build_info{job=\"garage\"}",
            Self::ZotInfo => "zot_info",
        }
    }
    fn labels(self) -> &'static [&'static str] {
        match self {
            Self::PgStatic => &["short_version", "version"],
            Self::GarageBuild => &["version"],
            Self::ZotInfo => &["commit"],
        }
    }
    pub fn path(self) -> String {
        let mut path = String::from("/api/v1/query?query=");
        for b in self.query().bytes() {
            if b.is_ascii_alphanumeric() || b == b'_' {
                path.push(b as char);
            } else {
                path.push_str(&format!("%{b:02X}"));
            }
        }
        path
    }
    /// `[{label: value}]`, or `None` when the answer is not a vector
    /// document or holds more than the projection keeps.
    pub fn project(self, bytes: &[u8]) -> Option<Vec<u8>> {
        if bytes.len() > BODY {
            return None;
        }
        let body: Value = serde_json::from_slice(bytes).ok()?;
        // `body?.data?.result ?? []` (`host/prom.ts`, `promVector`): no
        // status check, and a missing list is an empty one.
        let empty = vec![];
        let result = match body.get("data").and_then(|d| d.get("result")) {
            None | Some(Value::Null) => &empty,
            Some(list) => list.as_array()?,
        };
        let mut rows = vec![];
        for row in result.iter().take(ROWS) {
            let metric = row.get("metric")?.as_object()?;
            let mut kept = Map::new();
            for &label in self.labels() {
                if let Some(v) = metric.get(label) {
                    let v = v.as_str()?;
                    if v.len() > VALUE {
                        return None;
                    }
                    kept.insert(label.into(), v.into());
                }
            }
            rows.push(Value::Object(kept));
        }
        serde_json::to_vec(&rows).ok().filter(|v| v.len() <= REPLY)
    }
    /// The controller's side: the projected rows, each a label map.
    pub fn reply(bytes: &[u8]) -> Option<Vec<Map<String, Value>>> {
        if bytes.len() > REPLY {
            return None;
        }
        let rows: Vec<Map<String, Value>> = serde_json::from_slice(bytes).ok()?;
        rows.iter()
            .all(|r| r.values().all(Value::is_string))
            .then_some(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frames_are_distinct_and_paths_fixed() {
        for s in ALL {
            assert_eq!(Series::decode(s.frame()), Some(s));
        }
        assert_eq!(Series::PgStatic.path(), "/api/v1/query?query=pg_static");
        assert_eq!(
            Series::GarageBuild.path(),
            "/api/v1/query?query=garage_build_info%7Bjob%3D%22garage%22%7D"
        );
        assert_eq!(Series::decode(*b"PROMLABEL\nother\0"), None);
    }
    #[test]
    fn projection_keeps_only_the_read_labels_in_order() {
        let body = br#"{"status":"success","data":{"resultType":"vector","result":[
            {"metric":{"__name__":"pg_static","short_version":"17.2.0","version":"PostgreSQL 17.2 on x86_64","server":"pg:5432"},"value":[1,"1"]},
            {"metric":{"version":"PostgreSQL 16"},"value":[1,"1"]}]}}"#;
        let rows = Series::reply(&Series::PgStatic.project(body).unwrap()).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].len(), 2);
        assert_eq!(rows[0]["short_version"], "17.2.0");
        assert!(!rows[0].contains_key("server"));
        assert_eq!(rows[1]["version"], "PostgreSQL 16");
        assert_eq!(
            Series::PgStatic
                .project(br#"{"status":"error","data":{}}"#)
                .unwrap(),
            b"[]"
        );
        assert!(Series::PgStatic
            .project(br#"{"status":"success","data":{"result":[{"metric":{"version":1}}]}}"#)
            .is_none());
        let empty = Series::GarageBuild
            .project(br#"{"status":"success","data":{"result":[]}}"#)
            .unwrap();
        assert_eq!(empty, b"[]");
    }
}
