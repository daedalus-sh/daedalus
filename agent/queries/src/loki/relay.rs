//! Only the three fixed mail delivery sources. Do not forward raw log lines,
//! envelopes, SMTP credentials, or arbitrary labels.
use super::{stream::labelled, Daily, DAY};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const BODY: usize = 2 * 1024 * 1024;
pub const LIMIT: usize = 1024 * 1024;
const MONTH: u64 = 30 * DAY;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Relay,
    Healthchecks,
    Grafana,
}
use Source::*;
#[derive(Clone, Copy)]
pub struct Query(Source, Daily);

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Delivery {
    pub at: u64,
    pub unit: String,
    pub recipients: Vec<String>,
    pub bytes: Option<u64>,
    pub smtp_status: Option<u16>,
    pub smtp_message: Option<String>,
    pub exit_code: String,
    pub error: Option<String>,
}
impl Delivery {
    pub fn ok(&self) -> bool {
        self.exit_code == "EX_OK"
    }
    pub fn about(&self) -> Option<&str> {
        self.unit
            .strip_prefix("notify-email@")?
            .strip_suffix(".service")
            .filter(|s| !s.is_empty())
    }
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Failure {
    pub at: u64,
    pub error: String,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub enum Report {
    Relay(Vec<Delivery>),
    Healthchecks {
        sent: usize,
        failed: usize,
    },
    Grafana {
        failed: usize,
        last: Option<Failure>,
    },
}
fn fields(line: &str) -> BTreeMap<&str, &str> {
    // msmtp does not escape embedded quotes. Only another known key
    // terminates a field, even if a value contains spaces.
    let mut out = BTreeMap::new();
    let mut end = line.len();
    for (i, _) in line
        .rmatch_indices(char::is_whitespace)
        .map(|(i, c)| (i + c.len(), c))
        .chain(std::iter::once((0, "")))
    {
        let Some((k, v)) = line[i..end].split_once('=') else {
            continue;
        };
        if matches!(
            k,
            "host"
                | "tls"
                | "auth"
                | "user"
                | "from"
                | "recipients"
                | "mailsize"
                | "smtpstatus"
                | "smtpmsg"
                | "errormsg"
                | "exitcode"
        ) {
            let raw = v.trim();
            out.entry(k).or_insert_with(|| {
                raw.strip_prefix('\'')
                    .and_then(|s| s.strip_suffix('\''))
                    .unwrap_or(raw)
            });
            end = i;
        }
    }
    out
}
fn diagnosis(s: &str) -> String {
    daedalus_redact::redact(s)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(512)
        .collect()
}
fn delivery(unit: &str, line: &str) -> Option<Delivery> {
    if !line.starts_with("host=") || line.len() > 16384 {
        return None;
    }
    let f = fields(line);
    let code = *f.get("exitcode")?;
    Some(Delivery {
        at: 0,
        unit: unit.into(),
        recipients: f
            .get("recipients")
            .unwrap_or(&"")
            .split(',')
            .filter(|v| !v.is_empty())
            .map(String::from)
            .collect(),
        bytes: f.get("mailsize").and_then(|v| v.parse().ok()),
        smtp_status: f.get("smtpstatus").and_then(|v| v.parse().ok()),
        smtp_message: f.get("smtpmsg").map(|s| diagnosis(s)),
        exit_code: code.into(),
        error: (code != "EX_OK").then(|| diagnosis(f.get("errormsg").unwrap_or(&code))),
    })
}
fn grafana(line: &str) -> String {
    // Quoted logfmt value. Never substitute the entire line on a parse error.
    if let Some((_, tail)) = line.split_once(" err=") {
        if let Some(Ok(v)) = serde_json::Deserializer::from_str(tail)
            .into_iter::<String>()
            .next()
        {
            return diagnosis(&v);
        }
    }
    "Email delivery failed".into()
}
impl Source {
    fn spec(self) -> (&'static [u8; 8], &'static str, usize) {
        match self {
            // msmtp is the host sendmail binary. Exclude container stdout
            // before scanning, including containers which quote a host log.
            Relay => (
                b"LOGSMTP\n",
                r#"{unit=~".+",container=""} |~ "^host=.* exitcode=EX_""#,
                1000,
            ),
            Healthchecks => (
                b"LOGHCML\n",
                r#"{container="healthchecks"} |~ `^\s+\S+ \(email\) `"#,
                2000,
            ),
            Grafana => (
                b"LOGGFML\n",
                r#"{container="grafana"} |= "Notify for alerts failed" |= "email""#,
                500,
            ),
        }
    }
    pub fn query(self, time: Daily) -> Query {
        Query(self, time)
    }
}
impl Query {
    pub fn encode(self) -> [u8; 16] {
        crate::frame(self.0.spec().0, self.1.as_of())
    }
    pub fn decode(frame: [u8; 16], now: u64) -> Option<Self> {
        [Relay, Healthchecks, Grafana]
            .into_iter()
            .find_map(|s| Some(s.query(Daily(crate::decode(s.spec().0, frame, now)?))))
    }
    pub fn path(self) -> String {
        let (_, query, n) = self.0.spec();
        let t = self.1.as_of();
        format!("/loki/api/v1/query_range?query={}&start={}000000000&end={t}000000000&direction=backward&limit={n}",crate::encode(query),t-MONTH)
    }
    pub fn project(self, body: &[u8]) -> Option<Vec<u8>> {
        let t = self.1.as_of();
        let n = self.0.spec().2;

        let out = match self.0 {
            Relay => {
                let rows = labelled(body, t, MONTH, n, BODY, |labels, line| {
                    if labels.get("container").is_some_and(|c| !c.is_empty()) {
                        return None;
                    }
                    delivery(labels.get("unit").filter(|v| !v.is_empty())?, line)
                })?;
                Report::Relay(
                    rows.into_iter()
                        .map(|(at, mut d)| {
                            d.at = at;
                            d
                        })
                        .collect(),
                )
            }
            Healthchecks => {
                let rows = labelled(body, t, MONTH, n, BODY, |labels, line| {
                    if labels.get("container")? != "healthchecks" {
                        return None;
                    }
                    Some(line.split_once("(email) OK").is_some_and(|(_, v)| {
                        !v.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                    }))
                })?;
                let sent = rows.iter().filter(|(_, ok)| *ok).count();
                Report::Healthchecks {
                    sent,
                    failed: rows.len() - sent,
                }
            }
            Grafana => {
                let rows = labelled(body, t, MONTH, n, BODY, |labels, line| {
                    if labels.get("container")? != "grafana" {
                        return None;
                    }
                    Some(grafana(line))
                })?;
                Report::Grafana {
                    failed: rows.len(),
                    last: rows.first().map(|(at, s)| Failure {
                        at: *at,
                        error: s.clone(),
                    }),
                }
            }
        };
        let wire = serde_json::to_vec(&(t, out)).ok()?;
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
        let n = self.0.spec().2;
        let range = (t - MONTH) * 1000..=t * 1000;
        let plain =
            |s: &str| !s.chars().any(char::is_control) && s.len() <= 2048 && diagnosis(s) == s;
        let valid = match (&r, self.0) {
            (Report::Relay(ds), Relay) => {
                ds.len() <= n
                    && ds.windows(2).all(|w| w[0].at >= w[1].at)
                    && ds.iter().all(|d| {
                        range.contains(&d.at)
                            && !d.unit.is_empty()
                            && plain(&d.unit)
                            && d.exit_code.starts_with("EX_")
                            && d.exit_code.len() <= 40
                            && d.exit_code
                                .bytes()
                                .all(|c| c.is_ascii_uppercase() || c == b'_')
                            && d.ok() == d.error.is_none()
                            && d.recipients.len() <= 128
                            && d.recipients
                                .iter()
                                .chain(d.error.iter())
                                .chain(d.smtp_message.iter())
                                .all(|v| plain(v))
                    })
            }
            (Report::Healthchecks { sent, failed }, Healthchecks) => {
                sent.checked_add(*failed)? <= n
            }
            (Report::Grafana { failed, last }, Grafana) => {
                *failed <= n
                    && (*failed == 0) == last.is_none()
                    && last
                        .as_ref()
                        .is_none_or(|f| range.contains(&f.at) && plain(&f.error))
            }
            _ => false,
        };
        valid.then_some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const T: u64 = 1800000000;
    fn example(source: Source, label: &str, name: &str, line: &str) -> Option<Report> {
        let q = source.query(Daily::now(T)?);
        let body = json!({"status":"success","data":{"resultType":"streams","result":[{"stream":{(label):name},"values":[["1799999999000000000",line]]}]}});
        let bytes = q.project(&serde_json::to_vec(&body).ok()?)?;
        assert!(!std::str::from_utf8(&bytes).unwrap().contains("hidden"));
        let q = Query::decode(q.encode(), T)?;
        assert!(q.0.query(Daily::now(T + 1)?).parse(&bytes).is_none());
        q.parse(&bytes)
    }
    #[test]
    fn relay_fields_are_bounded_and_echoes_excluded() {
        let raw="host=hidden user=hidden recipients=a,b smtpstatus=550 errormsg='wasn't delivered' exitcode=EX_NOPERM";
        let Report::Relay(r) =
            example(Relay, "unit", "notify-email@foo.service.service", raw).unwrap()
        else {
            panic!()
        };
        assert_eq!(r[0].about(), Some("foo.service"));
        assert_eq!(r[0].error.as_deref(), Some("wasn't delivered"));
        assert_eq!(r[0].recipients.len(), 2);
        assert!(!r[0].ok());
        assert!(example(Relay, "unit", "loki.service", &format!("query: {raw}")).is_none());
        assert!(example(Relay, "container", "foo", raw).is_none());
        let body = json!({"status":"success","data":{"resultType":"streams","result":[{"stream":{"unit":"a.service","container":"echo"},"values":[["1799999999000000000",raw]]}]}});
        assert!(Relay
            .query(Daily::now(T).unwrap())
            .project(&serde_json::to_vec(&body).unwrap())
            .is_none());
    }
    #[test]
    fn sender_binding_and_counts() {
        let h = "  hidden (email) OK in 1s";
        assert!(matches!(
            example(Healthchecks, "container", "healthchecks", h),
            Some(Report::Healthchecks { sent: 1, failed: 0 })
        ));
        assert!(example(Healthchecks, "container", "other", h).is_none());
        let Report::Grafana { last, .. } = example(
            Grafana,
            "container",
            "grafana",
            r#"logger=hidden err="email failure" tail=hidden"#,
        )
        .unwrap() else {
            panic!()
        };
        assert_eq!(last.unwrap().error, "email failure");
    }
}
