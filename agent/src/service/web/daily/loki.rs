//! The controller receives only typed counts. The shipping panel stays
//! independent even if the log store is down or slow.
use super::*;
use daedalus_queries::loki::{Logs, LIMIT as LOG_LIMIT};

pub(super) async fn request(path: PathBuf, frame: [u8; 16]) -> Option<Vec<u8>> {
    let bytes = timeout(Duration::from_secs(11), read_fixed(path, frame, LOG_LIMIT))
        .await
        .ok()?;
    bytes.ok()
}
pub(super) async fn populate(
    data: &mut Value,
    prom: Option<PathBuf>,
    logs: PathBuf,
    time: Daily,
) -> Result<()> {
    ensure!(
        data["logState"] == "pending"
            && data["loki"].is_object()
            && data["ship"].is_object()
            && ["lines1h", "unregistered"]
                .iter()
                .all(|k| data.get(*k) == Some(&Value::Null))
            && [
                "volumeHistory",
                "errorHistory",
                "noisiest",
                "byLevel",
                "byStack"
            ]
            .iter()
            .all(|k| data[*k] == json!([])),
        "unexpected log projection"
    );
    let disabled = logs == Path::new("disabled");
    let shipping = async {
        if let Some(path) = prom {
            instant::Tab::Logs.populate(data, path, time).await?
        }
        Ok::<_, anyhow::Error>(())
    };
    let stats = async {
        let q = Logs::new(time);
        if disabled {
            None
        } else {
            q.parse(&request(logs, q.encode()).await?)
        }
    };
    let (_, report) = tokio::try_join!(shipping, async { Ok::<_, anyhow::Error>(stats.await) })?;
    data["logAsOf"] = json!(time.as_of());
    data["logState"] = json!(if disabled {
        "disabled"
    } else if report.is_some() {
        "available"
    } else {
        "unavailable"
    });
    if let Some(report) = report {
        let Value::Object(fields) = serde_json::to_value(report)? else {
            unreachable!()
        };
        data.as_object_mut()
            .context("invalid logs tab")?
            .extend(fields);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn independent_reads_never_claim_silence() {
        let input = json!({"module":"monitoring","tab":"logs"});
        for (prom, logs, prefix) in [
            (true, true, "monitor-complete-"),
            (false, true, "loki-stats-"),
            (true, false, "monitor-logs-"),
        ] {
            let enabled = routes::Enabled::configured(|name| match name {
                "MONITOR_LOGS" if prom => Some("disabled".into()),
                "LOKI_STATS" if logs => Some("disabled".into()),
                _ => None,
            });
            let route = routes::Enabled::select(&enabled, &input).unwrap();
            assert_eq!(route.prefix(), prefix);
            let mut data = json!({"tab":"logs","metricsState":"pending","logState":"pending","loki":{},"ship":{"sentPerSec":2},"lines1h":null,"unregistered":null,"byLevel":[],"volumeHistory":[],"errorHistory":[],"byStack":[],"noisiest":[]});
            route
                .populate(&mut data, Daily::now(1800000000).unwrap())
                .await
                .unwrap();
            if logs {
                assert_eq!(data["logState"], "disabled")
            }
            if prom {
                assert_eq!(data["metricsState"], "disabled")
            } else {
                assert_eq!(data["ship"]["sentPerSec"], 2)
            }
            assert!(data["lines1h"].is_null());
        }
    }
}
