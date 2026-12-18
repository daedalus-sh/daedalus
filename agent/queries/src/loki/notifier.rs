//! How many notifications each Grafana rule sent in a window: the MCP
//! `alerts.recent` tool's `firedRecently` (`host/mcp/ops.ts` `recentAlerts`).
//! Only a rule id and a count leave the reader; never a log line.
use super::Daily;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The window, in hours, the tool accepts.
pub const HOURS: std::ops::RangeInclusive<u8> = 1..=168;
pub const LIMIT: usize = 16 * 1024;
const BODY: usize = 64 * 1024;
/// More rules than this is not a projection this page asked for.
const ROWS: usize = 256;

/// One rule's count, as `lokiVector` maps a row: its `rule_uid` (`?` when the
/// row has none) and the sum.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Fired {
    pub label: String,
    pub value: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Query {
    hours: u8,
    end: Daily,
}
fn tag(hours: u8) -> [u8; 8] {
    let mut t = *b"NTFY000\n";
    t[4..7].copy_from_slice(format!("{hours:03}").as_bytes());
    t
}
impl Query {
    pub fn new(end: Daily, hours: u8) -> Option<Self> {
        HOURS.contains(&hours).then_some(Self { hours, end })
    }
    pub fn encode(self) -> [u8; 16] {
        crate::frame(&tag(self.hours), self.end.as_of())
    }
    pub fn decode(frame: [u8; 16], now: u64) -> Option<Self> {
        let digits = frame.get(4..7)?;
        if &frame[..4] != b"NTFY" || frame[7] != b'\n' || !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let hours: u8 = std::str::from_utf8(digits).ok()?.parse().ok()?;
        let end = crate::decode(&tag(hours), frame, now)?;
        Self::new(Daily(end), hours)
    }
    pub fn path(self) -> String {
        let query = format!(
            r#"sum by (rule_uid) (count_over_time({{container="grafana"}} |= "Sending alerts to local notifier" | logfmt [{}h]))"#,
            self.hours
        );
        format!(
            "/loki/api/v1/query?query={}&time={}000000000",
            crate::encode(&query),
            self.end.as_of()
        )
    }
    /// `lokiVector(…, 'rule_uid')`: each row's label and count, the finite
    /// ones, most first (ties in Loki's order).
    pub fn project(self, body: &[u8]) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        for row in crate::prom::rows(body, "vector", ROWS, BODY)? {
            if row.values.is_some() || row.metric.len() > 1 {
                return None;
            }
            let label = match row.metric.get("rule_uid") {
                Some(uid) if uid.len() <= 128 && !uid.chars().any(char::is_control) => uid.clone(),
                Some(_) => return None,
                None if row.metric.is_empty() => "?".into(),
                None => return None,
            };
            let (t, raw) = row.value?;
            if t != self.end.as_of() {
                return None;
            }
            let Some(Some(value)) = crate::prom::number(&raw) else {
                continue;
            };
            out.push(Fired { label, value });
        }
        out.sort_by(|a, b| b.value.total_cmp(&a.value));
        serde_json::to_vec(&out).ok().filter(|v| v.len() <= LIMIT)
    }
    pub fn reply(bytes: &[u8]) -> Option<Vec<Fired>> {
        if bytes.len() > LIMIT {
            return None;
        }
        let rows: Vec<Fired> = serde_json::from_slice(bytes).ok()?;
        let mut seen = BTreeSet::new();
        (rows.len() <= ROWS
            && rows
                .iter()
                .all(|r| r.value.is_finite() && r.value >= 0. && seen.insert(r.label.as_str())))
        .then_some(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hours_ride_the_frame_and_nothing_else_does() {
        let end = Daily::now(1_800_000_000).unwrap();
        assert!(Query::new(end, 0).is_none());
        assert!(Query::new(end, 169).is_none());
        let q = Query::new(end, 24).unwrap();
        let frame = q.encode();
        assert_eq!(&frame[..8], b"NTFY024\n");
        let back = Query::decode(frame, 1_800_000_000).unwrap();
        assert!(back.path().contains("%5B24h%5D"));
        assert!(back.path().ends_with("&time=1800000000000000000"));
        let mut bad = frame;
        bad[4..7].copy_from_slice(b"200");
        assert!(Query::decode(bad, 1_800_000_000).is_none());
        bad[4..7].copy_from_slice(b"0a1");
        assert!(Query::decode(bad, 1_800_000_000).is_none());
    }

    #[test]
    fn counts_are_projected_most_first() {
        let q = Query::new(Daily::now(1_800_000_000).unwrap(), 24).unwrap();
        let row = |uid: &str, v: &str| json!({"metric":{"rule_uid":uid},"value":[1_800_000_000,v]});
        let body = json!({"status":"success","data":{"resultType":"vector","result":[
            row("a", "3"), row("b", "56"), row("c", "NaN"), row("d", "56")
        ]}});
        let out = q.project(&serde_json::to_vec(&body).unwrap()).unwrap();
        let rows = Query::reply(&out).unwrap();
        assert_eq!(
            rows.iter()
                .map(|r| (r.label.as_str(), r.value))
                .collect::<Vec<_>>(),
            [("b", 56.0), ("d", 56.0), ("a", 3.0)]
        );
        // Another label is not this query's.
        let other = json!({"status":"success","data":{"resultType":"vector","result":[
            {"metric":{"rule_uid":"a","extra":"x"},"value":[1_800_000_000,"1"]}
        ]}});
        assert!(q.project(&serde_json::to_vec(&other).unwrap()).is_none());
    }
}
