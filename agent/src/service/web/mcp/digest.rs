//! Compose the same seven sections as host/mcp/ops.ts, in order. Do not
//! fan out: the shared log and metrics readers have independent budgets.
use super::super::{
    daily::diagnostics::{direct, Input},
    operations::{Context, OpError},
    reports::{self, J},
};
use super::{
    diagnostics, get, ops, pending, status,
    tools::{obj, s, Run},
    Outcome,
};

/// The legacy daily adapter writes untrusted(errorSummary) directly.
/// serde_json maps use sorted keys. Restore the two JS object orders here.
fn error_section(value: &serde_json::Value) -> Result<J, OpError> {
    let doc = reports::parse(&value.to_string()).ok_or(OpError::Failed)?;
    let content = get(&doc, "content").ok_or(OpError::Failed)?;
    let fields = [
        "hours",
        "excludedDailyReset",
        "containers",
        "moreContainers",
        "top",
    ]
    .into_iter()
    .map(|key| Some((key, get(content, key)?.clone())))
    .collect::<Option<Vec<_>>>()
    .ok_or(OpError::Failed)?;
    Ok(obj(vec![
        (
            "notice",
            get(&doc, "notice").cloned().ok_or(OpError::Failed)?,
        ),
        ("content", obj(fields)),
    ]))
}

fn unavailable(reason: &str) -> J {
    obj(vec![("unavailable", s(reason))])
}
fn section(value: Result<J, OpError>) -> J {
    value.unwrap_or_else(|_| unavailable("The controller could not answer this tool."))
}
fn health_row(value: J) -> Result<J, OpError> {
    let Some(J::Arr(rows)) = get(&value, "probes") else {
        return Err(OpError::Failed);
    };
    Ok(obj(vec![
        ("probes", J::Num(rows.len() as f64)),
        (
            "failing",
            get(&value, "failing").cloned().ok_or(OpError::Failed)?,
        ),
        (
            "unavailable",
            get(&value, "unavailable").cloned().ok_or(OpError::Failed)?,
        ),
    ]))
}

pub(super) fn report(ctx: &Context, args: J, _: bool) -> Run<'_> {
    Box::pin(async move {
        let hours = diagnostics::integer(&args, "hours", 24, 168)?;
        let health = section(ops::health_value().await.and_then(health_row));
        let alerts = section(ops::alerts_value(ctx, args).await);
        let errors = match direct(Input::Summary {
            hours,
            reset: diagnostics::reset().unwrap_or_default(),
        })
        .await
        {
            Ok(v) => section(error_section(&v)),
            Err(why) => unavailable(why),
        };
        let jobs = section(ops::jobs_value(ctx).await);
        let storage = section(ops::storage_value().await);
        let updates = section(pending::pending(ctx).await);
        let running = section(status::projection(ctx).await);
        let at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        Ok(Outcome::value(&obj(vec![
            ("at", s(&at)),
            ("hours", J::Num(hours as f64)),
            ("health", health),
            ("alerts", alerts),
            ("errors", errors),
            ("jobs", jobs),
            ("storage", storage),
            ("updates", updates),
            ("running", running),
        ])))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn daily_errors_keep_the_legacy_object_order() {
        let legacy = r#"{"notice":"warning","content":{"hours":3,"excludedDailyReset":{"at":null,"lines":2},"containers":[{"container":"app","count":3}],"moreContainers":0,"top":[{"container":"app","count":3,"lines":["sample"]}]}}"#;
        let raw = serde_json::from_str(legacy).unwrap();
        assert_eq!(
            reports::stringify(Some(&error_section(&raw).unwrap())),
            legacy
        );
    }
    #[test]
    fn health_uses_the_count_and_keeps_failure_names() {
        let raw = r#"{"probes":[{"name":"a"},{"name":"b"}],"failing":["a"],"unavailable":false}"#;
        let row = health_row(reports::parse(raw).unwrap()).unwrap();
        assert_eq!(
            reports::stringify(Some(&row)),
            r#"{"probes":2,"failing":["a"],"unavailable":false}"#
        );
        assert!(get(&section(Err(OpError::Failed)), "unavailable").is_some());
    }
}
