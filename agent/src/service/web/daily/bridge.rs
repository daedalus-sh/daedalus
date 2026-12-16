//! Bridge warnings and resource metrics fail independently.
use super::*;
use daedalus_queries::loki::bridge::{Query, LIMIT};

pub(super) async fn populate(
    data: &mut Value,
    prom: Option<PathBuf>,
    logs: PathBuf,
    time: Daily,
) -> Result<()> {
    ensure!(
        data["logState"] == "pending" && data.get("logs") == Some(&Value::Null),
        "unexpected Bridge logs"
    );
    let disabled = logs == Path::new("disabled");
    let metrics = async {
        if let Some(path) = prom {
            paired::Tab::Proton.populate(data, path, time).await?
        }
        Ok::<_, anyhow::Error>(())
    };
    let stats = async {
        if disabled {
            return None;
        }
        let q = Query::new(time);
        q.parse(
            &timeout(Duration::from_secs(11), read_fixed(logs, q.encode(), LIMIT))
                .await
                .ok()?
                .ok()?,
        )
    };
    let (_, report) = tokio::try_join!(metrics, async { Ok::<_, anyhow::Error>(stats.await) })?;
    data["logAsOf"] = json!(time.as_of());
    data["logState"] = json!(if disabled {
        "disabled"
    } else if report.is_some() {
        "available"
    } else {
        "unavailable"
    });
    data["logs"] = json!(report);
    Ok(())
}
