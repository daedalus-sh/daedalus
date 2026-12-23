//! Join metrics only to this tab's authorized hardware snapshot.
use super::*;
use std::collections::BTreeMap;

fn bars(rows: &[(&str, f64)]) -> Value {
    Value::Array(
        rows.iter()
            .take(10)
            .map(|(label, value)| json!({"label":label,"value":value}))
            .collect(),
    )
}
pub(super) fn memory(data: &mut Value, p: &Projection) {
    let diff = |a, b| {
        p.scalar(a)
            .zip(p.scalar(b))
            .map(|(total, free)| total - free)
    };
    for key in ["total", "available", "cached", "dirty", "oomKills"] {
        data[key] = json!(p.scalar(key));
    }
    data["used"] = json!(diff("total", "available"));
    data["arc"] = json!({"size":p.scalar("arcSize"),"max":p.scalar("arcMax"),"min":p.scalar("arcMin"),"hitRate":p.scalar("hitRate")});
    data["zram"] = json!({"total":p.scalar("swapTotal"),"used":diff("swapTotal","swapFree")});
    let usage = p.bars("usage");
    data["topMemory"] = bars(&usage);
    data["oomKilled"] = bars(&p.bars("killed"));
    let by_name: BTreeMap<_, _> = usage.into_iter().collect();
    let mut limits = p.bars("limit");
    limits.sort_by(|a, b| a.1.total_cmp(&b.1));
    data["uncapped"] = json!(p
        .scalar("containers")
        .filter(|n| *n >= limits.len() as f64)
        .map(|n| n - limits.len() as f64));
    data["capped"]=Value::Array(limits.into_iter().map(|(name,limit)|json!({"name":name,"limitBytes":limit,"usageBytes":by_name.get(name)})).collect());
}

pub(super) fn disks(data: &mut Value, p: &Projection) -> Result<()> {
    let [reads, writes, util] = ["readBytes", "writtenBytes", "utilPct"]
        .map(|key| p.bars(key).into_iter().collect::<BTreeMap<_, _>>());
    let mut rows = Vec::new();
    for disk in data["disks"].as_array().context("missing disk list")? {
        let device = disk["device"].as_str().context("missing device")?;
        rows.push(json!({"device":device,"readBytes":reads.get(device),"writtenBytes":writes.get(device),"utilPct":util.get(device)}));
    }
    data["io"] = Value::Array(rows);
    data["smartdActive"] = json!(p.scalar("smartd").map(|v| v == 1.));
    Ok(())
}

pub(super) fn host(
    data: &mut Value,
    p: &Projection,
    mut lines: daedalus_queries::history::Lines,
) -> Result<()> {
    for key in ["cpuPct", "uptimeSeconds", "cores", "failedUnits"] {
        data[key] = json!(p.scalar(key));
    }
    data["load"] = json!({"m1":p.scalar("m1"),"m5":p.scalar("m5"),"m15":p.scalar("m15")});
    data["pressure"] =
        json!({"cpu":p.scalar("cpuWait"),"io":p.scalar("ioWait"),"memory":p.scalar("memoryWait")});
    let up = p.bars("live");
    let down: Vec<_> = up
        .iter()
        .filter_map(|&(name, state)| (state != 1.).then_some(name))
        .collect();
    data["containers"] = json!({"total":(!up.is_empty()).then_some(up.len()),"down":down});
    let mut temps = Vec::new();
    for (label, value) in p.bars("thermal") {
        let (chip, sensor) = label.split_once('/').context("invalid chip and sensor")?;
        let chip = chip
            .strip_prefix("platform_")
            .unwrap_or(chip)
            .replace('_', " ");
        temps.push(json!({"label":format!("{chip} {sensor}"),"value":value}));
    }
    data["temps"] = Value::Array(temps);
    data["cpuSpark"] = json!(lines.remove("cpuSpark").unwrap_or_default());
    Ok(())
}

// ── the box's vitals, for a door that is not the tab ────────────────────────

/// The metrics reader a tab's route names (`DAEDALUS_<NAME>_SOCKET`).
fn reader(name: &str) -> Result<PathBuf> {
    std::env::var_os(format!("DAEDALUS_{name}_SOCKET"))
        .map(PathBuf::from)
        .context("missing metrics reader")
}

/// Server › Overview's metrics, as its tab fills them from the controller's
/// reader: the current values and the processor's six hours. The phone's
/// overview and the box's page read these (views.ts `hostSection`); the
/// host snapshot's part (failed units, generations) is the caller's.
pub(in crate::service::web) async fn host_vitals(time: Daily) -> Result<Value> {
    let mut data = json!({
        "metricsState": "pending",
        "cpuPct": null,
        "cpuSpark": [],
        "cores": null,
        "load": {"m1": null, "m5": null, "m15": null},
        "uptimeSeconds": null,
        "temps": [],
        "pressure": {"cpu": null, "io": null, "memory": null},
        "containers": {"total": null, "down": []},
        "failedUnits": null,
        "controller": {},
    });
    paired::Tab::Host
        .populate(&mut data, reader("HOST_METRICS")?, time)
        .await?;
    Ok(data)
}

/// Server › System › Memory's metrics, as its tab fills them (views.ts
/// `memorySection`).
pub(in crate::service::web) async fn memory_vitals(time: Daily) -> Result<Value> {
    let mut data = json!({
        "metricsState": "pending",
        "total": null,
        "used": null,
        "available": null,
        "cached": null,
        "dirty": null,
        "arc": {"size": null, "max": null, "min": null, "hitRate": null},
        "zram": {"used": null, "total": null},
        "topMemory": [],
        "capped": [],
        "uncapped": null,
        "oomKills": null,
        "oomKilled": [],
    });
    instant::Tab::Memory
        .populate(&mut data, reader("MEMORY")?, time)
        .await?;
    Ok(data)
}

/// An approved node's processor over six hours from the controller's node
/// reader, as `machine.report`'s page fills it (`direct.rs`); none for an id
/// the reader cannot scope or without the reader.
pub(in crate::service::web) async fn node_cpu(id: &str, time: Daily) -> Value {
    let (Ok(path), Some(name)) = (reader("NODE_CPU"), daedalus_queries::scope::Name::node(id))
    else {
        return json!([]);
    };
    let (_, mut lines) =
        history::chart(&path, time, daedalus_queries::history::Chart::Node(name)).await;
    json!(lines.remove("cpu").unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_sensors_and_scope() {
        let q = Summary::host(Daily::now(1800000000).unwrap());
        assert!(q
            .reply(br#"[{"field":"thermal","label":"missing","value":8}]"#)
            .is_none());
        let p=q.reply(br#"[{"field":"thermal","label":"platform_chip_3/temp2","value":8},{"field":"live","label":"offline","value":0}]"#).unwrap();
        let mut data = json!({});
        host(&mut data, &p, Default::default()).unwrap();
        assert_eq!(data["temps"][0]["label"], "chip 3 temp2");
        assert_eq!(data["containers"]["down"], json!(["offline"]));
        assert!(data["cpuPct"].is_null());
    }
    #[tokio::test]
    async fn host_without_monitoring() {
        let mut data = json!({"tab":"host","controller":{"reachable":true},"cpuSpark":[],"temps":[],"metricsState":"pending"});
        paired::Tab::Host
            .populate(
                &mut data,
                "disabled".into(),
                Daily::now(1800000000).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            data["metricsState"],
            json!({"current":"disabled","history":"disabled"})
        );
        assert!(data["containers"]["total"].is_null());
        assert_eq!(data["controller"]["reachable"], true);
    }
    #[test]
    fn ranks_usage_and_keeps_unknowns() {
        let time = Daily::now(1800000000).unwrap();
        let q = Summary::memory(time);
        let mut rows: Vec<_> = (0..12)
            .map(|i| json!({"field":"usage","label":i.to_string(),"value":i}))
            .collect();
        rows.push(json!({"field":"limit","label":"missing","value":42}));
        let bytes = serde_json::to_vec(&rows).unwrap();
        let p = Summary::decode(q.encode(), time.as_of())
            .unwrap()
            .reply(&bytes)
            .unwrap();
        assert!(Summary::disks(time).reply(&bytes).is_none());
        let mut data = json!({});
        memory(&mut data, &p);
        assert_eq!(data["topMemory"].as_array().unwrap().len(), 10);
        assert_eq!(data["topMemory"][0]["label"], "11");
        assert!(data["oomKills"].is_null() && data["capped"][0]["usageBytes"].is_null());
        assert!(data["used"].is_null() && data["uncapped"].is_null());
    }
    #[test]
    fn disk_order_and_scope_come_from_facts() {
        let q = Summary::disks(Daily::now(1800000000).unwrap());
        let p=q.reply(br#"[{"field":"smartd","value":0},{"field":"readBytes","label":"hidden","value":10},{"field":"readBytes","label":"a","value":1}]"#).unwrap();
        let mut data = json!({"disks":[{"device":"b"},{"device":"a"}]});
        disks(&mut data, &p).unwrap();
        assert_eq!(data["io"].as_array().unwrap().len(), 2);
        assert!(data["io"][0]["readBytes"].is_null());
        assert_eq!(data["io"][1]["readBytes"], 1.);
        assert_eq!(data["smartdActive"], false);
    }
}
