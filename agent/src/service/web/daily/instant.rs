//! Single-query tabs share the same request and response checks.
use super::*;
#[derive(Clone, Copy)]
pub(super) enum Tab {
    Postgres,
    Garage,
    Build,
    Logs,
    Probes,
    Memory,
    Disks,
}
impl Tab {
    pub(super) async fn populate(self, data: &mut Value, path: PathBuf, time: Daily) -> Result<()> {
        let q = match self {
            Self::Postgres => Summary::postgres(time),
            Self::Garage => Summary::garage(time),
            Self::Build => Summary::build(time),
            Self::Logs => Summary::logs(time),
            Self::Probes => Summary::probes(time),
            Self::Memory => Summary::memory(time),
            Self::Disks => Summary::disks(time),
        };
        ensure!(
            data["metricsState"] == "pending"
                && match self {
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
                    Self::Memory =>
                        data["capped"] == json!([])
                            && data["topMemory"] == json!([])
                            && data["oomKilled"] == json!([]),
                    Self::Disks => data["io"] == json!([]) && data["disks"].is_array(),
                },
            "unexpected instant metrics input"
        );
        let (state, p) = optional(Some(path), |socket| read_summary(socket, q))
            .await
            .expect("selected");
        data["metricsState"] = json!(state);
        data["metricsAsOf"] = json!(time.as_of());
        match self {
            Self::Postgres => database::postgres(data, &p),
            Self::Build => hardware::populate(data, &p),
            Self::Logs => monitoring::logs(data, &p),
            Self::Probes => monitoring::probes(data, &p),
            Self::Memory => system::memory(data, &p),
            Self::Disks => system::disks(data, &p)?,
            Self::Garage => database::garage(data, &p, time)?,
        }
        Ok(())
    }
}
