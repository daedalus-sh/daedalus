//! Resolve the authorized record before sending a bounded app name to the
//! reader. An absent record or disabled database must not cause any query.
use super::*;
use daedalus_queries::{
    history::{Chart, Lines},
    scope::Name,
};

#[derive(Clone)]
pub(super) enum Target {
    Volume(Name, Option<PathBuf>),
    Access(Name, String),
    Activity(Name),
    Overview(Name),
    Database(Name),
    Vpn(Name),
}
impl Target {
    pub(super) fn select<'a>(
        inputs: &'a Inputs,
        input: &Value,
    ) -> Option<(&'a Option<PathBuf>, Self)> {
        if input.as_object()?.len() != 3
            || !matches!(input["accessWindow"].as_str()?, "24h" | "7d" | "30d")
        {
            return None;
        }
        let name = Name::parse(input["name"].as_str()?)?;
        match input["tab"].as_str()? {
            "vpn" => Some((&inputs.app_vpn, Self::Vpn(name))),
            "access" => Some((
                &inputs.app_access,
                Self::Access(name, input["accessWindow"].as_str()?.into()),
            )),
            "deployments" => Some((&inputs.app_activity, Self::Activity(name))),
            "overview" if inputs.app_volume.is_some() => Some((
                &inputs.app_volume,
                Self::Volume(name, inputs.app_overview.clone()),
            )),
            "overview" => Some((&inputs.app_overview, Self::Overview(name))),
            "database" => Some((&inputs.app_database, Self::Database(name))),
            _ => None,
        }
    }
    pub(super) fn prefix(&self) -> &'static str {
        match self {
            Self::Vpn(_) => "app-vpn-",
            Self::Volume(_, Some(_)) => "app-complete-",
            Self::Volume(_, None) => "app-volume-",
            Self::Access(..) => "app-access-",
            Self::Activity(_) => "app-activity-",
            Self::Overview(_) => "app-overview-",
            Self::Database(_) => "app-database-",
        }
    }
    pub(super) async fn populate(
        self,
        mut data: Value,
        path: PathBuf,
        time: Daily,
    ) -> Result<Value> {
        if data == json!({"kind":"settings"}) {
            return Ok(data);
        }
        let meta = data
            .as_object_mut()
            .and_then(|m| m.remove("metricsScope"))
            .context("missing app record")?;
        let (name, overview, path) = match self {
            Self::Access(name, window) => {
                return access(data, meta, name, path, time, &window).await
            }
            Self::Activity(name) => {
                logs(&mut data, &meta, name, path, time, true).await?;
                return Ok(data);
            }
            Self::Volume(name, metrics) => {
                logs(&mut data, &meta, name, path, time, false).await?;
                let Some(metrics) = metrics else {
                    return Ok(data);
                };
                (name, true, metrics)
            }
            Self::Vpn(name) => return vpn(data, path, time, name, meta).await,
            Self::Overview(name) => (name, true, path),
            Self::Database(name) => (name, false, path),
        };
        let postgres = meta["postgres"]
            .as_bool()
            .context("missing database binding")?;

        ensure!(
            meta["name"] == name.label() && data["metricsState"] == "pending",
            "unrelated app"
        );
        let (summary, chart) = if overview {
            ensure!(pending_overview(&data), "unexpected overview");
            (Summary::app(time, name, postgres), Chart::App(name))
        } else {
            ensure!(
                data["kind"] == "database"
                    && data["database"] == database(&Projection::default(), &Lines::new()),
                "unexpected app database"
            );
            if !postgres {
                data["metricsState"] = json!({"current":"disabled","history":"disabled"});
                return Ok(data);
            }
            (Summary::app_db(time, name), Chart::AppDb(name))
        };
        let (now, (history_state, lines)) = tokio::join!(
            optional(Some(path.clone()), |socket| read_summary(socket, summary)),
            history::chart(&path, time, chart)
        );
        let (state, p) = now.context("missing app input")?;
        data["metricsAsOf"] = json!(time.as_of());
        data["metricsState"] = json!({"current":state,"history":history_state});
        if overview {
            data["resources"] = resources::gauges("app", &p, &lines);
            data["dbSize"] = json!(p.scalar("dbSize"));
        } else {
            data["database"] = database(&p, &lines);
        }
        Ok(data)
    }
}

async fn access(
    mut data: Value,
    meta: Value,
    name: Name,
    path: PathBuf,
    time: Daily,
    window: &str,
) -> Result<Value> {
    use daedalus_queries::loki::access::{Query, LIMIT as ACCESS_LIMIT};
    ensure!(
        meta["name"] == name.label()
            && data["kind"] == "access"
            && data["logState"] == "pending"
            && data["access"]["window"] == window
            && data["access"]["available"] == false,
        "unrelated access record"
    );
    let host = meta.get("host").context("missing publication")?;
    data["logAsOf"] = json!(time.as_of());
    if host.is_null() || path == Path::new("disabled") {
        data["logState"] = json!("disabled");
        return Ok(data);
    }
    let host = host.as_str().context("invalid publication")?;
    let q = Query::new(name, time, window).context("invalid access window")?;
    let report = timeout(
        Duration::from_secs(12),
        read_fixed(path, q.encode(), ACCESS_LIMIT),
    )
    .await
    .ok()
    .and_then(Result::ok)
    .and_then(|wire| q.parse(&wire, host));
    let Some(report) = report else {
        data["logState"] = json!("unavailable");
        return Ok(data);
    };
    let mut result = serde_json::to_value(report)?;
    let today = Local
        .timestamp_opt(time.as_of() as i64, 0)
        .single()
        .context("reference time")?
        .date_naive();
    for row in result["recentRejects"].as_array_mut().context("rejects")? {
        let ms = row
            .as_object_mut()
            .and_then(|v| v.remove("ms"))
            .and_then(|v| v.as_i64())
            .context("timestamp")?;
        let dt = Local
            .timestamp_millis_opt(ms)
            .single()
            .context("reject timestamp")?;
        let pattern = if dt.date_naive() == today {
            "%H:%M:%S%.3f"
        } else {
            "%b %d %H:%M:%S"
        };
        row["at"] = json!(dt.format(pattern).to_string());
        row["ts"] = json!(dt
            .to_utc()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
        if row["ip"] == "" {
            row["ip"] = json!("—");
        }
    }
    data["logState"] = json!("available");
    data["access"] = result;
    Ok(data)
}

async fn logs(
    data: &mut Value,
    meta: &Value,
    name: Name,
    path: PathBuf,
    time: Daily,
    events: bool,
) -> Result<()> {
    use daedalus_queries::loki::apps::{Query, Report, LIMIT as LOG_LIMIT};
    ensure!(
        meta["name"] == name.label()
            && data["logState"] == "pending"
            && if events {
                data["kind"] == "deployments" && data["activity"] == json!([])
            } else {
                data["kind"] == "overview" && data.get("logs1h") == Some(&Value::Null)
            },
        "unrelated app logs"
    );
    let q = Query::new(name, time, events);
    let disabled = path == Path::new("disabled");
    let report = if disabled {
        None
    } else {
        timeout(
            Duration::from_secs(3),
            read_fixed(path, q.encode(), LOG_LIMIT),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|wire| q.parse(&wire))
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
        Some(Report::Volume(n)) => data["logs1h"] = json!(n),
        Some(Report::Activity(rows)) => {
            let today = Local
                .timestamp_opt(time.as_of() as i64, 0)
                .single()
                .context("reference time")?
                .date_naive();
            let mut out = Vec::new();
            for (at, line) in rows {
                let dt = Local
                    .timestamp_millis_opt(at as i64)
                    .single()
                    .context("activity timestamp")?;
                let pattern = if dt.date_naive() == today {
                    "%H:%M:%S%.3f"
                } else {
                    "%b %d %H:%M:%S"
                };
                out.push(json!({"ts":dt.to_utc().to_rfc3339_opts(chrono::SecondsFormat::Millis,true),"at":dt.format(pattern).to_string(),"line":line}));
            }
            data["activity"] = Value::Array(out);
        }
        None => {}
    }
    Ok(())
}

async fn vpn(
    mut data: Value,
    path: PathBuf,
    time: Daily,
    name: Name,
    meta: Value,
) -> Result<Value> {
    use daedalus_queries::vpn::{Query, View, LIMIT};
    ensure!(
        meta["name"] == name.label()
            && data["kind"] == "vpn"
            && data["metricsState"] == "pending"
            && data["vpn"] == json!(View::default()),
        "unrelated VPN"
    );
    if !meta["configured"]
        .as_bool()
        .context("missing VPN binding")?
    {
        data["metricsState"] = json!({"current":"disabled","history":"disabled"});
        return Ok(data);
    }
    let read = |history| {
        let q = Query::new(name, time, history);
        optional(Some(path.clone()), move |socket| async move {
            let body = read_fixed(socket, name.frame(q.header()), LIMIT).await?;
            q.reply(&body).context("invalid VPN projection")
        })
    };
    let (now, chart) = tokio::join!(read(false), read(true));
    let (current, mut view) = now.context("missing tunnel")?;
    let (history, points) = chart.context("missing history")?;
    view.history = points.history;
    data["vpn"] = json!(view);
    data["metricsAsOf"] = json!(time.as_of());
    data["metricsState"] = json!({"current":current,"history":history});
    Ok(data)
}
/// The overview as Node and the controller's handler both leave it: every
/// figure still the empty one (`NO_RESOURCES`), to be filled here.
fn pending_overview(data: &Value) -> bool {
    data["kind"] == "overview"
        && data["resources"] == resources::gauges("app", &Projection::default(), &Lines::new())
        && data["dbSize"].is_null()
}
fn database(p: &Projection, lines: &Lines) -> Value {
    let ratio = |first, second| {
        let value = p.scalar(first)?;
        let total = value + p.scalar(second)?;
        (total > 0.).then_some(value / total * 100.)
    };
    let mut db = json!({
       "rollbackPct":ratio("rollbacksPerSec","commitsPerSec"),
       "cacheHitPct":ratio("cacheHit","cacheRead"),
       "sizeTrend":lines.get("sizeTrend").cloned().unwrap_or_default(),
       "tuples":{},
       "cluster":p.bars("cluster").into_iter().map(|(label,value)|json!({"label":label,"value":value})).collect::<Vec<_>>()
    });
    for key in [
        "sizeBytes",
        "connections",
        "maxConnections",
        "connectionLimit",
        "commitsPerSec",
        "rollbacksPerSec",
        "deadlocks",
        "tempBytes",
    ] {
        db[key] = json!(p.scalar(key));
    }
    for key in ["fetched", "inserted", "updated", "deleted"] {
        db["tuples"][key] = json!(p.scalar(key));
    }
    db
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn unpublished_app_never_queries_access() {
        let t = Daily::now(1800000000).unwrap();
        let target = Target::Access(Name::parse("demo").unwrap(), "7d".into());
        let mut data = json!({"kind":"access","access":{"available":false,"window":"7d"},"logState":"pending","metricsScope":{"name":"other","host":null}});
        assert!(target
            .clone()
            .populate(data.clone(), "invalid".into(), t)
            .await
            .is_err());
        data["metricsScope"]["name"] = json!("demo");
        let result = target.populate(data, "invalid".into(), t).await.unwrap();
        assert_eq!(result["logState"], "disabled");
        assert!(result.get("metricsScope").is_none());
    }
    #[tokio::test]
    async fn app_log_challenge_never_accepts_another_record() {
        let t = Daily::now(1800000000).unwrap();
        let target = Target::Activity(Name::parse("demo").unwrap());
        let mut data = json!({"kind":"deployments","logState":"pending","metricsScope":{"name":"other"},"activity":[]});
        assert!(target
            .clone()
            .populate(data.clone(), "disabled".into(), t)
            .await
            .is_err());
        data["metricsScope"]["name"] = json!("demo");
        let result = target.populate(data, "disabled".into(), t).await.unwrap();
        assert_eq!(result["logState"], "disabled");
        assert!(result.get("metricsScope").is_none());
    }
    #[tokio::test]
    async fn reject_crossed_records_and_skip_undeclared_databases() {
        let t = Daily::now(1800000000).unwrap();
        let target = Target::Database(Name::parse("foo").unwrap());
        let missing = json!({"kind":"settings"});
        assert_eq!(
            target
                .clone()
                .populate(missing.clone(), "invalid".into(), t)
                .await
                .unwrap(),
            missing
        );
        let mut data = json!({"kind":"database","database":database(&Projection::default(),&Lines::new()),"metricsScope":{"name":"wrong","postgres":false},"metricsState":"pending"});
        assert!(target
            .clone()
            .populate(data.clone(), "invalid".into(), t)
            .await
            .is_err());
        data["metricsScope"]["name"] = json!("foo");
        let answer = target.populate(data, "invalid".into(), t).await.unwrap();
        assert_eq!(answer["metricsState"]["current"], "disabled");
        assert!(answer.get("metricsScope").is_none());
        assert!(answer.get("metricsAsOf").is_none());
    }
    /// The controller's own `registry.app_tab` answers the overview and the
    /// database tab with the empty figures these checks expect. On
    /// 2026-12-21 its gauges were `{value, limit, trend}` where Node's are
    /// `{used, limit, spark}`: every app overview failed "unexpected
    /// overview" and the browser saw a bare 502.
    #[test]
    fn the_handler_s_empty_figures_are_the_ones_the_composer_fills() {
        use super::super::super::deploy::tab;
        let overview = json!({
            "kind": "overview",
            "metricsState": "pending",
            "metricsScope": {"name": "demo", "postgres": true},
            "resources": tab::no_resources().value(),
            "dbSize": null,
        });
        assert!(pending_overview(&overview));
        assert_eq!(
            tab::no_database().value(),
            database(&Projection::default(), &Lines::new())
        );
        let mut node = overview.clone();
        node["resources"]["cpu"] = json!({"value": null, "limit": null, "trend": []});
        assert!(!pending_overview(&node));
    }
    #[test]
    fn idle_is_not_zero_percent_and_unlimited_is_not_missing() {
        let q = Summary::app_db(
            Daily::now(1800000000).unwrap(),
            Name::parse("demo").unwrap(),
        );
        let p=q.reply(br#"[{"field":"connectionLimit","value":-1},{"field":"commitsPerSec","value":0},{"field":"rollbacksPerSec","value":0}]"#).unwrap();
        let db = database(&p, &Lines::new());
        assert_eq!(db["connectionLimit"], -1.);
        assert!(db["rollbackPct"].is_null());
    }
}
