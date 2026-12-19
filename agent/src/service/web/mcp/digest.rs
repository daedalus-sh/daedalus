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

impl super::Call {
    /// Node computes report.daily directly. Only a successful reply to
    /// this particular request warrants a shadow report's summary read.
    pub(in crate::service::web) fn daily_hours(&self, legacy: &[u8]) -> Option<u64> {
        let super::Kind::Tool { name, args } = &self.kind else {
            return None;
        };
        if self.path != "/mcp" || name != "report.daily" {
            return None;
        }
        let reply: serde_json::Value = serde_json::from_slice(legacy).ok()?;
        let result = &reply["result"];
        let [block] = result["content"].as_array()?.as_slice() else {
            return None;
        };
        if reply["jsonrpc"] != "2.0"
            || reply.get("error").is_some()
            || *reply.get("id")? != serde_json::from_str::<serde_json::Value>(&self.id).ok()?
            || result.get("isError").is_some_and(|flag| flag != false)
            || block["type"] != "text"
            || !block["text"].is_string()
        {
            return None;
        }
        diagnostics::integer(args, "hours", 24, 168).ok()
    }
}

/// Only the top-level report clock and the two existing tools' age
/// fields may drift. Compare every other section (including any repeated
/// names under logs or queue data) in full, preserving member order.
pub(super) fn same_report(ours: &J, theirs: &J) -> bool {
    let clock = |v: &J| {
        let raw = super::text(get(v, "at"))?;
        let parsed = chrono::DateTime::parse_from_rfc3339(&raw).ok()?;
        (parsed.to_rfc3339_opts(chrono::SecondsFormat::Millis, true) == raw)
            .then_some(parsed.timestamp_millis())
    };
    let (Some(a), Some(b)) = (clock(ours), clock(theirs)) else {
        return false;
    };
    if (a - b).abs() > super::operations::CLOCK_SKEW_MS {
        return false;
    }
    let (J::Obj(a), J::Obj(b)) = (ours, theirs) else {
        return false;
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|((k, x), (l, y))| {
            if k != l {
                return false;
            }
            let tool = match String::from_utf16_lossy(k).as_str() {
                "at" => return true,
                "alerts" => "alerts.recent",
                "jobs" => "jobs.status",
                _ => return x == y,
            };
            let Some((_, keys)) = super::MOVES.iter().find(|(id, _)| *id == tool) else {
                return false;
            };
            same_ages(x, y, tool, keys)
        })
}

fn same_ages(x: &J, y: &J, section: &str, keys: &[(&str, f64)]) -> bool {
    if x == y {
        return true;
    }
    let (J::Obj(a), J::Obj(b)) = (x, y) else {
        return false;
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|((k, x), (l, y))| {
            if k != l {
                return false;
            }
            let key = String::from_utf16_lossy(k);
            match (section, key.as_ref()) {
                ("alerts.recent", "mail") => same_ages(x, y, "mail", keys),
                ("mail", "lastSend") => same_ages(x, y, "entry", keys),
                ("mail", "failures") | ("jobs.status", "trouble") => match (x, y) {
                    (J::Arr(a), J::Arr(b)) if a.len() == b.len() => {
                        a.iter().zip(b).all(|(u, v)| same_ages(u, v, "entry", keys))
                    }
                    _ => x == y,
                },
                ("entry", _) => match (x, y) {
                    (J::Num(u), J::Num(v)) => {
                        u == v
                            || keys
                                .iter()
                                .any(|(name, limit)| *name == key && (u - v).abs() <= *limit)
                    }
                    _ => x == y,
                },
                _ => x == y,
            }
        })
}

/// The legacy daily adapter writes untrusted(errorSummary) directly.
/// serde_json maps use sorted keys. Restore the two JS object orders here
/// so a comparison cannot conceal a genuine section shape change.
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
    fn daily_comparison_applies_only_the_named_clocks() {
        let raw = r#"{"at":"2026-12-17T17:34:00.000Z","alerts":{"active":[{"agoSeconds":5}],"mail":{"lastSend":{"agoSeconds":100},"failures":[{"agoSeconds":101}]}},"jobs":{"trouble":[{"lastPingAgo":3,"lastRunAgo":2,"nextIn":90}]},"errors":{"agoSeconds":4,"lines":["sample"]},"updates":{"checkedAt":"fixed"},"running":{"at":10}}"#;
        let ours = Outcome::value(&reports::parse(raw).unwrap());
        let same = |reply: &str| {
            let mut paths = Vec::new();
            let theirs = Outcome::value(&reports::parse(reply).unwrap()).result();
            let result = super::super::same("report.daily", &ours, &theirs, &mut paths);
            assert!(paths.is_empty());
            result
        };
        let shifted = raw
            .replace("34:00.000", "34:30.000")
            .replace(":100}", ":160}")
            .replace(":101}", ":161}")
            .replace("Ago\":3", "Ago\":63")
            .replace("Ago\":2", "Ago\":62")
            .replace(":90}", ":30}");
        assert!(same(&shifted));
        for changed in [
            shifted.replace("34:30.000", "34:30.001"),
            shifted.replace("34:30.000", "34:70.000"),
            shifted.replace(":160}", ":161}"),
            shifted.replace(":161}", ":162}"),
            shifted.replace(":5}", ":6}"),
            shifted.replace(":30}", ":29}"),
            shifted.replace("Ago\":63", "Ago\":64"),
            shifted.replace("Ago\":62", "Ago\":63"),
            shifted.replace(":4,", ":5,"),
            shifted.replace(":10}", ":11}"),
            shifted.replace("sample", "changed"),
            shifted.replace("fixed", "changed"),
        ] {
            assert!(!same(&changed));
        }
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
