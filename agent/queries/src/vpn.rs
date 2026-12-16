//! An app requests only its own declared tunnel. The job comes from the
//! applied tenant map, never a browser selector or a guessed container name.
use super::{scope::Name, Daily};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const CURRENT: &[u8; 8] = b"APP:VPN\n";
const HISTORY: &[u8; 8] = b"APP:VPH\n";
pub const LIMIT: usize = 8192;
#[derive(Clone, Copy)]
pub struct Query {
    app: Name,
    time: Daily,
    history: bool,
}
#[derive(Deserialize)]
struct Owner {
    job: String,
    tenants: Vec<String>,
}
#[derive(Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct View {
    up: Option<bool>,
    ip: Option<std::net::IpAddr>,
    city: Option<String>,
    country: Option<String>,
    forwarded_port: Option<std::num::NonZeroU16>,
    uptime24h: Option<f64>,
    pub history: Vec<Option<u8>>,
}
impl Query {
    pub fn new(app: Name, time: Daily, history: bool) -> Self {
        Self { app, time, history }
    }
    pub fn header(self) -> [u8; 16] {
        super::frame(
            if self.history { HISTORY } else { CURRENT },
            self.time.as_of(),
        )
    }
    pub fn decode(header: [u8; 16], now: u64, app: Name) -> Option<Self> {
        let history = &header[..8] == HISTORY;
        Some(Self::new(
            app,
            Daily(super::decode(
                if history { HISTORY } else { CURRENT },
                header,
                now,
            )?),
            history,
        ))
    }
    pub fn bind(self, owners: &str) -> Option<Bound> {
        let owners: Vec<Owner> = serde_json::from_str(owners).ok()?;
        let tenant = format!("app-{}", self.app.label());
        let mut matches = owners
            .iter()
            .filter(|owner| owner.tenants.contains(&tenant));
        let job = &matches.next()?.job;
        if matches.next().is_some()
            || job.is_empty()
            || job.len() > 256
            || job.chars().any(char::is_control)
            || owners.iter().filter(|o| o.job == *job).count() != 1
        {
            return None;
        }
        Some(Bound {
            query: self,
            job: job.clone(),
        })
    }
    pub fn reply(self, bytes: &[u8]) -> Option<View> {
        if bytes.len() > LIMIT {
            return None;
        }
        let mut view: View = serde_json::from_slice(bytes).ok()?;
        if self.history {
            let points = std::mem::take(&mut view.history);
            if view != View::default()
                || points.len() > 289
                || points.iter().flatten().any(|n| *n > 1)
            {
                return None;
            }
            view.history = points;
        } else if !view.history.is_empty()
            || view.uptime24h.is_some_and(|v| !(0.0..=100.).contains(&v))
            || [&view.city, &view.country]
                .into_iter()
                .flatten()
                .any(|v| v.len() > 128 || v.chars().any(char::is_control))
        {
            return None;
        }
        Some(view)
    }
}
pub struct Bound {
    query: Query,
    job: String,
}
impl Bound {
    pub fn path(&self) -> Option<String> {
        let selector = format!("{{job={}}}", serde_json::to_string(&self.job).ok()?);
        let status = format!("gluetun_vpn_status{selector}");
        let info = format!("gluetun_vpn_infos{selector}");
        let port = format!("gluetun_forwarded_ports{selector}");
        let uptime = format!("100 * avg_over_time({status}[24h])");
        let mut group = vec![("up", status.as_str())];
        if !self.query.history {
            group.extend([
                ("info", info.as_str()),
                ("port", port.as_str()),
                ("uptime", uptime.as_str()),
            ]);
        }
        let query = super::encoded_group(&group, None, None, |_| None)?;
        let end = self.query.time.as_of();
        Some(if self.query.history {
            format!(
                "/api/v1/query_range?query={query}&start={}&end={end}&step=300",
                end - 86400
            )
        } else {
            format!("/api/v1/query?query={query}&time={end}")
        })
    }
}
impl Bound {
    pub fn project(&self, body: &[u8]) -> Option<Vec<u8>> {
        if body.len() > super::summary::MAX_RESPONSE {
            return None;
        }
        let raw: super::prom::Response = serde_json::from_slice(body).ok()?;
        let expected = if self.query.history {
            "matrix"
        } else {
            "vector"
        };
        if raw.status != "success" || !raw.warnings.is_empty() || raw.data.kind != expected {
            return None;
        }
        let mut view = View::default();
        let mut seen = BTreeSet::new();
        let end = self.query.time.as_of();
        for series in raw.data.result {
            let m = series.metric;
            if m.get("job")? != &self.job {
                return None;
            }
            let field = m.get("projection")?;
            if !seen.insert(field.clone()) {
                return None;
            }
            if self.query.history {
                if field != "up" {
                    return None;
                }
                let mut prev = end - 86401;
                for (at, text) in series.values? {
                    if at <= prev || at > end || !(end - at).is_multiple_of(300) {
                        return None;
                    }
                    view.history.push(flag(&text)?.map(u8::from));
                    prev = at;
                }
            } else {
                let (at, text) = series.value?;
                if at != end {
                    return None;
                }
                match field.as_str() {
                    "up" => view.up = flag(&text)?,
                    "uptime" => view.uptime24h = super::prom::number(&text)?,
                    "info" => {
                        view.ip = m
                            .get("ip")
                            .filter(|v| !v.is_empty())
                            .map(|v| v.parse())
                            .transpose()
                            .ok()?;
                        view.city = m.get("city").cloned();
                        view.country = m.get("country").cloned();
                    }
                    "port" => view.forwarded_port = Some(m.get("port")?.parse().ok()?),
                    _ => return None,
                }
            }
        }
        let bytes = serde_json::to_vec(&view).ok()?;
        self.query.reply(&bytes)?;
        Some(bytes)
    }
}
fn flag(text: &str) -> Option<Option<bool>> {
    match super::prom::number(text)? {
        Some(0.) => Some(Some(false)),
        Some(1.) => Some(Some(true)),
        None => Some(None),
        _ => None,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crossing_or_invalid_history_fails_closed() {
        let app = Name::parse("demo").unwrap();
        let t = Daily::now(1800000000).unwrap();
        let query = Query::new(app, t, true);
        let source = query
            .bind(r#"[{"job":"exit","tenants":["app-demo"]}]"#)
            .unwrap();
        let sample = r#"{"status":"success","data":{"resultType":"matrix","result":[{"metric":{"projection":"up","job":"exit"},"values":[[1799999700,"0"],[1800000000,"1"]]}]}}"#;
        let bytes = source.project(sample.as_bytes()).unwrap();
        assert_eq!(query.reply(&bytes).unwrap().history, vec![Some(0), Some(1)]);
        assert!(Query::new(app, t, false).reply(&bytes).is_none());
        assert!(source
            .project(sample.replace("9700", "9701").as_bytes())
            .is_none());
        assert!(source
            .project(sample.replace("\"1\"", "\"2\"").as_bytes())
            .is_none());
        assert!(Query::decode(query.header(), 1800000031, app).is_none());
    }
    #[test]
    fn requires_one_applied_tenant_and_a_unique_scrape_job() {
        let query = Query::new(
            Name::parse("demo").unwrap(),
            Daily::now(1800000000).unwrap(),
            false,
        );
        let owner = r#"{"job":"provider_eu","tenants":["app-demo"]}"#;
        for invalid in [
            "[]".to_owned(),
            format!("[{owner},{owner}]"),
            format!("[{owner},{}]", owner.replace("demo", "other")),
        ] {
            assert!(query.bind(&invalid).is_none());
        }
        let source = query.bind(&format!("[{owner}]")).unwrap();
        assert!(source.path().unwrap().contains("provider_eu"));
        let sample = r#"{"status":"success","data":{"resultType":"vector","result":[{"metric":{"projection":"up","job":"provider_eu"},"value":[1800000000,"1"]}]}}"#;
        assert!(source
            .project(sample.replace("provider_eu", "other").as_bytes())
            .is_none());
        assert_eq!(
            query
                .reply(&source.project(sample.as_bytes()).unwrap())
                .unwrap()
                .up,
            Some(true)
        );
    }
}
