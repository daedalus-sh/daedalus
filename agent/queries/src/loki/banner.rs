//! A service's startup banner, for the one fact in it a tab compares with
//! upstream (wave 6.2.3): gluetun's build commit and SearXNG's version.
//! Fixed selectors, the newest line in thirty days; only the parsed token
//! crosses the socket, never the line.
use super::{stream::labelled, Daily, BODY, DAY};
pub const LIMIT: usize = 1024;
const DAYS: u64 = 30;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// `Running version … (commit b00279b) …`, from any gluetun instance:
    /// every instance runs the same image pin.
    Gluetun,
    /// `SearXNG 2026.7.30-afdfd8161`.
    Searxng,
}
use Input::*;
#[derive(Clone, Copy)]
pub struct Query(Input, Daily);
impl Input {
    fn magic(self) -> &'static [u8; 8] {
        match self {
            Gluetun => b"LOGGLUE\n",
            Searxng => b"LOGSRXN\n",
        }
    }
    pub fn query(self, time: Daily) -> Query {
        Query(self, time)
    }
}
/// A gluetun container's name, as `mkGluetunInstance` makes them.
fn gluetun(container: &str) -> bool {
    container
        .strip_prefix("gluetun")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        && container.len() <= 64
        && container
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn commit(line: &str) -> Option<String> {
    if !line.contains("Running version") {
        return None;
    }
    let sha = line.split("(commit ").nth(1)?.split(')').next()?;
    ((7..=40).contains(&sha.len())
        && sha
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    .then(|| sha.to_owned())
}
fn version(line: &str) -> Option<String> {
    let token = line.trim().strip_prefix("SearXNG")?;
    let token = token
        .strip_prefix(char::is_whitespace)?
        .split_whitespace()
        .next()?;
    token_ok(token).then(|| token.to_owned())
}
fn token_ok(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= 64
        && t.as_bytes()[0].is_ascii_digit()
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".+-_".contains(&b))
}
impl Query {
    pub fn encode(self) -> [u8; 16] {
        crate::frame(self.0.magic(), self.1.as_of())
    }
    pub fn decode(frame: [u8; 16], now: u64) -> Option<Self> {
        [Gluetun, Searxng]
            .into_iter()
            .find_map(|kind| Some(kind.query(Daily(crate::decode(kind.magic(), frame, now)?))))
    }
    pub fn path(self) -> String {
        let t = self.1.as_of();
        let selector = match self.0 {
            Gluetun => r#"{container=~"gluetun(-[a-z0-9-]+)?"} |= "Running version""#,
            Searxng => r#"{container="searxng"} |~ "^SearXNG [0-9]""#,
        };
        format!(
            "/loki/api/v1/query_range?query={}&start={}000000000&end={t}000000000&direction=backward&limit=1",
            crate::encode(selector),
            t - DAYS * DAY
        )
    }
    /// The token of the newest banner, or `None` when there was none.
    pub fn project(self, body: &[u8]) -> Option<Vec<u8>> {
        let t = self.1.as_of();
        let kind = self.0;
        let rows = labelled(body, t, DAYS * DAY, 1, BODY, |labels, line| {
            let container = labels.get("container")?;
            match kind {
                Gluetun if gluetun(container) => Some(commit(line)),
                Searxng if container == "searxng" => Some(version(line)),
                _ => None,
            }
        })?;
        let token: Option<String> = rows.into_iter().next().and_then(|(_, token)| token);
        let wire = serde_json::to_vec(&(t, token)).ok()?;
        self.parse(&wire)?;
        Some(wire)
    }
    pub fn parse(self, wire: &[u8]) -> Option<Option<String>> {
        if wire.len() > LIMIT {
            return None;
        }
        let (t, token): (u64, Option<String>) = serde_json::from_slice(wire).ok()?;
        let valid = t == self.1.as_of()
            && token.as_deref().is_none_or(|s| match self.0 {
                Gluetun => {
                    (7..=40).contains(&s.len())
                        && s.bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                }
                Searxng => token_ok(s),
            });
        valid.then_some(token)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn body(container: &str, line: &str) -> Vec<u8> {
        serde_json::to_vec(
            &serde_json::json!({"status":"success","data":{"resultType":"streams","result":[
            {"stream":{"container":container},"values":[["1799999999000000000",line]]}]}}),
        )
        .unwrap()
    }
    #[test]
    fn fixed_inputs_and_only_the_token() {
        let t = Daily::now(1800000000).unwrap();
        for src in [Gluetun, Searxng] {
            assert_eq!(
                Query::decode(src.query(t).encode(), t.as_of()).unwrap().0,
                src
            );
        }
        let q = Gluetun.query(t);
        let line = "2026-07-29T00:00:00Z INFO Running version latest built on 2026-07-29T10:00:00Z (commit b00279b) on Linux secret";
        let wire = q.project(&body("gluetun-argus", line)).unwrap();
        assert_eq!(q.parse(&wire), Some(Some("b00279b".into())));
        assert!(!String::from_utf8(wire).unwrap().contains("secret"));
        // Another container's line is no banner of this family.
        assert!(q.project(&body("gluetunx", line)).is_none());
        let s = Searxng.query(t);
        let wire = s
            .project(&body("searxng", "SearXNG 2026.7.30-afdfd8161"))
            .unwrap();
        assert_eq!(s.parse(&wire), Some(Some("2026.7.30-afdfd8161".into())));
        let none = br#"{"status":"success","data":{"resultType":"streams","result":[]}}"#;
        assert_eq!(s.parse(&s.project(none).unwrap()), Some(None));
        // A reply for another family's token is refused.
        assert!(Gluetun.query(t).parse(&wire).is_none());
    }
}
