//! Evidence for the version readers. A startup line describes the last
//! observed build. It never proves which image or process is running now.
use crate::{scope::Name, Daily};
use serde::Serialize;

const MONTH: u64 = 30 * 86400;
#[derive(Clone, Copy)]
pub enum Component {
    Zot,
    Garage,
    Gluetun(Name),
    Searxng,
}
#[derive(Debug, PartialEq, Serialize)]
pub struct Observation {
    pub version: Option<String>,
    pub revision: Option<String>,
    pub at_ms: u64,
}
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", tag = "state", content = "evidence")]
pub enum Reading {
    Observed(Observation),
    Missing,
    Invalid,
    Unavailable,
}

fn revision(s: &str) -> Option<String> {
    ((7..=40).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()))
    .then(|| s.to_owned())
}
fn triple(s: &str) -> bool {
    s.len() <= 32
        && s.split('.').count() == 3
        && s.split('.')
            .all(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit()))
}
impl Component {
    pub fn name(self) -> &'static str {
        match self {
            Self::Zot => "zot",
            Self::Garage => "garage",
            Self::Gluetun(_) => "gluetun",
            Self::Searxng => "searxng",
        }
    }
    pub fn address(self) -> &'static str {
        match self {
            Self::Zot | Self::Garage => "prometheus:9090",
            _ => "loki:3100",
        }
    }
    pub fn path(self, time: Daily) -> Option<String> {
        let t = time.as_of();
        let expr = match self {
            Self::Zot => "zot_info",
            Self::Garage => r#"garage_build_info{job="garage"}"#,
            Self::Gluetun(name) => {
                &format!(r#"{{container="{}"}} |= "Running version""#, name.label())
            }
            Self::Searxng => r#"{container="searxng"} |~ "^SearXNG [0-9]""#,
        };
        let query = crate::encode(expr);
        if matches!(self, Self::Zot | Self::Garage) {
            return Some(format!("/api/v1/query?query={query}&time={t}"));
        }
        Some(format!("/loki/api/v1/query_range?query={query}&start={}000000000&end={t}000000000&limit=1&direction=backward",t.checked_sub(MONTH)?))
    }
    pub fn read(self, time: Daily, body: Option<&[u8]>) -> Reading {
        let Some(body) = body else {
            return Reading::Unavailable;
        };
        self.checked(time.as_of(), body).unwrap_or(Reading::Invalid)
    }
    fn checked(self, t: u64, body: &[u8]) -> Option<Reading> {
        let evidence = match self {
            Self::Zot | Self::Garage => {
                let Some(row) = crate::prom::rows(body, "vector", 1, crate::loki::BODY)?.pop()
                else {
                    return Some(Reading::Missing);
                };
                let (at, value) = row.value?;
                if at != t || row.values.is_some() {
                    return None;
                }
                crate::prom::number(&value)??;
                let labels = row.metric;
                if matches!(self, Self::Zot) {
                    if labels.get("__name__")? != "zot_info" {
                        return None;
                    }
                    // The version label is the metadata schema. Only commit describes Zot.
                    let (version, sha) = labels.get("commit")?.split_once('-')?;
                    if !triple(version.strip_prefix('v')?) {
                        return None;
                    }
                    Observation {
                        version: Some(version.to_owned()),
                        revision: Some(revision(sha)?),
                        at_ms: t * 1000,
                    }
                } else {
                    if labels.get("__name__")? != "garage_build_info"
                        || labels.get("job")? != "garage"
                    {
                        return None;
                    }
                    let label = labels.get("version")?;
                    let version = label.strip_prefix('v').unwrap_or(label);
                    if !triple(version) {
                        return None;
                    }
                    Observation {
                        version: Some(version.to_owned()),
                        revision: None,
                        at_ms: t * 1000,
                    }
                }
            }
            Self::Gluetun(_) | Self::Searxng => {
                let container = match &self {
                    Self::Gluetun(n) => n.label(),
                    _ => "searxng",
                };
                let mut rows =
                    crate::loki::entries(body, t, ("container", container), MONTH, 1, |line| {
                        if matches!(self, Self::Gluetun(_)) {
                            let rest = line.split_once("Running version ")?.1;
                            let sha = rest.split_once("(commit ")?.1.split_once(')')?.0;
                            Some((None, revision(sha)?))
                        } else {
                            let version =
                                line.strip_prefix("SearXNG ")?.split_whitespace().next()?;
                            let (date, sha) = version.split_once('-')?;
                            if !triple(date) {
                                return None;
                            }
                            Some((Some(version.to_owned()), revision(sha)?))
                        }
                    })?;
                let Some((at_ms, (version, sha))) = rows.pop() else {
                    return Some(Reading::Missing);
                };
                Observation {
                    version,
                    revision: Some(sha),
                    at_ms,
                }
            }
        };
        Some(Reading::Observed(evidence))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const T: u64 = 1_800_000_000;
    fn read(c: Component, kind: &str, rows: serde_json::Value) -> Reading {
        c.read(
            Daily::now(T).unwrap(),
            Some(
                &serde_json::to_vec(
                    &json!({"status":"success","data":{"resultType":kind,"result":rows}}),
                )
                .unwrap(),
            ),
        )
    }
    #[test]
    fn zot_schema_is_not_the_software_version() {
        let mut row = json!({"metric":{"__name__":"zot_info","version":"999","commit":"v2.3.1-01234abc"},"value":[T,"0"]});
        assert_eq!(
            read(Component::Zot, "vector", json!([row])),
            Reading::Observed(Observation {
                version: Some("v2.3.1".into()),
                revision: Some("01234abc".into()),
                at_ms: T * 1000
            })
        );
        assert_eq!(
            read(Component::Zot, "vector", json!([row, row])),
            Reading::Invalid
        );
        row["metric"]["commit"] = json!("latest");
        assert_eq!(
            read(Component::Zot, "vector", json!([row])),
            Reading::Invalid
        );
        row["metric"] = json!({"__name__":"garage_build_info","version":"v1.2.3","job":"garage"});
        assert_eq!(
            read(Component::Garage, "vector", json!([row])),
            Reading::Observed(Observation {
                version: Some("1.2.3".into()),
                revision: None,
                at_ms: T * 1000
            })
        );
        row["value"][0] = json!(T - 1);
        assert_eq!(
            read(Component::Garage, "vector", json!([row])),
            Reading::Invalid
        );
    }
    #[test]
    fn only_the_bound_container_can_supply_a_revision() {
        let c = Component::Gluetun(Name::parse("vpn").unwrap());
        let banner = |container: &str, text: &str| json!([{"stream":{"container":container},"values":[["1799999999000000000",text]]}]);
        let line = "INFO Running version latest built on 2026-01-01 (commit abc1234) on Linux";
        assert_eq!(
            read(c, "streams", banner("vpn", line)),
            Reading::Observed(Observation {
                version: None,
                revision: Some("abc1234".into()),
                at_ms: (T - 1) * 1000
            })
        );
        assert_eq!(read(c, "streams", banner("other", line)), Reading::Invalid);
        assert_eq!(read(c, "streams", json!([])), Reading::Missing);
        assert_eq!(c.read(Daily::now(T).unwrap(), None), Reading::Unavailable);
        assert_eq!(
            read(
                Component::Searxng,
                "streams",
                banner("searxng", "SearXNG 2026.7.1-1234abc")
            ),
            Reading::Observed(Observation {
                version: Some("2026.7.1-1234abc".into()),
                revision: Some("1234abc".into()),
                at_ms: (T - 1) * 1000
            })
        );
        assert_eq!(
            read(
                Component::Searxng,
                "streams",
                banner("searxng", "SearXNG 2026.7.1-1234abc/other")
            ),
            Reading::Invalid
        );
    }
}
