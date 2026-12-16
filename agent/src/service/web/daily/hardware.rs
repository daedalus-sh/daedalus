//! Join exporter labels by chip AND sensor. No fixed motherboard or CPU model.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn populate(data: &mut Value, p: &Projection) {
    let names: BTreeMap<_, _> = p.sensor_labels().collect();
    let fans = p.sensors("fan").collect::<Vec<_>>();
    let volts = p.sensors("voltage").collect::<Vec<_>>();
    // Only chips which also expose board telemetry contribute temperatures.
    // A standalone drive or CPU temperature is not evidence of a board sensor.
    let boards: BTreeSet<_> = fans
        .iter()
        .chain(&volts)
        .map(|((chip, _), _)| *chip)
        .collect();
    let mut packages = Vec::new();
    let mut temps = Vec::new();
    for (key, value) in p.sensors("temperature") {
        let label = names.get(&key).copied().unwrap_or(key.1);
        if label.starts_with("Package id ") || label == "Tdie" {
            packages.push(value);
        } else if boards.contains(key.0) {
            temps.push((label, value));
        }
    }
    temps.sort_by(|a, b| b.1.total_cmp(&a.1));
    data["temps"] = Value::Array(
        temps
            .into_iter()
            .map(|(label, value)| json!({"label":label,"value":value}))
            .collect(),
    );
    data["fans"] = Value::Array(
        fans.into_iter()
            .map(|(key, rpm)| {
                let label = names.get(&key).copied().unwrap_or(key.1);
                json!({"label":label,"rpm":rpm})
            })
            .collect(),
    );
    data["volts"] = Value::Array(
        volts
            .into_iter()
            .map(|(key, value)| {
                let label = names.get(&key).copied().unwrap_or(key.1);
                json!({"label":label,"value":value})
            })
            .collect(),
    );
    let busiest = p
        .bars("engine")
        .first()
        .map(|(name, pct)| json!({"name":name,"pct":pct}));
    data["gpu"] = json!({
        "powerWatts":p.scalar("gpuWatts"),"packageWatts":p.scalar("packageWatts"),
        "frequencyMhz":p.scalar("gpuMHz"),"clients":p.scalar("clients"),"busiestEngine":busiest
    });
    data["cpu"] = json!({
        "tempC":packages.into_iter().reduce(f64::max),
        "usagePct":p.scalar("cpuPct"),"frequencyMhz":p.scalar("cpuMHz")
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_zero_fans_signed_rails_and_separate_chips() {
        let q = Summary::build(Daily::now(1800000000).unwrap());
        let rows = br#"[
          {"field":"sensorLabel","chip":"b","label":"temp1","title":"Main","value":1},
          {"field":"sensorLabel","chip":"p","label":"temp1","title":"Package id 1","value":1},
          {"field":"fan","chip":"b","label":"fan2","value":0},
          {"field":"voltage","chip":"b","label":"in0","value":-5},
          {"field":"temperature","chip":"b","label":"temp1","value":22},
          {"field":"temperature","chip":"p","label":"temp1","value":55},
          {"field":"temperature","chip":"d","label":"temp1","value":30}
        ]"#;
        let mut data = json!({});
        populate(&mut data, &q.reply(rows).unwrap());
        assert_eq!(data["temps"], json!([{"label":"Main","value":22.0}]));
        assert_eq!(data["fans"][0]["rpm"], 0.);
        assert_eq!(data["volts"][0]["value"], -5.);
        assert_eq!(data["cpu"]["tempC"], 55.);
        assert!(data["gpu"]["busiestEngine"].is_null());
        assert!(q
            .reply(br#"[{"field":"clients","chip":"p","value":1}]"#)
            .is_none());
    }
}
