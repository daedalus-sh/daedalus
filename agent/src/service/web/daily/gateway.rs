//! Combine keys only after the ledger has identified the visible callers.
//! The private join list is consumed even when no metrics are available.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn pending(data: &Value) -> bool {
    data["configured"] == true
        && data["inFlight"].is_null()
        && data["overheadMs"].is_null()
        && data["mcp"].is_array()
        && data["callers"].is_array()
        && data["callerLinks"].is_array()
}
fn fingerprint(label: &str) -> String {
    format!("{:x}", Sha256::digest(label.as_bytes()))
}
fn millis(seconds: f64) -> Option<f64> {
    let ms = seconds * 1000.;
    ms.is_finite().then_some(ms)
}
pub(super) fn populate(data: &mut Value, p: &Projection) -> Result<()> {
    let links: Vec<Vec<String>> = serde_json::from_value(
        data.as_object_mut()
            .context("gateway")?
            .remove("callerLinks")
            .context("missing join")?,
    )?;
    let callers = data["callers"].as_array_mut().context("expected callers")?;
    populate_callers(callers, links, p)?;
    let tools: BTreeMap<_, _> = p.bars("toolMean").into_iter().collect();
    for tool in data["mcp"].as_array_mut().context("expected tools")? {
        let label = format!(
            "MCP: {}-{}",
            tool["server"].as_str().context("server")?,
            tool["tool"].as_str().context("tool")?
        );
        tool["latencyMs"] = json!(tools.get(label.as_str()).copied().and_then(millis));
    }
    data["inFlight"] = json!(p.scalar("inFlight"));
    data["overheadMs"] = json!(p.scalar("overhead").and_then(millis));
    Ok(())
}

pub(super) fn populate_callers(
    callers: &mut [Value],
    links: Vec<Vec<String>>,
    p: &Projection,
) -> Result<()> {
    ensure!(
        links.len() == callers.len() && links.iter().map(Vec::len).sum::<usize>() <= 4096,
        "unexpected ledger"
    );
    let by_key = |key| {
        p.bars(key)
            .into_iter()
            .map(|(label, v)| (fingerprint(label), v))
            .collect::<BTreeMap<_, _>>()
    };
    let sums = by_key("latSum");
    let counts = by_key("latCount");
    let mut seen = BTreeSet::new();
    for (caller, keys) in callers.iter_mut().zip(links) {
        ensure!(
            caller.is_object() && caller["latencyMs"].is_null(),
            "unexpected caller"
        );
        let (mut sum, mut count) = (0., 0.);
        let mut complete = true;
        for key in keys {
            ensure!(
                key.len() == 64
                    && key.bytes().all(|b| b.is_ascii_hexdigit())
                    && seen.insert(key.clone()),
                "invalid join"
            );
            match (sums.get(&key), counts.get(&key)) {
                (Some(s), Some(c)) => {
                    sum += s;
                    count += c;
                }
                (None, None) => {}
                _ => complete = false,
            }
        }
        caller["latencyMs"] = json!(if complete && count > 0. {
            millis(sum / count)
        } else {
            None
        });
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotates_by_weight_and_strips_private_links_even_on_outage() {
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let input = || json!({"callers":[{"name":"test","latencyMs":null}],"callerLinks":[[fingerprint(&a),fingerprint(&b)]],"mcp":[{"server":"x","tool":"y"}]});
        let q = Summary::gateway(Daily::now(1800000000).unwrap());
        let raw = json!([
            {"field":"latSum","label":a,"value":1},{"field":"latCount","label":a,"value":1},
            {"field":"latSum","label":b,"value":9},{"field":"latCount","label":b,"value":4},
            {"field":"toolMean","label":"MCP: x-y","value":0.5}
        ]);
        let read = |v: &Value| q.reply(&serde_json::to_vec(v).unwrap()).unwrap();
        let mut data = input();
        populate(&mut data, &read(&raw)).unwrap();
        assert_eq!(data["callers"][0]["latencyMs"], 2000.);
        assert_eq!(data["mcp"][0]["latencyMs"], 500.);
        assert!(data.get("callerLinks").is_none());
        let mut missing = raw;
        missing.as_array_mut().unwrap().remove(0);
        for rows in [Projection::default(), read(&missing)] {
            let mut data = input();
            populate(&mut data, &rows).unwrap();
            assert!(data["callers"][0]["latencyMs"].is_null());
            assert!(data.get("callerLinks").is_none());
        }
        assert!(q
            .reply(br#"[{"field":"latSum","label":"unexpected","value":1}]"#)
            .is_none());
        let mut duplicate = input();
        duplicate["callerLinks"][0][1] = json!(fingerprint(&a));
        assert!(populate(&mut duplicate, &Projection::default()).is_err());
    }
}
