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

#[cfg(test)]
mod tests {
    use super::*;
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
