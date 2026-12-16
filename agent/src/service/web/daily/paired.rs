//! Paired instant and range reads. Only the authorized tab's declared rows
//! can appear in a reply. Exporter jobs never become client query inputs.
use super::*;
use daedalus_queries::history::Chart;

#[derive(Clone, Copy)]
pub(super) enum Tab {
    Matrix,
    Proton,
    Metrics,
    Minecraft,
    Tv,
    Host,
    Inbound,
    Outbound,
    Intercept,
}

impl Tab {
    pub(super) async fn populate(self, data: &mut Value, path: PathBuf, time: Daily) -> Result<()> {
        ensure!(data["metricsState"] == "pending", "unexpected metrics tab");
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
            Self::Minecraft => {
                let game = &data["minecraft"];
                ensure!(
                    game["online"] == json!([])
                        && ["healthy", "players", "maxPlayers", "ping", "reported"]
                            .iter()
                            .all(|key| game[*key].is_null()),
                    "unexpected game data"
                );
                (Summary::minecraft(time), Chart::Players)
            }
            Self::Tv => {
                ensure!(
                    storage::pending(&data["library"]) && data["library"]["growth"] == json!([]),
                    "unexpected storage data"
                );
                (
                    Summary::storage(time, daedalus_queries::StorageRoot::Tv),
                    Chart::Library,
                )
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
            Self::Minecraft => {
                let game = &mut data["minecraft"];
                game["healthy"] = json!(p.scalar("healthy").map(|v| v >= 1.));
                for key in ["players", "maxPlayers", "ping"] {
                    game[key] = json!(p.scalar(key));
                }
                // Different responders do not establish one running version.
                let versions = p.bars("reported");
                game["reported"] = json!(match versions.as_slice() {
                    [(v, _)] => Some(*v),
                    _ => None,
                });
                game["online"] = json!(lines.get("online").cloned().unwrap_or_default());
                Ok(())
            }
            Self::Tv => {
                storage::capacity(&mut data["library"], &p);
                data["library"]["growth"] = json!(lines.get("growth").cloned().unwrap_or_default());
                Ok(())
            }
            Self::Host => system::host(data, &p, lines),
            Self::Inbound => inbound::project(data, time, p, lines),
            Self::Outbound => network::outbound(data, time, &p, &lines),
            Self::Intercept => network::intercept(data, time, &p, &lines),
        }
    }
}
