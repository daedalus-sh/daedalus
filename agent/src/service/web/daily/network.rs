//! Paired instant and range reads. Only the authorized tab's declared rows
//! can appear in a reply. Exporter jobs never become client query inputs.
use super::*;
use daedalus_queries::history::{Chart, Lines};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) enum Tab {
    Inbound,
    Outbound,
    Intercept,
}

impl Tab {
    pub(super) fn select(inputs: &Inputs, input: &Value) -> Option<(Self, PathBuf)> {
        [
            (Self::Inbound, &inputs.inbound),
            (Self::Outbound, &inputs.outbound),
            (Self::Intercept, &inputs.intercept),
        ]
        .into_iter()
        .find_map(|(tab, path)| {
            let path = path.as_ref()?;
            (input == &json!({"module":"network","tab":tab.id()})).then(|| (tab, path.clone()))
        })
    }
    fn id(self) -> &'static str {
        match self {
            Self::Inbound => "wireguard",
            Self::Outbound => "outbound",
            Self::Intercept => "intercept",
        }
    }
    pub(super) fn prefix(self) -> &'static str {
        match self {
            Self::Inbound => "inbound-",
            Self::Outbound => "outbound-",
            Self::Intercept => "intercept-",
        }
    }
    pub(super) async fn populate(self, data: &mut Value, path: PathBuf, time: Daily) -> Result<()> {
        ensure!(
            data["tab"] == self.id() && data["metricsState"] == "pending",
            "unexpected metrics tab"
        );
        let (summary, chart) = match self {
            Self::Inbound => {
                inbound::validate(data)?;
                (Summary::inbound(time), Chart::Inbound)
            }
            Self::Outbound => {
                let tunnels = data["tunnels"].as_array().context("missing tunnels")?;
                ensure!(
                    tunnels.len() <= 128
                        && tunnels.iter().all(|row| row["daily"] == json!([])
                            && row["up"].is_null()
                            && row["uptime7d"].is_null()),
                    "unexpected tunnel metrics"
                );
                if tunnels.is_empty() {
                    data.as_object_mut()
                        .context("invalid outbound tab")?
                        .remove("metricsState");
                    return Ok(());
                }
                (Summary::outbound(time), Chart::Outbound)
            }
            Self::Intercept => {
                ensure!(
                    data["hourly"] == json!([]) && data["day"].is_object(),
                    "unexpected intercept metrics"
                );
                (Summary::intercept(time), Chart::Intercept)
            }
        };
        let (now, (history_state, lines)) = tokio::join!(
            optional(Some(path.clone()), |socket| read_summary(socket, summary)),
            history::chart(&path, time, chart)
        );
        let (state, p) = now.expect("selected");
        data["metricsState"] = json!({"current":state,"history":history_state});
        data["metricsAsOf"] = json!(time.as_of());
        match self {
            Self::Inbound => inbound::project(data, time, p, lines),
            Self::Outbound => outbound(data, time, &p, &lines),
            Self::Intercept => intercept(data, time, &p, &lines),
        }
    }
}
fn fill_tenants(data: &mut Value, live: &BTreeMap<&str, f64>) -> Result<()> {
    for tenant in data["tenants"].as_array_mut().context("invalid tenants")? {
        let name = tenant["name"].as_str().context("missing tenant")?;
        tenant["up"] = json!(live.get(name).map(|v| *v == 1.));
    }
    Ok(())
}
fn outbound(data: &mut Value, time: Daily, p: &Projection, lines: &Lines) -> Result<()> {
    let live: BTreeMap<_, _> = p.bars("live").into_iter().collect();
    let vpn: BTreeMap<_, _> = p.bars("vpn").into_iter().collect();
    let week: BTreeMap<_, _> = p.bars("uptime").into_iter().collect();
    for row in data["tunnels"].as_array_mut().context("missing tunnels")? {
        let job = row
            .as_object_mut()
            .context("invalid tunnel")?
            .remove("metricsJob")
            .context("missing job")?;
        let job = job
            .as_str()
            .filter(|s| !s.is_empty())
            .context("invalid job")?;
        row["up"] = json!(vpn.get(job).map(|v| *v == 1.));
        row["uptime7d"] = json!(week.get(job));
        let mut days = Vec::new();
        for (i, value) in lines.get(job).into_iter().flatten().enumerate() {
            if let Some(v) = value {
                let t = time.as_of() - (14 - i as u64) * 86400;
                let date = Local
                    .timestamp_opt(t as i64, 0)
                    .single()
                    .context("invalid date")?
                    .date_naive();
                days.push(json!({"date":date.to_string(),"uptime":v}));
            }
        }
        row["daily"] = Value::Array(days);
        fill_tenants(row, &live)?;
    }
    Ok(())
}
fn intercept(data: &mut Value, time: Daily, p: &Projection, lines: &Lines) -> Result<()> {
    fill_tenants(data, &p.bars("live").into_iter().collect())?;
    for k in ["flows", "failed"] {
        data["day"][k] = json!(p.scalar(k).map(f64::round));
    }
    let mut hourly = Vec::new();
    data["firstDay"] = Value::Null;
    for (i, value) in lines.get("flows").into_iter().flatten().enumerate() {
        if let Some(v) = value {
            let t = time.as_of() - (24 - i as u64) * 3600;
            if hourly.is_empty() {
                let day = Local
                    .timestamp_opt(t as i64, 0)
                    .single()
                    .context("invalid hour")?;
                data["firstDay"] = json!(day.format("%m-%d").to_string());
            }
            let failed = lines
                .get("failed")
                .and_then(|l| l.get(i))
                .copied()
                .flatten()
                .unwrap_or_default();
            hourly.push(json!({"t":t,"flows":v.round(),"failed":failed.round()}));
        }
    }
    data["hourly"] = Value::Array(hourly);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn join_only_declared_jobs_and_strip_keys() {
        let time = Daily::now(1800000000).unwrap();
        let p=Summary::outbound(time).reply(br#"[{"field":"vpn","label":"a","value":1},{"field":"live","label":"private","value":0}]"#).unwrap();
        let mut data = json!({"tunnels":[{"metricsJob":"b","tenants":[]},{"metricsJob":"a","tenants":[{"name":"x"}]}]});
        let lines = Lines::from([("a".into(), vec![None, Some(0.5)])]);
        outbound(&mut data, time, &p, &lines).unwrap();
        assert!(data["tunnels"][0]["up"].is_null());
        assert_eq!(data["tunnels"][1]["up"], true);
        assert_eq!(data["tunnels"][1]["daily"][0]["uptime"], 0.5);
        assert!(!data.to_string().contains("metricsJob"));
        assert!(!data.to_string().contains("private"));
    }
    #[tokio::test]
    async fn empty_and_disabled() {
        let time = Daily::now(1800000000).unwrap();
        let mut data = json!({"metricsState":"pending","tab":"outbound","tunnels":[]});
        Tab::Outbound
            .populate(&mut data, "disabled".into(), time)
            .await
            .unwrap();
        assert!(data.get("metricsState").is_none());
        let mut data = json!({"metricsState":"pending","tab":"intercept","tenants":[],"day":{},"hourly":[],"rules":[1]});
        Tab::Intercept
            .populate(&mut data, "disabled".into(), time)
            .await
            .unwrap();
        assert_eq!(data["rules"], json!([1]));
        assert!(data["day"]["failed"].is_null());
    }
}
