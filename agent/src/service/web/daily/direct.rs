//! Reads that are independent operations rather than tabs inside tab.read.
use super::*;

pub(super) enum Target {
    Roster(roster::Target),
    Status(status::Target),
    App(app::Target),
    Images,
    Packages,
}
impl Target {
    pub(super) fn select(inputs: &Inputs, msg: &Envelope) -> Option<(PathBuf, Self)> {
        let (path, target) = match msg.id.as_str() {
            "apps.list" if msg.input.is_null() => {
                (&inputs.roster, Self::Roster(roster::Target::List))
            }
            "apps.get" if msg.input.as_object()?.len() == 1 => (
                &inputs.roster,
                Self::Roster(roster::Target::One(daedalus_queries::scope::Name::parse(
                    msg.input["name"].as_str()?,
                )?)),
            ),
            "registry.app_tab" => {
                let (path, target) = app::Target::select(inputs, &msg.input)?;
                (path, Self::App(target))
            }
            "registry.images_tab" if msg.input.is_null() => (&inputs.images, Self::Images),
            "registry.packages_tab" if msg.input.is_null() => (&inputs.packages, Self::Packages),
            _ => (&inputs.status, Self::Status(status::Target::select(msg)?)),
        };
        Some((path.clone()?, target))
    }
    pub(super) fn prefix(&self) -> &'static str {
        match self {
            Self::Roster(roster) => roster.prefix(),
            Self::Status(status) => status.prefix(),
            Self::App(app) => app.prefix(),
            Self::Images => "registry-images-",
            Self::Packages => "registry-packages-",
        }
    }
    pub(super) async fn populate(
        self,
        mut data: Value,
        path: PathBuf,
        time: Daily,
    ) -> Result<Value> {
        let q = match self {
            Self::Roster(roster) => return roster.populate(data, path, time).await,
            Self::Status(status) => return status.populate(data, path, time).await,
            Self::App(app) => return app.populate(data, path, time).await,
            Self::Images => {
                ensure!(
                    data["repositories"].is_array()
                        && data["cachedRepos"].is_array()
                        && data["pulls"] == json!([])
                        && data["byRepo"] == json!([])
                        && data["storageBytes"].is_null()
                        && data["pushes"].is_null(),
                    "unexpected image registry"
                );
                Summary::images(time)
            }
            Self::Packages => {
                ensure!(
                    data["running"].is_object()
                        && data.get("published").is_some()
                        && data.get("cached").is_some(),
                    "unexpected package registry"
                );
                Summary::packages(time)
            }
        };
        ensure!(
            data["metricsState"] == "pending"
                && data["requestsPerHour"].is_null()
                && data["errorsPerHour"].is_null()
                && data["reachable"].is_boolean(),
            "unexpected registry response"
        );
        let (state, rows) = optional(Some(path), |socket| read_summary(socket, q))
            .await
            .context("missing registry input")?;
        data["metricsState"] = json!(state);
        data["metricsAsOf"] = json!(time.as_of());
        for name in ["requestsPerHour", "errorsPerHour"] {
            data[name] = json!(rows.scalar(name));
        }
        if matches!(self, Self::Images) {
            let storage = rows.bars("storage");
            let bars = |values: &[(&str, f64)]| {
                Value::Array(
                    values
                        .iter()
                        .map(|(label, value)| json!({"label":label,"value":value}))
                        .collect(),
                )
            };
            data["byRepo"] = bars(&storage);
            data["pulls"] = bars(&rows.bars("pulls"));
            data["storageBytes"] =
                json!((!storage.is_empty()).then(|| storage.iter().map(|(_, v)| v).sum::<f64>()));
            data["pushes"] = json!(rows.scalar("pushes"));
        }
        Ok(data)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn registries_keep_metadata_with_monitoring_disabled_and_reject_crossed_types() {
        let time = Daily::now(1800000000).unwrap();
        let data = json!({"repositories":["sample"],"cachedRepos":[],"byRepo":[],"pulls":[],"metricsState":"pending","reachable":true,"version":"v1"});
        assert!(Target::Packages
            .populate(data.clone(), "disabled".into(), time)
            .await
            .is_err());
        let result = Target::Images
            .populate(data, "disabled".into(), time)
            .await
            .unwrap();
        assert_eq!(result["metricsState"], "disabled");
        assert_eq!(result["version"], "v1");
        assert_eq!(result["repositories"], json!(["sample"]));
        assert!(result["storageBytes"].is_null());
    }
}
