//! Reads that are independent operations rather than tabs inside tab.read.
use super::*;

pub(super) enum Target {
    Node(daedalus_queries::scope::Name),
    Roster(roster::Target),
    Status(status::Target),
    App(app::Target),
    Webhook,
    LastSend,
    Images,
    Packages,
}
impl Target {
    pub(super) fn select(inputs: &Inputs, msg: &Envelope) -> Option<(PathBuf, Self)> {
        let (path, target) = match msg.id.as_str() {
            "machine.report"
                if msg
                    .input
                    .as_object()?
                    .iter()
                    .all(|(key, value)| match key.as_str() {
                        "id" => true,
                        "ios" | "board" | "browsers" | "macos" => value.is_boolean(),
                        _ => false,
                    }) =>
            {
                (
                    &inputs.node_cpu,
                    Self::Node(daedalus_queries::scope::Name::node(
                        msg.input["id"].as_str()?,
                    )?),
                )
            }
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
            "builds.builder_tab" if msg.input.is_null() => (&inputs.webhook, Self::Webhook),
            "settings.integration_status" if msg.input.is_null() => {
                (&inputs.last_send, Self::LastSend)
            }
            "registry.images_tab" if msg.input.is_null() => (&inputs.images, Self::Images),
            "registry.packages_tab" if msg.input.is_null() => (&inputs.packages, Self::Packages),
            _ => (&inputs.status, Self::Status(status::Target::select(msg)?)),
        };
        Some((path.clone()?, target))
    }
    pub(super) fn prefix(&self) -> &'static str {
        match self {
            Self::Node(_) => "node-cpu-",
            Self::Roster(roster) => roster.prefix(),
            Self::Status(status) => status.prefix(),
            Self::App(app) => app.prefix(),
            Self::Webhook => "builder-rejected-",
            Self::LastSend => "settings-mail-",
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
            Self::Node(id) => {
                if data.is_null() {
                    return Ok(data);
                }
                ensure!(
                    data["node"]["id"] == id.label()
                        && data["metricsState"] == "pending"
                        && data["cpuSpark"] == json!([]),
                    "unrelated node report"
                );
                if data["node"]["state"] != "approved" {
                    data["metricsState"] = json!("disabled");
                    return Ok(data);
                }
                let (state, mut lines) =
                    history::chart(&path, time, daedalus_queries::history::Chart::Node(id)).await;
                data["metricsAsOf"] = json!(time.as_of());
                data["metricsState"] = json!(state);
                data["cpuSpark"] = json!(lines.remove("cpu").unwrap_or_default());
                return Ok(data);
            }
            Self::Roster(roster) => return roster.populate(data, path, time).await,
            Self::Status(status) => return status.populate(data, path, time).await,
            Self::App(app) => return app.populate(data, path, time).await,
            Self::Webhook | Self::LastSend => {
                use daedalus_queries::loki::platform::Input;
                let kind = if matches!(self, Self::Webhook) {
                    Input::Webhook
                } else {
                    Input::LastSend
                };
                platform::populate(kind, &mut data, path, time).await?;
                return Ok(data);
            }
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
#[cfg(test)]
mod node_tests {
    use super::*;
    use daedalus_queries::{
        history::{Chart, History},
        scope::Name,
    };
    #[tokio::test]
    async fn cpu_read_requires_matching_approved_record() {
        let id = "0123456789abcdef";
        let time = Daily::now(1800000000).unwrap();
        let name = Name::node(id).unwrap();
        for bad in [
            "",
            "0123456789abcdeF",
            "0123456789abcde0a",
            "0123456789abcd.*",
            "0123456789abcdeg",
        ] {
            assert!(Name::node(bad).is_none());
        }
        let query = History::new(Chart::Node(name), time);
        let q = History::decode_node(query.encode(), time.as_of(), name).unwrap();
        let path = q.path(|_| None).unwrap();
        assert!(
            path.contains(id) && path.contains("step=120") && path.contains("start=1799978400")
        );
        assert!(
            History::decode_node(query.encode(), time.as_of(), Name::parse("other").unwrap())
                .is_none()
        );
        assert!(History::decode_app(query.encode(), time.as_of(), name).is_none());
        let read = |value| Target::Node(name).populate(value, "disabled".into(), time);
        assert!(read(Value::Null).await.unwrap().is_null());
        let mut value =
            json!({"node":{"id":"bad","state":"approved"},"metricsState":"pending","cpuSpark":[]});
        assert!(read(value.clone()).await.is_err());
        value["node"]["id"] = json!(id);
        value["node"]["state"] = json!("pending");
        let result = read(value.clone()).await.unwrap();
        assert!(result.get("metricsAsOf").is_none());
        value["node"]["state"] = json!("approved");
        let result = read(value).await.unwrap();
        assert_eq!(result["metricsState"], "disabled");
        assert_eq!(result["cpuSpark"], json!([]));
    }
}
