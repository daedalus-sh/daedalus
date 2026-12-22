//! The rows in the column order of the first store (Postgres). MCP exposes the original rows,
//! including nullable phase and timings. BuildRow normalizes both, so keep
//! the original images from the same checkpoint as the registry.
use super::*;

#[derive(Default)]
pub struct Records {
    pub(super) builds: Vec<String>,
    pub(super) deployments: Vec<String>,
}

const BUILD: &[&str] = &[
    "id",
    "app_id",
    "lane",
    "pr_number",
    "sha",
    "strategy",
    "resolved_strategy",
    "publish",
    "requested_by",
    "actor",
    "delivery_id",
    "state",
    "phase",
    "error",
    "started_at",
    "detected",
    "warnings",
    "checks",
    "timings",
    "facts",
    "check_run_id",
    "deployment_id",
    "reported",
    "digest",
    "image_ref",
    "size_bytes",
    "created_at",
    "updated_at",
];
const DEPLOY: &[&str] = &[
    "id",
    "app_id",
    "digest",
    "previous_digest",
    "result",
    "http_code",
    "started_at",
    "finished_at",
    "duration_ms",
    "revision",
    "source_url",
    "image_created_at",
];

fn camel(column: &str) -> String {
    let mut parts = column.split('_');
    let mut name = parts.next().unwrap().to_owned();
    for part in parts {
        name.push_str(&part[..1].to_ascii_uppercase());
        name.push_str(&part[1..]);
    }
    name
}

fn record(table: Table, m: &Map<String, Value>, app: Option<&str>, full: bool) -> Result<OJson> {
    let row = Row(table, m);
    let mut pairs = vec![];
    for &k in if app.is_some() { BUILD } else { DEPLOY } {
        if !full && matches!(k, "detected" | "warnings" | "checks" | "timings") {
            continue;
        }
        let value = if k.ends_with("_at") {
            row.opt_time(k)?.map_or(OJson::Null, |v| OJson::str(iso(v)))
        } else {
            OJson::jsonb(row.get(k))
        };
        pairs.push((camel(k), value));
    }
    if let Some(name) = app {
        pairs.push(("app".into(), OJson::str(name)))
    }
    Ok(OJson::Object(pairs))
}

impl Copy {
    /// The URL and MCP input accepted by getBuild.
    pub fn valid_build_id(id: &str) -> bool {
        id.len() == 36
            && id.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
    }

    /// getBuild joins the app by its id. PostgreSQL uuid comparisons
    /// ignore case. A missing build or a deleted app gives no row.
    pub fn build_record(&self, id: &str) -> Result<OJson> {
        if !Self::valid_build_id(id) {
            return Ok(OJson::Null);
        }
        for raw in &self.records.builds {
            let m = image(Table::Builds, raw)?;
            let r = Row(Table::Builds, &m);
            if r.text("id")?.eq_ignore_ascii_case(id) {
                let app_id = r.text("app_id")?;
                if let Some(app) = self.apps.iter().find(|a| a.id == app_id) {
                    return record(Table::Builds, &m, Some(&app.name), true);
                }
            }
        }
        Ok(OJson::Null)
    }

    /// listDeployments and listBuilds. Preserve microseconds for ordering
    /// before converting timestamps to JavaScript Date precision.
    pub fn history_records(&self, name: &str, deployments: bool, limit: usize) -> Result<OJson> {
        let Some(app) = self.app(name) else {
            return Ok(OJson::Null);
        };
        let (source, table, column, join) = if deployments {
            (
                &self.records.deployments,
                Table::Deployments,
                "started_at",
                None,
            )
        } else {
            (
                &self.records.builds,
                Table::Builds,
                "created_at",
                Some(app.name.as_str()),
            )
        };
        let mut rows = vec![];
        for raw in source {
            let m = image(table, raw)?;
            let r = Row(table, &m);
            if r.text("app_id")? != app.id {
                continue;
            }
            let when = chrono::DateTime::parse_from_rfc3339(&r.text(column)?)
                .map_err(|_| r.bad(column))?;
            rows.push((when, raw));
        }
        rows.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
        rows.iter()
            .take(limit)
            .map(|(_, raw)| record(table, &image(table, raw)?, join, false))
            .collect::<Result<_>>()
            .map(OJson::Array)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_columns_keep_nulls_and_drop_heavy_fields_only_on_lists() {
        let m=image(Table::Builds,r#"{"id":"b","phase":null,"started_at":"2026-12-18T10:11:12.123987-03:00","facts":{"longer":2,"a":1},"detected":{},"private":"ignored"}"#).unwrap();
        let full = record(Table::Builds, &m, Some("sample"), true)
            .unwrap()
            .compact();
        assert!(full.contains(r#""phase":null,"error":null,"startedAt":"2026-12-18T13:11:12.123Z","detected":{},"warnings":null,"checks":null,"timings":null,"facts":{"a":1,"longer":2}"#));
        assert!(full.ends_with(r#""app":"sample"}"#) && !full.contains("private"));
        let list = record(Table::Builds, &m, Some("sample"), false)
            .unwrap()
            .compact();
        for removed in ["detected", "warnings", "checks", "timings"] {
            assert!(!list.contains(removed))
        }
        assert!(list.contains("facts"));
        let deployment = record(Table::Deployments, &m, None, false)
            .unwrap()
            .compact();
        assert!(
            deployment.starts_with(r#"{"id":"b","appId":null,"digest":null,"previousDigest":null"#)
        );
        assert!(deployment.ends_with(r#""sourceUrl":null,"imageCreatedAt":null}"#));
    }
}
