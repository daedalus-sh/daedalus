//! Single-query tabs share the same request and response checks.
use super::*;
#[derive(Clone, Copy)]
pub(super) enum Tab {
    Gateway,
    Downloads,
    Factorio,
    Postgres,
    Garage,
    Build,
    Logs,
    Probes,
    Photos,
    Books,
    Memory,
    Disks,
}
impl Tab {
    pub(super) async fn populate(self, data: &mut Value, path: PathBuf, time: Daily) -> Result<()> {
        let q = match self {
            Self::Gateway if data["configured"] == false && data.get("callerLinks").is_none() => {
                return Ok(())
            }
            Self::Gateway => Summary::gateway(time),
            Self::Downloads => Summary::downloads(time),
            Self::Factorio => Summary::factorio(time),
            Self::Postgres => Summary::postgres(time),
            Self::Garage => Summary::garage(time),
            Self::Build => Summary::build(time),
            Self::Logs => Summary::logs(time),
            Self::Probes => Summary::probes(time),
            Self::Photos => Summary::storage(time, daedalus_queries::StorageRoot::Photos),
            Self::Books => Summary::storage(time, daedalus_queries::StorageRoot::Books),
            Self::Memory => Summary::memory(time),
            Self::Disks => Summary::disks(time),
        };
        ensure!(
            data["metricsState"] == "pending"
                && match self {
                    Self::Gateway => gateway::pending(data),
                    Self::Downloads =>
                        data["vpn"].is_object()
                            && data["vpn"]["up"].is_null()
                            && data
                                .get("metricsJob")
                                .is_some_and(|v| v.is_null() || v.is_string())
                            && data
                                .get("vpnExit")
                                .is_some_and(|v| v.is_null() || v.is_object()),
                    Self::Factorio =>
                        data["live"].is_object() && data["live"]["containerUp"].is_null(),
                    Self::Garage => data["buckets"] == json!([]) && data["totals"].is_object(),
                    Self::Postgres => data["databases"] == json!([]) && data["totals"].is_object(),
                    Self::Build =>
                        data["hardware"].is_object()
                            && ["temps", "volts", "fans"]
                                .iter()
                                .all(|key| data[*key] == json!([])),
                    Self::Logs => data["ship"].is_object() && data["loki"].is_object(),
                    Self::Probes =>
                        data["worst"] == json!([])
                            && data["failing"] == json!([])
                            && data["slowest"] == json!([]),
                    Self::Photos | Self::Books => storage::pending(&data["disk"]),
                    Self::Memory =>
                        data["capped"] == json!([])
                            && data["topMemory"] == json!([])
                            && data["oomKilled"] == json!([]),
                    Self::Disks => data["io"] == json!([]) && data["disks"].is_array(),
                },
            "unexpected instant metrics input"
        );
        let job = if matches!(self, Self::Downloads) {
            // The exit `media.downloaders.vpn` joined on (`inputs/exits.rs`)
            // is private like the liveness key: both leave here.
            data.as_object_mut().and_then(|d| d.remove("vpnExit"));
            let job = data
                .as_object_mut()
                .and_then(|d| d.remove("metricsJob"))
                .context("missing download owner")?;
            if job.is_null() {
                data["metricsState"] = json!("disabled");
                data["metricsAsOf"] = json!(time.as_of());
                return Ok(());
            }
            Some(job)
        } else {
            None
        };
        let (state, p) = optional(Some(path), |socket| read_summary(socket, q))
            .await
            .expect("selected");
        data["metricsState"] = json!(state);
        data["metricsAsOf"] = json!(time.as_of());
        match self {
            Self::Gateway => gateway::populate(data, &p)?,
            Self::Downloads => {
                let job = job
                    .as_ref()
                    .and_then(Value::as_str)
                    .context("invalid download owner")?;
                data["vpn"]["up"] = json!(p
                    .bars("vpn")
                    .iter()
                    .find(|(name, _)| *name == job)
                    .map(|(_, v)| *v == 1.));
            }
            Self::Factorio => {
                data["live"]["containerUp"] = json!(p.scalar("factorioUp").map(|v| v >= 1.));
            }
            Self::Postgres => database::postgres(data, &p),
            Self::Build => hardware::populate(data, &p),
            Self::Logs => monitoring::logs(data, &p),
            Self::Probes => monitoring::probes(data, &p),
            Self::Photos | Self::Books => storage::capacity(&mut data["disk"], &p),
            Self::Memory => system::memory(data, &p),
            Self::Disks => system::disks(data, &p)?,
            Self::Garage => database::garage(data, &p, time)?,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn download_status_never_discloses_its_selector_or_invents_an_owner() {
        for job in [Value::Null, json!("declared")] {
            let mut data = json!({"metricsState":"pending","metricsJob":job,"vpnExit":{"container":"gluetun","portForwarding":true},"vpn":{"up":null,"country":"fixture","port":1234}});
            Tab::Downloads
                .populate(
                    &mut data,
                    "disabled".into(),
                    Daily::now(1800000000).unwrap(),
                )
                .await
                .unwrap();
            assert!(data.get("metricsJob").is_none());
            assert!(data.get("vpnExit").is_none());
            assert_eq!(data["metricsState"], "disabled");
            assert_eq!(
                data["vpn"],
                json!({"up":null,"country":"fixture","port":1234})
            );
        }
    }
}
