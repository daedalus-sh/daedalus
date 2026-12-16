//! Resolve the authorized record before sending a bounded app name to the
//! reader. An absent record or disabled database must not cause any query.
use super::*;
use daedalus_queries::{
    history::{Chart, Lines},
    scope::Name,
};

#[derive(Clone, Copy)]
pub(super) enum Target {
    Overview(Name),
    Database(Name),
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
            "overview" => Some((&inputs.app_overview, Self::Overview(name))),
            "database" => Some((&inputs.app_database, Self::Database(name))),
            _ => None,
        }
    }
    pub(super) fn prefix(&self) -> &'static str {
        match self {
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
        let postgres = meta["postgres"]
            .as_bool()
            .context("missing database binding")?;
        let name = match self {
            Self::Overview(n) | Self::Database(n) => n,
        };
        ensure!(
            meta["name"] == name.label() && data["metricsState"] == "pending",
            "unrelated app"
        );
        let (summary, chart) = match self {
            Self::Overview(_) => {
                ensure!(
                    data["kind"] == "overview"
                        && data["resources"]
                            == resources::gauges("app", &Projection::default(), &Lines::new())
                        && data["dbSize"].is_null(),
                    "unexpected overview"
                );
                (Summary::app(time, name, postgres), Chart::App(name))
            }
            Self::Database(_) => {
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
            }
        };
        let (now, (history_state, lines)) = tokio::join!(
            optional(Some(path.clone()), |socket| read_summary(socket, summary)),
            history::chart(&path, time, chart)
        );
        let (state, p) = now.context("missing app input")?;
        data["metricsAsOf"] = json!(time.as_of());
        data["metricsState"] = json!({"current":state,"history":history_state});
        match self {
            Self::Overview(_) => {
                data["resources"] = resources::gauges("app", &p, &lines);
                data["dbSize"] = json!(p.scalar("dbSize"));
            }
            Self::Database(_) => data["database"] = database(&p, &lines),
        }
        Ok(data)
    }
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
    async fn reject_crossed_records_and_skip_undeclared_databases() {
        let t = Daily::now(1800000000).unwrap();
        let target = Target::Database(Name::parse("foo").unwrap());
        let missing = json!({"kind":"settings"});
        assert_eq!(
            target
                .populate(missing.clone(), "invalid".into(), t)
                .await
                .unwrap(),
            missing
        );
        let mut data = json!({"kind":"database","database":database(&Projection::default(),&Lines::new()),"metricsScope":{"name":"wrong","postgres":false},"metricsState":"pending"});
        assert!(target
            .populate(data.clone(), "invalid".into(), t)
            .await
            .is_err());
        data["metricsScope"]["name"] = json!("foo");
        let answer = target.populate(data, "invalid".into(), t).await.unwrap();
        assert_eq!(answer["metricsState"]["current"], "disabled");
        assert!(answer.get("metricsScope").is_none());
        assert!(answer.get("metricsAsOf").is_none());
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
