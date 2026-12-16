//! Fixed tenant projections. Release and image readers retain version discovery.
use super::*;
use std::collections::BTreeMap;

fn column<'a>(p: &'a Projection, key: &str) -> BTreeMap<&'a str, f64> {
    p.bars(key).into_iter().collect()
}

pub(super) fn postgres(data: &mut Value, p: &Projection) {
    let [connections, hits, reads, commits, rollbacks, deadlocks] = [
        "backends",
        "hits",
        "reads",
        "commits",
        "rollbacks",
        "deadlocks",
    ]
    .map(|key| column(p, key));
    let mut size = 0.;
    let mut rows = Vec::new();
    for (name, bytes) in p.bars("sizeBytes") {
        if matches!(name, "template0" | "template1") {
            continue;
        }
        size += bytes;
        let cache = hits
            .get(name)
            .zip(reads.get(name))
            .and_then(|(h, r)| ((h + r) > 0.).then(|| h / (h + r) * 100.));
        rows.push(json!({"name":name,"sizeBytes":bytes,"connections":connections.get(name),"cacheHitPct":cache,
 "commits":commits.get(name),"rollbacks":rollbacks.get(name),"deadlocks":deadlocks.get(name)}));
    }
    data["databases"] = Value::Array(rows);
    data["up"] = json!(p.scalar("pgUp").map(|n| n == 1.));
    data["totals"]["sizeBytes"] = json!(size);
    for field in [
        "connections",
        "maxConnections",
        "longestTxSeconds",
        "locks",
        "tempBytes",
    ] {
        data["totals"][field] = json!(p.scalar(field));
    }
}

pub(super) fn garage(data: &mut Value, p: &Projection, time: Daily) -> Result<()> {
    let [objects, uploads, unfinished, quota, keys] = [
        "objects",
        "unfinishedUploads",
        "unfinishedBytes",
        "quotaBytes",
        "keys",
    ]
    .map(|key| column(p, key));
    let mut size = 0.;
    let mut count = 0.;
    let mut rows = Vec::new();
    for (name, bytes) in p.bars("bytes") {
        size += bytes;
        count += objects.get(name).copied().unwrap_or_default();
        rows.push(json!({"name":name,"bytes":bytes,"objects":objects.get(name),"unfinishedUploads":uploads.get(name),
 "unfinishedBytes":unfinished.get(name),"quotaBytes":quota.get(name),"keys":keys.get(name)}));
    }
    data["totals"]["bytes"] = json!(size);
    data["totals"]["objects"] = json!((!rows.is_empty()).then_some(count));
    data["buckets"] = Value::Array(rows);
    data["available"] = json!(p.scalar("available").map(|n| n >= 1.));
    data["bucketsAge"] = json!(p.scalar("stamp").map(|s| (time.as_of() as f64 - s).max(0.)));
    for field in [
        "diskAvail",
        "diskTotal",
        "requestsPerHour",
        "errorsPerHour",
        "erroredBlocks",
        "resyncQueue",
    ] {
        data["totals"][field] = json!(p.scalar(field));
    }
    let up = p.scalar("consoleUp");
    ensure!(data["console"].is_object(), "missing console metadata");
    if up.is_none() && data["console"]["version"].is_null() {
        data["console"] = Value::Null;
    } else {
        data["console"]["up"] = json!(up.map(|n| n >= 1.));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn templates_and_unknown_cache() {
        let time = Daily::now(1800000000).unwrap();
        let raw=br#"[{"field":"sizeBytes","label":"template1","value":100},{"field":"sizeBytes","label":"app","value":3},{"field":"sizeBytes","label":"postgres","value":8},{"field":"hits","label":"app","value":0},{"field":"reads","label":"app","value":0}]"#;
        let p = Summary::postgres(time).reply(raw).unwrap();
        assert!(Summary::garage(time).reply(raw).is_none());
        let mut data = json!({"totals":{}});
        postgres(&mut data, &p);
        assert_eq!(data["totals"]["sizeBytes"], 11.0);
        assert_eq!(data["databases"][0]["name"], "postgres");
        assert!(data["databases"][1]["cacheHitPct"].is_null());
    }
    #[tokio::test]
    async fn missing_monitoring_keeps_version_and_no_console() {
        let time = Daily::now(1800000000).unwrap();
        let mut data = json!({"tab":"garage","metricsState":"pending","version":"1.2","buckets":[],"console":{"version":null},"totals":{}});
        instant::Tab::Garage
            .populate(&mut data, "disabled".into(), time)
            .await
            .unwrap();
        assert!(data["console"].is_null());
        assert_eq!(data["metricsState"], "disabled");
        assert_eq!(data["version"], "1.2");
        assert!(data["totals"]["objects"].is_null());
        assert!(instant::Tab::Garage
            .populate(&mut data, "disabled".into(), time)
            .await
            .is_err());
    }
}
