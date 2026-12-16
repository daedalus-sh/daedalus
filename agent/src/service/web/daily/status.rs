//! The bridge supplies manifest facts after the usual operation checks.
//! Only the resulting dots and badges leave the controller.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(super) enum Target {
    Rail,
    Tabs(String),
}
impl Target {
    pub(super) fn select(msg: &Envelope) -> Option<Self> {
        match msg.id.as_str() {
            "shell.rail_badges" if msg.input.is_null() => Some(Self::Rail),
            "tab_status.tab_status" if msg.input.as_object()?.len() == 1 => {
                Some(Self::Tabs(msg.input["module"].as_str()?.to_owned()))
            }
            _ => None,
        }
    }
    pub(super) fn prefix(&self) -> &'static str {
        match self {
            Self::Rail => "rail-",
            Self::Tabs(_) => "dots-",
        }
    }
    pub(super) async fn populate(self, value: Value, path: PathBuf, time: Daily) -> Result<Value> {
        let facts: Facts = serde_json::from_value(value)?;
        ensure!(facts.kind == self.prefix(), "unexpected status response");
        if let Self::Tabs(id) = &self {
            ensure!(
                facts.modules.len() == 1 && facts.modules[0].id == *id && facts.produced.is_empty(),
                "unrelated tab status"
            );
        }
        let (_, rows) = optional(Some(path), |socket| {
            read_summary(socket, Summary::status(time))
        })
        .await
        .context("missing status input")?;
        Ok(self.render(facts, &rows))
    }
    fn render(&self, facts: Facts, rows: &Projection) -> Value {
        let mut badges = facts.produced;
        let checks = Checks::new(rows, &facts.vpn);
        for module in facts.modules {
            if matches!(self, Self::Tabs(_)) {
                return Value::Object(
                    module
                        .tabs
                        .iter()
                        .map(|t| (t.id.clone(), json!(checks.dot(t))))
                        .collect(),
                );
            }
            let mut count = 0;
            let mut down = Vec::new();
            for t in module.tabs.iter().filter(|t| !t.off) {
                if let Some(ok) = checks.dot(t) {
                    count += 1;
                    if !ok {
                        down.push(t.label.as_str())
                    }
                }
            }
            if count == 0 {
                continue;
            }
            let badge = if down.is_empty() {
                Badge {
                    tone: Tone::Ok,
                    label: if count == 1 {
                        "Answering".into()
                    } else {
                        format!("All {count} answering")
                    },
                }
            } else {
                Badge {
                    tone: Tone::Bad,
                    label: format!("Not answering: {}", down.join(", ")),
                }
            };
            let merged = badge.merge(badges.remove(&module.id));
            badges.insert(module.id, merged);
        }
        json!(badges)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Facts {
    kind: String,
    modules: Vec<Module>,
    vpn: Vec<Tunnel>,
    produced: BTreeMap<String, Badge>,
}
#[derive(Deserialize)]
struct Module {
    id: String,
    tabs: Vec<Tab>,
}
#[derive(Deserialize)]
struct Tab {
    id: String,
    label: String,
    off: bool,
    health: Option<String>,
    probes: Vec<String>,
}
#[derive(Deserialize)]
struct Tunnel {
    job: String,
    container: String,
    exporter: String,
}
#[derive(Deserialize, Serialize, PartialOrd, Ord, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Tone {
    Ok,
    Warn,
    Bad,
}
#[derive(Deserialize, Serialize)]
struct Badge {
    tone: Tone,
    label: String,
}
impl Badge {
    fn merge(mut self, other: Option<Self>) -> Self {
        let Some(other) = other else { return self };
        if other.tone > self.tone {
            return other;
        }
        if other.tone != Tone::Ok {
            self.label.push_str(" · ");
            self.label.push_str(&other.label)
        }
        self
    }
}

type Dot = Option<bool>;
// Require all expected identities. Unrelated or duplicate jobs cannot
// stand in for a missing one.
fn all(values: impl IntoIterator<Item = Dot>) -> Dot {
    let mut it = values.into_iter();
    let first = it.next()??;
    it.try_fold(first, |a, b| b.map(|present| a && present))
}
struct Checks<'a> {
    probes: BTreeMap<&'a str, bool>,
    vpn: Dot,
    intercept: Dot,
    uplink: Dot,
    logs: Dot,
    game: Dot,
}
impl<'a> Checks<'a> {
    fn new(rows: &'a Projection, tunnels: &[Tunnel]) -> Self {
        let column = |key| {
            rows.bars(key)
                .into_iter()
                .map(|(k, v)| (k, v == 1.))
                .collect::<BTreeMap<_, _>>()
        };
        let live = column("live");
        let jobs = column("vpn");
        let pair = |key, a: &str, b: &str| {
            let map = column(key);
            all([map.get(a).copied(), map.get(b).copied()])
        };
        Self {
            probes: column("probe"),
            vpn: all(tunnels.iter().flat_map(|t| {
                [
                    jobs.get(t.job.as_str()).copied(),
                    live.get(t.container.as_str()).copied(),
                    live.get(t.exporter.as_str()).copied(),
                ]
            })),
            intercept: all([
                rows.scalar("interceptScrape").map(|v| v == 1.),
                live.get("intercept").copied(),
            ]),
            uplink: pair("hopUp", "gateway", "internet"),
            logs: pair("pipeline", "loki", "alloy"),
            game: rows
                .scalar("gamePing")
                .filter(|_| rows.scalar("gameScrape") == Some(1.))
                .map(|v| v >= 1.),
        }
    }
    fn dot(&self, tab: &Tab) -> Dot {
        match tab.health.as_deref() {
            Some("vpn-egress") => self.vpn,
            Some("intercept") => self.intercept,
            Some("uplink") => self.uplink,
            Some("log-pipeline") => self.logs,
            Some("minecraft-ping") => self.game,
            None => all(tab
                .probes
                .iter()
                .map(|p| self.probes.get(p.as_str()).copied())),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn observations(data: Value) -> Projection {
        Summary::status(Daily::now(1800000000).unwrap())
            .reply(&serde_json::to_vec(&data).unwrap())
            .unwrap()
    }
    #[test]
    fn missing_members_are_unknown_even_with_other_healthy_jobs() {
        let rows = observations(json!([
          {"field":"vpn","label":"other","value":1},
          {"field":"live","label":"a","value":1},
          {"field":"live","label":"b","value":1},
          {"field":"pipeline","label":"loki","value":1},
          {"field":"interceptScrape","label":null,"value":1},
          {"field":"gamePing","label":null,"value":1},
          {"field":"hopUp","label":"internet","value":1}
        ]));
        let c = Checks::new(
            &rows,
            &[Tunnel {
                job: "wanted".into(),
                container: "a".into(),
                exporter: "b".into(),
            }],
        );
        assert_eq!([c.vpn, c.logs, c.intercept, c.game, c.uplink], [None; 5]);
        assert_eq!(all([Some(false), None]), None);
    }
    #[test]
    fn tab_dots_keep_unknowns_and_rail_ignores_off_and_merges_warnings() {
        let rows = observations(json!([{"field":"probe","label":"x","value":0}]));
        let facts = || {
            serde_json::from_value(json!({"kind":"rail-","vpn":[],"produced":{"ai":{"tone":"warn","label":"Offline"}},"modules":[{"id":"ai","tabs":[
            {"id":"first","label":"One","probes":["x"],"off":false},
            {"id":"second","label":"Two","probes":["x"],"off":true},
            {"id":"third","label":"Three","probes":["x","y"],"off":false}
        ]}]})).unwrap()
        };
        assert_eq!(
            Target::Rail.render(facts(), &rows),
            json!({"ai":{"tone":"bad","label":"Not answering: One · Offline"}})
        );
        assert_eq!(
            Target::Tabs("ai".into()).render(facts(), &rows),
            json!({"first":false,"second":false,"third":null})
        );
        assert_eq!(
            Target::Rail.render(facts(), &Projection::default()),
            json!({"ai":{"tone":"warn","label":"Offline"}})
        );
    }
}
