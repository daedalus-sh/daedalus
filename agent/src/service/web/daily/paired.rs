//! Paired instant and range reads. Only the authorized tab's declared rows
//! can appear in a reply. Exporter jobs never become client query inputs.
use super::*;
use daedalus_queries::history::Chart;

#[derive(Clone, Copy)]
pub(super) enum Tab {
    Matrix,
    Proton,
    Metrics,
    Host,
    Inbound,
    Outbound,
    Intercept,
}

impl Tab {
    pub(super) fn select(inputs: &Inputs, input: &Value) -> Option<(Self, PathBuf)> {
        [
            (Self::Matrix, &inputs.matrix),
            (Self::Proton, &inputs.proton),
            (Self::Metrics, &inputs.metrics),
            (Self::Host, &inputs.host),
            (Self::Inbound, &inputs.inbound),
            (Self::Outbound, &inputs.outbound),
            (Self::Intercept, &inputs.intercept),
        ]
        .into_iter()
        .find_map(|(tab, path)| {
            let path = path.as_ref()?;
            (input == &json!({"module":tab.module(),"tab":tab.id()})).then(|| (tab, path.clone()))
        })
    }
    pub(super) fn module(self) -> &'static str {
        match self {
            Self::Metrics => "monitoring",
            Self::Matrix | Self::Proton => "communications",
            Self::Host => "system",
            Self::Inbound | Self::Outbound | Self::Intercept => "network",
        }
    }
    fn id(self) -> &'static str {
        match self {
            Self::Matrix => "matrix",
            Self::Proton => "proton",
            Self::Metrics => "metrics",
            Self::Host => "host",
            Self::Inbound => "wireguard",
            Self::Outbound => "outbound",
            Self::Intercept => "intercept",
        }
    }
    pub(super) fn prefix(self) -> &'static str {
        match self {
            Self::Matrix => "matrix-",
            Self::Proton => "proton-",
            Self::Metrics => "monitor-metrics-",
            Self::Host => "host-",
            Self::Inbound => "inbound-",
            Self::Outbound => "outbound-",
            Self::Intercept => "intercept-",
        }
    }
    pub(super) async fn populate(self, data: &mut Value, path: PathBuf, time: Daily) -> Result<()> {
        ensure!(
            data["tab"] == self.id() && data["metricsState"] == "pending",
            "unexpected metrics tab"
        );
        let (summary, chart) = match self {
            Self::Matrix => {
                ensure!(
                    resources::MATRIX
                        .iter()
                        .all(|key| resources::pending(&data[*key])),
                    "unexpected matrix metrics"
                );
                (Summary::matrix(time), Chart::Matrix)
            }
            Self::Proton => {
                ensure!(resources::pending(data), "unexpected proton metrics");
                (Summary::proton(time), Chart::Proton)
            }
            Self::Metrics => {
                ensure!(
                    data["seriesTrend"] == json!([])
                        && data["slowestScrapes"] == json!([])
                        && data["down"].is_array(),
                    "unexpected monitoring metrics"
                );
                (Summary::metrics(time), Chart::Metrics)
            }
            Self::Host => {
                ensure!(
                    data["cpuSpark"] == json!([])
                        && data["temps"] == json!([])
                        && data["controller"].is_object(),
                    "unexpected host metrics"
                );
                (Summary::host(time), Chart::Host)
            }
            Self::Inbound => {
                inbound::validate(data)?;
                (Summary::inbound(time), Chart::Inbound)
            }
            Self::Outbound => {
                let tunnels = data["tunnels"].as_array().context("missing tunnels")?;
                ensure!(
                    tunnels.len() <= 128
                        && tunnels.iter().all(|row| row["daily"] == json!([])
                            && row["up"].is_null()
                            && row["uptime7d"].is_null()),
                    "unexpected tunnel metrics"
                );
                if tunnels.is_empty() {
                    data.as_object_mut()
                        .context("invalid outbound tab")?
                        .remove("metricsState");
                    return Ok(());
                }
                (Summary::outbound(time), Chart::Outbound)
            }
            Self::Intercept => {
                ensure!(
                    data["hourly"] == json!([]) && data["day"].is_object(),
                    "unexpected intercept metrics"
                );
                (Summary::intercept(time), Chart::Intercept)
            }
        };
        let (now, (history_state, lines)) = tokio::join!(
            optional(Some(path.clone()), |socket| read_summary(socket, summary)),
            history::chart(&path, time, chart)
        );
        let (state, p) = now.expect("selected");
        data["metricsState"] = json!({"current":state,"history":history_state});
        data["metricsAsOf"] = json!(time.as_of());
        match self {
            Self::Matrix => {
                for key in resources::MATRIX {
                    data[key]["resources"] = resources::gauges(key, &p, &lines);
                }
                Ok(())
            }
            Self::Proton => {
                data["resources"] = resources::gauges("proton", &p, &lines);
                Ok(())
            }
            Self::Metrics => monitoring::metrics(data, time, &p, lines),
            Self::Host => system::host(data, &p, lines),
            Self::Inbound => inbound::project(data, time, p, lines),
            Self::Outbound => network::outbound(data, time, &p, &lines),
            Self::Intercept => network::intercept(data, time, &p, &lines),
        }
    }
}
