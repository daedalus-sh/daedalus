//! Paired instant and range reads. Only the authorized tab's declared rows
//! can appear in a reply. Exporter jobs never become client query inputs.
use super::*;
use daedalus_queries::history::Chart;

#[derive(Clone, Copy)]
pub(super) enum Tab {
    Matrix,
    Hermes,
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
            Self::Hermes => {
                ensure!(
                    resources::pending(data)
                        && data["containerUp"].is_null()
                        && data["healthy"].is_null()
                        && data["gateway"].is_object(),
                    "unexpected agent metrics"
                );
                (Summary::hermes(time), Chart::Hermes)
            }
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
        let caller = if matches!(self, Self::Hermes) {
            let keys: Vec<String> = serde_json::from_value(
                data.as_object_mut()
                    .context("agent")?
                    .remove("callerKeys")
                    .context("missing caller keys")?,
            )?;
            let row = &data["gateway"]["caller"];
            ensure!(
                if row.is_null() {
                    keys.is_empty()
                } else {
                    row["name"] == "hermes-agent"
                        && row["latencyMs"].is_null()
                        && data["gateway"]["configured"] == true
                },
                "unexpected agent caller"
            );
            Some(keys)
        } else {
            None
        };
        let caller_path = caller
            .as_ref()
            .filter(|keys| !keys.is_empty())
            .map(|_| path.clone());
        let (now, (history_state, lines), latency) = tokio::join!(
            optional(Some(path.clone()), |socket| read_summary(socket, summary)),
            history::chart(&path, time, chart),
            optional(caller_path, |socket| read_summary(
                socket,
                Summary::caller(time)
            ))
        );
        let (state, p) = now.expect("selected");
        data["metricsState"] = json!({"current":state,"history":history_state});
        data["metricsAsOf"] = json!(time.as_of());
        match self {
            Self::Hermes => {
                data["containerUp"] = json!(p.scalar("containerUp").map(|v| v >= 1.));
                data["healthy"] = json!(p.scalar("healthy").map(|v| v == 1.));
                data["resources"] = resources::gauges("hermes", &p, &lines);
                if let Some((state, projection)) = latency {
                    data["metricsState"]["latency"] = json!(state);
                    gateway::populate_callers(
                        std::slice::from_mut(&mut data["gateway"]["caller"]),
                        vec![caller.context("agent key")?],
                        &projection,
                    )?;
                }
                Ok(())
            }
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

#[cfg(test)]
mod hermes_tests {
    use super::*;
    #[tokio::test]
    async fn disabled_reader_consumes_join_and_rejects_crossed_identity() {
        let t = Daily::now(1800000000).unwrap();
        let mut data = json!({"gap":null,"metricsState":"pending","callerKeys":["a".repeat(64)],
        "containerUp":null,"healthy":null,
        "resources":resources::gauges("hermes",&Projection::default(),&Default::default()),
        "gateway":{"configured":true,"caller":{"name":"other","latencyMs":null}}});
        assert!(Tab::Hermes
            .populate(&mut data.clone(), "disabled".into(), t)
            .await
            .is_err());
        data["gateway"]["caller"]["name"] = json!("hermes-agent");
        Tab::Hermes
            .populate(&mut data, "disabled".into(), t)
            .await
            .unwrap();
        assert!(data.get("callerKeys").is_none());
        assert_eq!(data["metricsState"]["latency"], "disabled");
        assert!(data["gateway"]["caller"]["latencyMs"].is_null());
        assert!(data["healthy"].is_null());
        let q = Summary::hermes(t);
        assert_eq!(
            Summary::decode(q.encode(), t.as_of())
                .unwrap()
                .path(|_| None),
            q.path(|_| None)
        );
        assert!(q.path(|_| None).unwrap().contains("hermes%2Dagent"));
        assert!(Summary::caller(t)
            .reply(br#"[{"field":"inFlight","value":1}]"#)
            .is_none());
    }
}
