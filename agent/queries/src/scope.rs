//! The only dynamic selector is a canonical app DNS label. A scope is
//! authorized by the controller after the app lookup, then parsed again
//! here at the private reader. No URLs, expressions or free-form selectors.
pub const SIZE: usize = 59;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name([u8; SIZE]);
impl Name {
    pub fn parse(name: &str) -> Option<Self> {
        if name.is_empty()
            || name.len() > SIZE
            || name.starts_with('-')
            || name.ends_with('-')
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return None;
        }
        let mut bytes = [0; SIZE];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        Some(Self(bytes))
    }
    pub fn decode(bytes: [u8; SIZE]) -> Option<Self> {
        let text = std::str::from_utf8(&bytes).ok()?.trim_end_matches('\0');
        Self::parse(text)
    }
    pub fn label(&self) -> &str {
        std::str::from_utf8(&self.0)
            .expect("validated ASCII")
            .trim_end_matches('\0')
    }
    pub fn frame(self, header: [u8; 16]) -> [u8; 16 + SIZE] {
        let mut out = [0; 16 + SIZE];
        out[..16].copy_from_slice(&header);
        out[16..].copy_from_slice(&self.0);
        out
    }
}
// The cluster comparison is the existing owner-only top ten. All detail
// rates are scoped to precisely one database, never a name pattern.
pub(crate) const DATABASE: &[(&str, &str)] = &[
    ("sizeBytes", r#"pg_database_size_bytes{datname="@app"}"#),
    (
        "connections",
        r#"pg_stat_database_numbackends{datname="@app"}"#,
    ),
    ("maxConnections", "pg_settings_max_connections"),
    (
        "connectionLimit",
        r#"pg_database_connection_limit{datname="@app"}"#,
    ),
    (
        "commitsPerSec",
        r#"rate(pg_stat_database_xact_commit{datname="@app"}[10m])"#,
    ),
    (
        "rollbacksPerSec",
        r#"rate(pg_stat_database_xact_rollback{datname="@app"}[10m])"#,
    ),
    (
        "cacheHit",
        r#"rate(pg_stat_database_blks_hit{datname="@app"}[10m])"#,
    ),
    (
        "cacheRead",
        r#"rate(pg_stat_database_blks_read{datname="@app"}[10m])"#,
    ),
    (
        "fetched",
        r#"rate(pg_stat_database_tup_fetched{datname="@app"}[10m])"#,
    ),
    (
        "inserted",
        r#"rate(pg_stat_database_tup_inserted{datname="@app"}[10m])"#,
    ),
    (
        "updated",
        r#"rate(pg_stat_database_tup_updated{datname="@app"}[10m])"#,
    ),
    (
        "deleted",
        r#"rate(pg_stat_database_tup_deleted{datname="@app"}[10m])"#,
    ),
    ("deadlocks", r#"pg_stat_database_deadlocks{datname="@app"}"#),
    (
        "tempBytes",
        r#"pg_stat_database_temp_bytes{datname="@app"}"#,
    ),
    ("cluster", "topk(10, pg_database_size_bytes)"),
];
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical_names_only() {
        for value in [
            "",
            "-abc",
            "abc-",
            "A",
            "a.b",
            "a/b",
            "a|b",
            "a\0b",
            "a\"",
            "a\n",
            "雪",
            &"x".repeat(SIZE + 1),
        ] {
            assert!(Name::parse(value).is_none());
        }
        for value in ["a", "a-1", "1", &"x".repeat(SIZE)] {
            let name = Name::parse(value).unwrap();
            assert_eq!(name.label(), value);
            assert_eq!(Name::decode(name.0), Some(name));
        }
        let mut broken = [0; SIZE];
        broken[0] = b'a';
        broken[2] = b'b';
        assert!(Name::decode(broken).is_none());
    }
}
#[cfg(test)]
mod binding {
    use super::*;
    use crate::{
        history::{Chart, History},
        summary::Summary,
        Daily,
    };
    #[test]
    fn both_directions_require_name_and_database_binding() {
        let now = 1800000000;
        let t = Daily::now(now).unwrap();
        let name = Name::parse("demo-3").unwrap();
        for db in [false, true] {
            let q = Summary::app(t, name, db);
            assert!(Summary::decode(q.encode(), now).is_none());
            let bound = Summary::decode_app(q.encode(), now, name).unwrap();
            let path = bound.path(|_| None).unwrap();
            assert_eq!(path.matches("app%2Ddemo%2D3").count(), 7);
            assert_eq!(path.contains("datname%3D%22demo%2D3%22"), db);
            assert!(!path.contains("%40app"));
            assert!(Summary::decode_app(q.encode(), now + 31, name).is_none());
        }
        for chart in [Chart::App(name), Chart::AppDb(name)] {
            let q = History::new(chart, t);
            assert!(History::decode(q.encode(), now).is_none());
            let bound = History::decode_app(q.encode(), now, name).unwrap();
            assert!(bound.path(|_| None).unwrap().contains("demo%2D3"));
            assert!(Summary::decode_app(q.encode(), now, name).is_none());
        }
    }
}
