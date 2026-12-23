//! Prometheus inputs only. Cloudflare and DDNS keep their own readers.
use super::*;
use daedalus_queries::history::Lines;
use std::collections::BTreeMap;

pub(super) fn validate(data: &Value) -> Result<()> {
    ensure!(
        data["tab"] == "wireguard"
            && data["metricsState"] == "pending"
            && data["wireguard"]["counts"].is_object()
            && data["wireguard"]["peers"] == json!([])
            && data["wireguard"]["daily"] == json!([])
            && data["tunnel"]["daily"] == json!([]),
        "unexpected inbound input"
    );
    Ok(())
}
pub(super) fn project(data: &mut Value, time: Daily, p: Projection, history: Lines) -> Result<()> {
    let at = time.as_of();
    let wg = &mut data["wireguard"];
    for key in ["configured", "enabled", "connected"] {
        wg["counts"][key] = json!(p.scalar(key));
    }
    let tx: BTreeMap<_, _> = p.bars("tx").into_iter().collect();
    let seen: BTreeMap<_, _> = p.bars("handshake").into_iter().collect();
    let mut peers:Vec<_>=p.peers().map(|(name,ipv4,enabled,rx)|{
 // The metric is an age already; 0 is never.
 let age=seen.get(name).copied().filter(|t|*t>0.);
 let sent=tx.get(name).copied().unwrap_or_default();
 (age.unwrap_or(f64::INFINITY),json!({"name":name,"ipv4":ipv4,"enabled":enabled,"handshakeAgo":age,"rx":rx,"tx":sent}))
 }).collect();
    peers.sort_by(|a, b| a.0.total_cmp(&b.0));
    wg["peers"] = Value::Array(peers.into_iter().map(|(_, row)| row).collect());
    for key in ["requestsPerHour", "errors", "inFlight", "rttMs"] {
        data["tunnel"][key] = json!(p.scalar(key));
    }
    for (section, field) in [("wireguard", "peers"), ("tunnel", "requests")] {
        let mut rows = Vec::new();
        for (i, value) in history.get(field).into_iter().flatten().enumerate() {
            if let Some(value) = value {
                let stamp = at - (14 - i as u64) * 86400;
                let date = Local
                    .timestamp_opt(stamp as i64, 0)
                    .single()
                    .context("invalid inbound date")?
                    .date_naive();
                rows.push(json!({"date":date.to_string(),(field):value}));
            }
        }
        data[section]["daily"] = Value::Array(rows);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn partial_page_keeps_non_metric_fields_and_rejects_reuse() {
        for (path, state) in [
            ("disabled", "disabled"),
            ("/nonexistent/inbound.sock", "unavailable"),
        ] {
            let mut page = json!({"tab":"wireguard","metricsState":"pending","wireguard":{"counts":{},"peers":[],"daily":[]},"tunnel":{"daily":[],"status":"healthy"},"ddns":{"ttl":60}});
            let time = Daily::now(1800000000).unwrap();
            paired::Tab::Inbound
                .populate(&mut page, path.into(), time)
                .await
                .unwrap();
            assert_eq!(
                page["metricsState"],
                json!({"current":state,"history":state})
            );
            assert_eq!(page["ddns"]["ttl"], 60);
            assert_eq!(page["tunnel"]["status"], "healthy");
            assert!(paired::Tab::Inbound
                .populate(&mut page, path.into(), time)
                .await
                .is_err());
        }
    }

    #[test]
    fn peers_without_a_handshake_and_gaps() {
        let time = Daily::now(1800000000).unwrap();
        let q = Summary::inbound(time);
        let raw = json!({"status":"success","data":{"resultType":"vector","result":[
        {"metric":{"projection":"rx","name":"unused","enabled":"false","ipv4Address":"192.0.2.1","extra":"private"},"value":[1800000000,"0"]},
        {"metric":{"projection":"rx","name":"active"},"value":[1800000000,"12"]},
        {"metric":{"projection":"tx","name":"active"},"value":[1800000000,"3"]},
        {"metric":{"projection":"handshake","name":"active"},"value":[1800000000,"8"]}
        ]}});
        let bytes = q.project(&serde_json::to_vec(&raw).unwrap()).unwrap();
        assert!(!std::str::from_utf8(&bytes).unwrap().contains("private"));
        assert!(Summary::general(time).reply(&bytes).is_none());
        let history = daedalus_queries::history::History::new(
            daedalus_queries::history::Chart::Inbound,
            time,
        );
        let chart=history.project(br#"{"status":"success","data":{"resultType":"matrix","result":[{"metric":{"projection":"peers"},"values":[[1800000000,"3"]]}]}}"#).unwrap();
        let lines = history.reply(&chart).unwrap();
        assert_eq!(lines["peers"].len(), 15);
        let mut tab = json!({"wireguard":{"counts":{}},"tunnel":{"status":"healthy"}});
        project(&mut tab, time, q.reply(&bytes).unwrap(), lines).unwrap();
        let peers = &tab["wireguard"]["peers"];
        assert_eq!(peers[0]["handshakeAgo"], 8.0);
        assert_eq!(peers[0]["tx"], 3.0);
        assert_eq!(peers[1]["enabled"], false);
        assert!(peers[1]["handshakeAgo"].is_null());
        assert_eq!(tab["wireguard"]["daily"].as_array().unwrap().len(), 1);
        assert_eq!(tab["tunnel"]["status"], "healthy");
    }
}
