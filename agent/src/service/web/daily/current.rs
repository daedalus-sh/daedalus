//! Network overview values. Preserve separately selected history and service inputs.
use super::*;
use std::collections::BTreeMap;

pub(super) async fn populate(data: &mut Value, path: PathBuf, time: Daily) -> Result<()> {
    ensure!(
        data["currentState"] == "pending"
            && data["line"].is_object()
            && data["wire"].is_object()
            && data["proxy"].is_object()
            && data["services"] == json!([])
            && data["hops"].as_array().is_some_and(|h| h.len() == 2
                && h[0]["id"] == "gateway"
                && h[1]["id"] == "internet"),
        "unexpected current input"
    );
    let (state, p) = optional(Some(path), |socket| {
        read_summary(socket, Summary::general(time))
    })
    .await
    .expect("selected");
    data["currentAsOf"] = json!(time.as_of());
    data["currentState"] = json!(state);
    project(data, p);
    Ok(())
}

fn project(data: &mut Value, p: Projection) {
    for name in ["down", "up", "ping"] {
        data["line"][name] = json!(p.scalar(name));
    }
    for name in ["inMbps", "outMbps", "inDay", "outDay", "linkMbps"] {
        data["wire"][name] = json!(p.scalar(name));
    }
    data["proxy"]["rpm"] = json!(p.scalar("proxyRpm"));
    for (i, key) in ["gateway", "internet"].into_iter().enumerate() {
        let find = |field: &str| {
            p.bars(field)
                .into_iter()
                .find(|(id, _)| *id == key)
                .map(|(_, v)| v)
        };
        data["hops"][i]["up"] = json!(find("hopUp").map(|n| n == 1.));
        data["hops"][i]["rttMs"] = json!(find("hopRtt").filter(|v| *v > 0.));
    }
    let mut totals = BTreeMap::new();
    for (i, field) in ["incoming", "outgoing"].into_iter().enumerate() {
        for (name, value) in p.bars(field) {
            totals.entry(name).or_insert([0., 0.])[i] = value;
        }
    }
    let mut rows: Vec<_> = totals
        .into_iter()
        .filter(|(_, v)| v[0] + v[1] > 0.)
        .collect();
    rows.sort_by(|(_, a), (_, b)| (b[0] + b[1]).total_cmp(&(a[0] + a[1])));
    data["services"] = Value::Array(
        rows.into_iter()
            .map(|(name, [rx, tx])| json!({"name":name,"in":rx,"out":tx}))
            .collect(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_hops_and_unidirectional_traffic() {
        let p = Summary::general(Daily::now(1800000000).unwrap())
            .reply(
                br#"[
            {"field":"incoming","label":"a","value":4},
            {"field":"outgoing","label":"b","value":8},
            {"field":"hopUp","label":"internet","value":0}
        ]"#,
            )
            .unwrap();
        let mut data =
            json!({"line":{"downHistory":[1]},"wire":{},"proxy":{"routers":1},"hops":[{},{}]});
        project(&mut data, p);
        assert_eq!(data["services"][0], json!({"name":"b","in":0.0,"out":8.0}));
        assert_eq!(data["hops"][1]["up"], false);
        assert!(data["hops"][0]["up"].is_null());
        assert_eq!(data["proxy"]["routers"], 1);
        assert_eq!(data["line"]["downHistory"], json!([1]));
    }
}
