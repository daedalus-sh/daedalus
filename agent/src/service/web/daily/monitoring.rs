//! Current monitoring data next to the existing target and release lookups.
use super::*;
use daedalus_queries::history::Lines;

fn ranked(p: &Projection, key: &str) -> Value {
    Value::Array(
        p.bars(key)
            .into_iter()
            .map(|(label, value)| json!({"label":label,"value":value}))
            .collect(),
    )
}
pub(super) fn metrics(
    data: &mut Value,
    time: Daily,
    p: &Projection,
    mut lines: Lines,
) -> Result<()> {
    for key in ["series", "samplesPerSec", "storageBytes"] {
        data[key] = json!(p.scalar(key));
    }
    data["retention"] = json!({
        "days":p.scalar("retention").map(|s|s/86400.),
        "oldestDays":p.scalar("oldest").map(|s|(time.as_of() as f64-s)/86400.)
    });
    data["slowestScrapes"] = ranked(p, "scrapes");
    data["seriesTrend"] = json!(lines.remove("seriesTrend").unwrap_or_default());
    Ok(())
}
pub(super) fn probes(data: &mut Value, p: &Projection) {
    for key in ["up", "down", "uptime24h"] {
        data[key] = json!(p.scalar(key));
    }
    let mut names: Vec<_> = p
        .bars("failing")
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    names.sort_unstable();
    data["failing"] = json!(names);
    data["slowest"] = ranked(p, "slowest");
    data["worst"] = Value::Array(
        p.bars("worst")
            .into_iter()
            .rev()
            .map(|(name, uptime)| json!({"name":name,"uptime":uptime}))
            .collect(),
    );
    let cert = p.bars("expiry").first().copied();
    data["cert"] = json!({"days":cert.map(|(_,s)|s/86400.),"host":cert.map(|(name,_)|name)});
}
pub(super) fn logs(data: &mut Value, p: &Projection) {
    data["ingestRate"] = json!(p.scalar("ingestRate"));
    for key in [
        "lagSeconds",
        "sentPerSec",
        "journalPerSec",
        "filteredPerSec",
        "dropped24h",
        "retries24h",
    ] {
        data["ship"][key] = json!(p.scalar(key));
    }
    data["ship"]["configOk"] = json!(p.scalar("configOk").map(|n| n >= 1.));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expired_cert_and_repeated_display_names() {
        let time = Daily::now(1800000000).unwrap();
        let raw=br#"[{"field":"expiry","label":"a","value":-86400},{"field":"worst","label":"duplicate","value":99},{"field":"worst","label":"duplicate","value":73}]"#;
        let p = Summary::probes(time).reply(raw).unwrap();
        assert!(Summary::metrics(time).reply(raw).is_none());
        let mut data = json!({});
        probes(&mut data, &p);
        assert_eq!(data["worst"][0]["uptime"], 73.);
        assert_eq!(data["cert"]["days"], -1.);
        assert!(data["up"].is_null());
    }
    #[test]
    fn unavailable_shipping_preserves_loki() {
        let mut data = json!({"lines1h":5,"ship":{}});
        logs(&mut data, &Projection::default());
        assert_eq!(data["lines1h"], 5);
        assert!(data["ship"]["configOk"].is_null());
    }
}
