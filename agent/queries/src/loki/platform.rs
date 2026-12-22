//! Platform log summaries have fixed selectors. Never copy entire SMTP
//! log entries or remote-control transcripts to the controller.
use super::{count, entries, rows, Daily, DAY};
use serde::{Deserialize, Serialize};
pub const LIMIT: usize = 128 * 1024;
/// What `daedalus-webhook` logs for a delivery whose signature is wrong.
pub const BAD_SIGNATURE: &str = "[github-webhook] bad signature";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Webhook,
    LastSend,
    Remote,
}
use Input::*;
#[derive(Clone, Copy)]
pub struct Query(Input, Daily);
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Report {
    Rejected(u64),
    Delivery(Option<(u64, Option<String>)>),
    Events(Vec<(u64, String)>),
}
impl Input {
    fn magic(self) -> &'static [u8; 8] {
        match self {
            Webhook => b"LOGHOOK\n",
            LastSend => b"LOGRCPT\n",
            Remote => b"LOGCTRL\n",
        }
    }
    pub fn query(self, time: Daily) -> Query {
        Query(self, time)
    }
}
fn event(line: &str) -> Option<String> {
    let b = line.as_bytes();
    if b.len() < 11
        || b[0] != b'['
        || b[3] != b':'
        || b[6] != b':'
        || &b[9..11] != b"] "
        || ![1, 2, 4, 5, 7, 8].iter().all(|i| b[*i].is_ascii_digit())
    {
        return None;
    }
    let text = line[11..].trim_start();
    Some(
        daedalus_redact::redact(text)
            .chars()
            .filter(|c| !c.is_control())
            .take(256)
            .collect(),
    )
}
fn mail(line: &str) -> Option<Option<String>> {
    if !line.starts_with("host=") || !line.contains(" tls=on ") || !line.contains("smtpstatus=250")
    {
        return None;
    }
    Some(
        line.split_whitespace()
            .find_map(|f| f.strip_prefix("recipients="))
            .map(String::from),
    )
}
impl Query {
    pub fn encode(self) -> [u8; 16] {
        crate::frame(self.0.magic(), self.1.as_of())
    }
    pub fn decode(frame: [u8; 16], now: u64) -> Option<Self> {
        [Webhook, LastSend, Remote]
            .into_iter()
            .find_map(|kind| Some(kind.query(Daily(crate::decode(kind.magic(), frame, now)?))))
    }
    pub fn path(self) -> String {
        let t = self.1.as_of();
        let (selector, days, limit) = match self.0 {
            Webhook => {
                let q = crate::encode(&format!(
                    r#"sum(count_over_time({{container="daedalus-webhook"}} |= "{BAD_SIGNATURE}" [24h]))"#
                ));
                return format!("/loki/api/v1/query?query={q}&time={t}000000000");
            }
            LastSend => (
                r#"{stack="system"} |~ "^host=[^ ]+ tls=on .*smtpstatus=250""#,
                30,
                1,
            ),
            Remote => (
                r#"{unit="daedalus-claude-rc.service"} |~ `^\[[0-9]{2}:[0-9]{2}:[0-9]{2}\] `"#,
                14,
                400,
            ),
        };
        format!("/loki/api/v1/query_range?query={}&start={}000000000&end={t}000000000&direction=backward&limit={limit}",crate::encode(selector),t-days*DAY)
    }
    pub fn project(self, body: &[u8]) -> Option<Vec<u8>> {
        let t = self.1.as_of();
        let report = match self.0 {
            Webhook => {
                let n = match rows(body, "vector", 1)?.pop() {
                    None => 0,
                    Some(r) => {
                        let (at, v) = r.value?;
                        if at != t || !r.metric.is_empty() || r.values.is_some() {
                            return None;
                        }
                        count(&v)?
                    }
                };
                Report::Rejected(n)
            }
            LastSend => {
                Report::Delivery(entries(body, t, ("stack", "system"), 30 * DAY, 1, mail)?.pop())
            }
            Remote => Report::Events(
                entries(
                    body,
                    t,
                    ("unit", "daedalus-claude-rc.service"),
                    14 * DAY,
                    400,
                    event,
                )?
                .into_iter()
                .filter(|(_, line)| !line.starts_with("Debug log:"))
                .collect(),
            ),
        };
        let wire = serde_json::to_vec(&(t, report)).ok()?;
        self.parse(&wire)?;
        Some(wire)
    }
    pub fn parse(self, wire: &[u8]) -> Option<Report> {
        if wire.len() > LIMIT {
            return None;
        }
        let (t, r): (u64, Report) = serde_json::from_slice(wire).ok()?;
        if t != self.1.as_of() {
            return None;
        }
        let in_window = |at: u64, days: u64| ((t - days * DAY) * 1000..=t * 1000).contains(&at);
        let clean = |s: &str| !s.chars().any(char::is_control) && daedalus_redact::redact(s) == s;
        let valid = match (&r, self.0) {
            (Report::Rejected(n), Webhook) => *n <= 9_007_199_254_740_991,
            (Report::Delivery(row), LastSend) => row.as_ref().is_none_or(|(at, to)| {
                in_window(*at, 30)
                    && to.as_ref().is_none_or(|s| {
                        s.len() <= 1024 && clean(s) && !s.contains(char::is_whitespace)
                    })
            }),
            (Report::Events(rows), Remote) => {
                rows.len() <= 400
                    && rows.windows(2).all(|w| w[0].0 >= w[1].0)
                    && rows.iter().all(|(at, s)| {
                        in_window(*at, 14)
                            && s.chars().count() <= 256
                            && clean(s)
                            && !s.starts_with("Debug log:")
                    })
            }
            _ => false,
        };
        valid.then_some(r)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_inputs_and_minimal_projection() {
        let t = Daily::now(1800000000).unwrap();
        for src in [Webhook, LastSend, Remote] {
            assert_eq!(
                Query::decode(src.query(t).encode(), t.as_of()).unwrap().0,
                src
            );
        }
        assert!(event("CLI transcript [00:00:00] Session started").is_none());
        assert!(mail("echo: host=a tls=on smtpstatus=250").is_none());
        let q = LastSend.query(t);
        let bytes=q.project(br#"{"status":"success","data":{"resultType":"streams","result":[{"stream":{"stack":"system"},"values":[["1799999999000000000","host=hidden tls=on recipients=test@example.org smtpstatus=250"]]}]}}"#).unwrap();
        assert!(!std::str::from_utf8(&bytes).unwrap().contains("hidden"));
        assert!(Remote.query(t).parse(&bytes).is_none());
        assert!(Webhook.query(t).project(b"{}").is_none());
        assert!(Webhook
            .query(t)
            .path()
            .contains(&crate::encode(r#"{container="daedalus-webhook"}"#)));
    }
}
