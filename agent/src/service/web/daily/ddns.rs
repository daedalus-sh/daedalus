//! The DDNS reader is independent of tunnel status and DNS resolution.
use super::*;
use daedalus_queries::loki::ddns::Query;

pub(super) async fn populate(
    data: &mut Value,
    prom: Option<PathBuf>,
    logs: PathBuf,
    time: Daily,
) -> Result<()> {
    let d = &data["ddns"];
    ensure!(
        d["logState"] == "pending"
            && d["history"] == json!([])
            && d.get("lastRunAt") == Some(&Value::Null)
            && d.get("nextRunAt") == Some(&Value::Null)
            && d["lookupFailures"] == json!({"day":null,"week":null,"month":null}),
        "unexpected DNS history"
    );
    let disabled = logs == Path::new("disabled");
    let metrics = async {
        if let Some(path) = prom {
            paired::Tab::Inbound.populate(data, path, time).await?
        }
        Ok::<_, anyhow::Error>(())
    };
    let stats = async {
        if disabled {
            return None;
        }
        let q = Query::new(time);
        q.parse(&loki::request(logs, q.encode()).await?)
    };
    let (_, report) = tokio::try_join!(metrics, async { Ok::<_, anyhow::Error>(stats.await) })?;
    let d = &mut data["ddns"];
    d["logAsOf"] = json!(time.as_of());
    d["logState"] = json!(if disabled {
        "disabled"
    } else if report.is_some() {
        "available"
    } else {
        "unavailable"
    });
    if let Some(r) = report {
        let [day, week, month] = r.failures;
        d["lookupFailures"] = json!({"day":day,"week":week,"month":month});
        d["lastRunAt"] = json!(r.last);
        d["nextRunAt"] = json!(r
            .last
            .zip(d["intervalSeconds"].as_u64())
            .and_then(|(at, n)| at.checked_add(n.checked_mul(1000)?)));
        let mut newer = None;
        d["history"] = Value::Array(
            r.changes
                .into_iter()
                .map(|(at, ip)| {
                    let held = newer
                        .replace(at)
                        .map(|next: u64| (next - at + 43_200_000) / 86_400_000);
                    json!({"ip":ip,"at":at,"heldDays":held})
                })
                .collect(),
        );
    }
    Ok(())
}
