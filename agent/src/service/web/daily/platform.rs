//! Public-facing pages retain separate scopes and availability, even when
//! their private reader uses the same transport.
use super::*;
use daedalus_queries::loki::platform::{Input, Report, LIMIT as LOG_LIMIT};

pub(super) async fn populate(
    kind: Input,
    data: &mut Value,
    path: PathBuf,
    time: Daily,
) -> Result<()> {
    use Input::*;
    ensure!(
        data["logState"] == "pending"
            && match kind {
                Webhook =>
                    data["github"].get("rejected24h") == Some(&Value::Null)
                        && data["github"]["deliveries"].is_array(),
                LastSend =>
                    data["mail"] == json!({"lastSentAt":null,"lastRecipient":null})
                        && data["installations"].is_array(),
                Remote =>
                    data["events"] == json!([]) && data["drops"] == 0 && data["facts"].is_object(),
            },
        "unexpected log input"
    );
    let disabled = path == Path::new("disabled");
    let q = kind.query(time);
    let report = if disabled {
        None
    } else {
        timeout(
            Duration::from_secs(11),
            read_fixed(path, q.encode(), LOG_LIMIT),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|v| q.parse(&v))
    };
    data["logAsOf"] = json!(time.as_of());
    data["logState"] = json!(if disabled {
        "disabled"
    } else if report.is_some() {
        "available"
    } else {
        "unavailable"
    });
    match report {
        Some(Report::Rejected(n)) => data["github"]["rejected24h"] = json!(n),
        Some(Report::Delivery(Some((t, to)))) => {
            let timestamp = chrono::DateTime::from_timestamp_millis(t as i64)
                .context("invalid delivery timestamp")?;
            data["mail"] = json!({"lastSentAt":timestamp.to_rfc3339_opts(chrono::SecondsFormat::Millis,true),"lastRecipient":to});
        }
        Some(Report::Events(rows)) => {
            let mut drops = 0;
            data["events"] = Value::Array(
                rows.into_iter()
                    .map(|(at, text)| {
                        let kind = if text.starts_with("Session started") {
                            "session"
                        } else if text.starts_with("Connection error") {
                            drops += 1;
                            "drop"
                        } else if text.starts_with("Reconnected") {
                            "reconnect"
                        } else if text.starts_with("Refreshing session") {
                            "refresh"
                        } else {
                            "other"
                        };
                        json!({"at":at,"text":text,"kind":kind})
                    })
                    .collect(),
            );
            data["drops"] = json!(drops);
        }
        _ => {}
    }
    Ok(())
}
