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
    pub(super) fn select(inputs: &Inputs, input: &Value) -> Option<(Self, PathBuf)> {
        [
            (Self::Postgres, &inputs.postgres),
            (Self::Build, &inputs.build),
            (Self::Logs, &inputs.logs),
            (Self::Probes, &inputs.probes),
            (Self::Memory, &inputs.memory),
            (Self::Disks, &inputs.disks),
            (Self::Garage, &inputs.garage),
        ]
        .into_iter()
        .find_map(|(tab, path)| {
            let path = path.as_ref()?;
            (input == &json!({"module":tab.module(),"tab":tab.id()})).then(|| (tab, path.clone()))
        })
    }
    pub(super) fn module(self) -> &'static str {
        match self {
            Self::Probes => "monitoring",
            Self::Logs => "monitoring",
            Self::Build | Self::Memory | Self::Disks => "system",
            Self::Garage | Self::Postgres => "database",
        }
    }
    fn id(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::Disks => "disks",
            Self::Build => "build",
            Self::Logs => "logs",
            Self::Probes => "probes",
            Self::Memory => "memory",
            Self::Garage => "garage",
        }
    }
    pub(super) fn prefix(self) -> &'static str {
        match self {
            Self::Postgres => "postgres-",
            Self::Disks => "disks-",
            Self::Build => "build-",
            Self::Logs => "monitor-logs-",
            Self::Probes => "monitor-probes-",
            Self::Memory => "memory-",
            Self::Garage => "garage-",
        }
    }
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
            data["tab"] == self.id()
                && data["metricsState"] == "pending"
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
