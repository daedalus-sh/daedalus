//! Derive the scope from authorized rows. External projects never join the batch.
use super::*;
use daedalus_queries::{
    app_status::{Batch, Rows, Status, LIMIT as ROW_LIMIT},
    scope::Name,
};
pub(super) enum Target {
    List,
    One(Name),
}
impl Target {
    pub(super) fn prefix(&self) -> &'static str {
        match self {
            Self::List => "apps-list-",
            Self::One(_) => "apps-get-",
        }
    }
    pub(super) async fn populate(
        self,
        mut data: Value,
        path: PathBuf,
        time: Daily,
    ) -> Result<Value> {
        if matches!(self, Self::One(_)) && data.is_null() {
            return Ok(data);
        }
        ensure!(
            data["metricsState"] == "pending",
            "missing status selection"
        );
        let names = match self {
            Self::List => data["apps"]
                .as_array()
                .context("missing registry rows")?
                .iter()
                .map(|r| r["name"].as_str().context("missing name"))
                .collect::<Result<Vec<_>>>()?,
            Self::One(ref name) => {
                ensure!(data["app"]["name"] == name.label(), "unrelated app detail");
                vec![name.label()]
            }
        };
        let batches = Batch::split(time, names.into_iter()).context("invalid registry names")?;
        // A slow chart cannot erase a known failure or change setup progress.
        let (now, history) = tokio::join!(
            optional(Some(path.clone()), |socket| load(socket, &batches, false)),
            optional(Some(path), |socket| load(socket, &batches, true)),
        );
        let (current, mut rows) = now.context("missing status input")?;
        let (history, points) = history.context("missing status history")?;
        for (name, series) in points {
            rows.entry(name).or_default().spark = series.spark;
        }
        data["metricsState"] = json!({"current":current,"history":history});
        data["metricsAsOf"] = json!(time.as_of());
        match self {
            Self::List => {
                for row in data["apps"].as_array_mut().context("missing rows")? {
                    let status = rows
                        .remove(row["name"].as_str().context("missing name")?)
                        .unwrap_or_default();
                    row["status"] = render(status);
                }
            }
            Self::One(name) => {
                let status = rows.remove(name.label()).unwrap_or_default();
                setup(&mut data, &status);
                data["status"] = render(status);
            }
        }
        Ok(data)
    }
}
fn render(status: Status) -> Value {
    json!({"state":status.state(),"containerUp":status.container_up,"healthy":status.healthy,"rpm":status.rpm,"spark":status.spark})
}
fn setup(data: &mut Value, status: &Status) {
    if status.container_up == Some(false)
        && data["setup"].is_null()
        && data["lastDeploy"].is_null()
        && data["app"]["managedInNix"] == false
    {
        data["setup"] = json!({"step":"starting","failed":null,"note":null,"buildId":null});
    }
}
async fn load(path: PathBuf, batches: &[Batch], history: bool) -> Result<Rows> {
    let mut result = Rows::new();
    for batch in batches {
        let body = read_fixed(path.clone(), batch.frame(history), ROW_LIMIT).await?;
        result.extend(
            batch
                .reply(history, &body)
                .context("invalid status projection")?,
        );
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_deploy_needs_a_known_stop_and_no_other_setup_step() {
        let mut data = json!({"app":{"managedInNix":false},"lastDeploy":null,"setup":null});
        let down = Status {
            container_up: Some(false),
            ..Default::default()
        };
        setup(&mut data, &Status::default());
        assert!(data["setup"].is_null());
        for patch in [
            json!({"app":{"managedInNix":true}}),
            json!({"lastDeploy":{}}),
            json!({"setup":{"failed":{"what":"apply"}}}),
        ] {
            let mut item = data.clone();
            item.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            let prior = item.clone();
            setup(&mut item, &down);
            assert_eq!(item, prior);
        }
        setup(&mut data, &down);
        assert_eq!(data["setup"]["step"], "starting");
    }
    #[tokio::test]
    async fn exact_detail_and_disabled_monitoring() {
        let time = Daily::now(1800000000).unwrap();
        let target = || Target::One(Name::parse("demo").unwrap());
        let mut data = json!({"metricsState":"pending","app":{"name":"other"}});
        assert!(target()
            .populate(data.clone(), "disabled".into(), time)
            .await
            .is_err());
        data["app"]["name"] = json!("demo");
        let result = target()
            .populate(data, "disabled".into(), time)
            .await
            .unwrap();
        assert_eq!(result["metricsState"]["current"], "disabled");
        assert_eq!(result["status"]["state"], "unknown");
    }
}
