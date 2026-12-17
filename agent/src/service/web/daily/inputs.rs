//! A tab's inputs beyond its one route input and one log input (`routes.rs`):
//! any number per tab, each its own id in `site/dispatch.json`.
//!
//! At `rust` the controller names the input in `x-controller-inputs` beside
//! the challenge; the app leaves the input's fields at the value its own
//! read gives when that read fails (a version `null`, an empty gap), and the
//! controller fills them. A failed fill leaves that value, so the tab reads
//! as it would had the app's read failed. At `both` the app computes the
//! input and `compare.rs` fills a copy of its reply to compare the fields.
//!
//! Each input's source is fixed here: `DAEDALUS_<TAG>_SOCKET` (or
//! `_COMPARE_SOCKET`) names the metrics reader's socket, or `disabled`; a
//! feed the input asks is the feed reader's own socket.
use super::*;
use daedalus_queries::labels::Series;
use std::{future::Future, pin::Pin};

pub(super) const HEADER: &str = "x-controller-inputs";

type Fill =
    for<'a> fn(&'a mut Value, &'a Path) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

pub(super) struct Spec {
    pub(super) id: &'static str,
    pub(super) module: &'static str,
    pub(super) tab: &'static str,
    /// `DAEDALUS_<tag>_SOCKET`, as `fleet.daedalus.metricInputs` names it.
    pub(super) tag: &'static str,
    /// The fields of `data` the input owns, as JSON pointers (`/version`,
    /// `/minecraft/latestVersion`): all it fills, all it compares.
    fields: &'static [&'static str],
    fill: Fill,
}
pub(super) const SPECS: &[Spec] = &[
    Spec {
        id: "database.postgres.version",
        module: "database",
        tab: "postgres",
        tag: "POSTGRES_VERSION",
        fields: &["/version", "/gap"],
        fill: |data, path| Box::pin(postgres_version(data, path)),
    },
    Spec {
        id: "database.garage.version",
        module: "database",
        tab: "garage",
        tag: "GARAGE_VERSION",
        fields: &["/version", "/gap"],
        fill: |data, path| Box::pin(garage_version(data, path)),
    },
];

#[derive(Clone)]
pub(super) struct Enabled(pub(super) &'static Spec, PathBuf);

/// The inputs at `rust`: their socket is set.
pub(super) fn configured(socket: impl Fn(&str) -> Option<PathBuf>) -> Vec<Enabled> {
    SPECS
        .iter()
        .filter_map(|spec| Some(Enabled(spec, socket(spec.tag)?)))
        .collect()
}

/// The `rust` inputs of the tab `input` names (exactly `{module, tab}`).
pub(super) fn select(all: &[Enabled], input: &Value) -> Vec<Enabled> {
    let Some(object) = input.as_object().filter(|o| o.len() == 2) else {
        return vec![];
    };
    let (Some(module), Some(tab)) = (
        object.get("module").and_then(Value::as_str),
        object.get("tab").and_then(Value::as_str),
    ) else {
        return vec![];
    };
    all.iter()
        .filter(|Enabled(spec, _)| spec.module == module && spec.tab == tab)
        .cloned()
        .collect()
}

pub(super) fn header(selected: &[Enabled]) -> String {
    selected
        .iter()
        .map(|Enabled(spec, _)| spec.id)
        .collect::<Vec<_>>()
        .join(",")
}

/// Fill every selected input. One that fails keeps the app's value and is
/// logged by id; the tab is still answered.
pub(super) async fn fill(data: &mut Value, selected: Vec<Enabled>) -> Result<()> {
    for Enabled(spec, path) in selected {
        ensure!(data["tab"] == spec.tab, "unrelated tab response");
        if path == Path::new("disabled") {
            continue;
        }
        let mut copy = data.clone();
        match timeout(Duration::from_secs(5), (spec.fill)(&mut copy, &path)).await {
            Ok(Ok(())) => {
                for field in spec.fields {
                    let value = copy.pointer_mut(field).map(Value::take);
                    put(data, field, value.unwrap_or(Value::Null));
                }
            }
            _ => tracing::warn!(input = spec.id, "tab input unavailable"),
        }
    }
    Ok(())
}

/// `both`: fill a copy of the app's tab with the controller's read and
/// compare the input's fields.
pub(super) async fn compare(id: &str, node: &Value, path: PathBuf) -> &'static str {
    let Some(spec) = SPECS.iter().find(|s| s.id == id) else {
        return "rust-failed";
    };
    let mut copy = node.clone();
    for field in spec.fields {
        put(&mut copy, field, Value::Null);
    }
    match (spec.fill)(&mut copy, &path).await {
        Ok(())
            if spec
                .fields
                .iter()
                .all(|f| copy.pointer(f) == node.pointer(f)) =>
        {
            "match"
        }
        Ok(()) => "mismatch",
        Err(_) => "rust-failed",
    }
}

async fn labels(path: &Path, series: Series) -> Result<Vec<serde_json::Map<String, Value>>> {
    let body = read_fixed(
        path.to_owned(),
        series.frame(),
        daedalus_queries::labels::REPLY,
    )
    .await?;
    Series::reply(&body).context("invalid label reply")
}

/// The feed reader's answer, or an error when there is none.
async fn feed(request: &daedalus_queries::release::wire::Request) -> Result<Value> {
    let socket = env::var_os("DAEDALUS_FEED_SOCKET").context("no feed reader")?;
    super::super::feeds::ask(Path::new(&socket), request)
        .await
        .context("feed unavailable")
}

/// `pgVersion` and `postgresGap(version)` (`database/data/postgres.ts`).
async fn postgres_version(data: &mut Value, path: &Path) -> Result<()> {
    let rows = labels(path, Series::PgStatic).await?;
    let version = pg_version(&rows);
    let gap = feed(&daedalus_queries::release::wire::Request::Vendor(
        daedalus_queries::release::wire::VendorQuery::Postgres {
            reported: version.clone(),
        },
    ))
    .await?;
    data["version"] = json!(version);
    data["gap"] = without_partial(gap);
    Ok(())
}

/// `garage_build_info`'s version, then `versionGap` of the `garage` binding
/// (`database/data/garage.ts`).
async fn garage_version(data: &mut Value, path: &Path) -> Result<()> {
    let rows = labels(path, Series::GarageBuild).await?;
    let version = garage_label(&rows);
    let gap = feed(&daedalus_queries::release::wire::Request::Gap(
        daedalus_queries::release::wire::GapQuery {
            binding: "garage".into(),
            running: version.clone(),
        },
    ))
    .await?;
    data["version"] = json!(version);
    data["gap"] = without_partial(gap);
    Ok(())
}

/// `info[0]?.metric.version?.replace(/^v/, '') ?? null`.
fn garage_label(rows: &[serde_json::Map<String, Value>]) -> Option<String> {
    let v = rows.first()?.get("version")?.as_str()?;
    Some(v.strip_prefix('v').unwrap_or(v).to_owned())
}
/// Set the field at `pointer` (`/a/b`), making each missing object on the way.
fn put(data: &mut Value, pointer: &str, value: Value) {
    let mut at = data;
    let mut keys = pointer.split('/').skip(1).peekable();
    while let Some(key) = keys.next() {
        if !at.is_object() {
            *at = json!({});
        }
        let object = at.as_object_mut().expect("an object");
        if keys.peek().is_none() {
            object.insert(key.to_owned(), value);
            return;
        }
        at = object.entry(key).or_insert_with(|| json!({}));
    }
}

/// The feed reader's replies carry `partial` (whether every source answered),
/// which Node's shapes do not have.
fn without_partial(mut reply: Value) -> Value {
    if let Some(object) = reply.as_object_mut() {
        object.remove("partial");
    }
    reply
}
/// `rows[0]?.metric.short_version ?? rows[0]?.metric.version ?? null`, cut
/// to its first two space-separated words.
fn pg_version(rows: &[serde_json::Map<String, Value>]) -> Option<String> {
    let row = rows.first()?;
    let v = row
        .get("short_version")
        .or_else(|| row.get("version"))?
        .as_str()?;
    Some(v.split(' ').take(2).collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;
    fn row(pairs: &[(&str, &str)]) -> Map<String, Value> {
        pairs.iter().map(|(k, v)| ((*k).into(), json!(v))).collect()
    }
    #[test]
    fn ids_are_unique_and_tags_known() {
        let mut ids = std::collections::BTreeSet::new();
        for spec in SPECS {
            assert!(ids.insert(spec.id));
            assert!(spec
                .id
                .starts_with(&format!("{}.{}.", spec.module, spec.tab)));
            assert!(!spec.fields.is_empty() && spec.fields.iter().all(|f| f.starts_with('/')));
        }
    }
    #[test]
    fn selection_is_exact_and_named_in_order() {
        let all = configured(|tag| (tag == "POSTGRES_VERSION").then(|| "/s".into()));
        assert_eq!(all.len(), 1);
        let tab = json!({"module":"database","tab":"postgres"});
        assert_eq!(header(&select(&all, &tab)), "database.postgres.version");
        assert!(select(&all, &json!({"module":"database","tab":"garage"})).is_empty());
        assert!(select(&all, &json!({"module":"database","tab":"postgres","x":1})).is_empty());
    }
    #[test]
    fn pg_version_is_node_s() {
        assert_eq!(pg_version(&[]), None);
        assert_eq!(
            pg_version(&[row(&[("short_version", "17.2.0"), ("version", "x y z")])]).as_deref(),
            Some("17.2.0")
        );
        assert_eq!(
            pg_version(&[row(&[(
                "version",
                "PostgreSQL 17.2 on x86_64-pc-linux-musl"
            )])])
            .as_deref(),
            Some("PostgreSQL 17.2")
        );
        assert_eq!(pg_version(&[row(&[])]), None);
    }
    /// `fixtures/labels.json` (`labels.sh`): Node's `version` for each
    /// recorded answer, against the reader's projection and the controller's
    /// reading of it. No answer at all is a failed fill: the app's `null`.
    #[test]
    fn every_recorded_version_matches_node() {
        type Read = fn(&[Map<String, Value>]) -> Option<String>;
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/labels.json")).unwrap();
        let mut seen = 0;
        for case in &cases {
            let (series, read): (_, Read) = match case["query"].as_str().unwrap() {
                "pg_static" => (Series::PgStatic, pg_version),
                _ => (Series::GarageBuild, garage_label),
            };
            let ours = (!case["body"].is_null())
                .then(|| series.project(case["body"].to_string().as_bytes()))
                .flatten()
                .and_then(|bytes| Series::reply(&bytes))
                .and_then(|rows| read(&rows));
            assert_eq!(json!(ours), case["expected"]["version"], "{}", case["name"]);
            seen += 1;
        }
        assert_eq!(seen, 16);
    }
    #[tokio::test]
    async fn a_failed_fill_keeps_the_app_s_value() {
        let all = select(
            &configured(|_| Some("/nonexistent/metrics.sock".into())),
            &json!({"module":"database","tab":"postgres"}),
        );
        let mut data = json!({"tab":"postgres","version":null,"gap":{"installed":null}});
        let before = data.clone();
        fill(&mut data, all.clone()).await.unwrap();
        assert_eq!(data, before);
        let mut other = json!({"tab":"garage"});
        assert!(fill(&mut other, all).await.is_err());
    }
}
