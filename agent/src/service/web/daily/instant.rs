//! Single-query tabs share the same request and response checks.
use super::*;
#[derive(Clone, Copy)]
pub(super) enum Tab {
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
        let (state, p) = optional(Some(path), |socket| read_summary(socket, q))
            .await
            .expect("selected");
        data["metricsState"] = json!(state);
        data["metricsAsOf"] = json!(time.as_of());
        match self {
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
