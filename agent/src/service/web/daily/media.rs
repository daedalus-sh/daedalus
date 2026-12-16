use super::*;
use daedalus_queries::loki::media::{Page, Query, Report};

pub(super) async fn populate(
    page: Page,
    data: &mut Value,
    path: PathBuf,
    time: Daily,
) -> Result<()> {
    let d = match page {
        Page::Cleanup => data,
        Page::Wanted => &mut data["recyclarr"],
    };
    ensure!(
        d["logState"] == "pending"
            && d["days"] == 7
            && match page {
                Page::Cleanup =>
                    d["cleanuparr"].is_object()
                        && d["janitorr"]["schedules"] == json!([])
                        && d["janitorr"]["wouldDelete"].is_null()
                        && ["removed", "blocked", "searches"]
                            .iter()
                            .all(|k| d["cleanuparr"][*k].is_null()),
                Page::Wanted =>
                    d["lastRun"].is_null() && d["errors"].is_null() && d["synced"] == json!([]),
            },
        "unexpected media log inputs"
    );
    let q = Query::new(page, time);
    d["logAsOf"] = json!(time.as_of());
    if path == Path::new("disabled") {
        d["logState"] = json!("disabled");
        return Ok(());
    }
    let Some(report) = loki::request(path, q.encode())
        .await
        .and_then(|b| q.parse(&b))
    else {
        d["logState"] = json!("unavailable");
        return Ok(());
    };
    d["logState"] = json!("available");
    match report {
        Report::Cleanup { counts, schedules } => {
            for (key, v) in ["removed", "blocked", "searches"].into_iter().zip(counts) {
                d["cleanuparr"][key] = json!(v)
            }
            d["janitorr"]["wouldDelete"] = json!(counts[3]);
            d["janitorr"]["schedules"] = Value::Array(
                ["Tag", "Episode"]
                    .into_iter()
                    .zip(schedules)
                    .filter_map(|(name, s)| Some(json!({"name":name,"enabled":s?})))
                    .collect(),
            );
        }
        Report::Wanted {
            last,
            errors,
            synced,
        } => {
            d["errors"] = json!(errors);
            d["lastRun"] = json!(last);
            d["synced"] = json!(synced);
        }
    }
    Ok(())
}
