//! Controller-side gauges. Only fixed tab slots can select a container.
use super::*;
use daedalus_queries::history::Lines;
pub(super) const MATRIX: [&str; 3] = ["synapse", "whatsapp", "linkedin"];

pub(super) fn pending(data: &Value) -> bool {
    data.get("gap").is_some()
        && data["resources"] == gauges("", &Projection::default(), &Lines::new())
}
pub(super) fn gauges(prefix: &str, p: &Projection, lines: &Lines) -> Value {
    let gauge = |suffix: &str| {
        let field = format!("{prefix}{suffix}");
        let points = lines.get(&field).map(Vec::as_slice).unwrap_or_default();
        json!({"used":p.scalar(&field),"limit":p.scalar(&format!("{field}Limit")),"spark":points})
    };
    json!({"cpu":gauge("Cpu"),"memory":gauge("Memory"),"pids":gauge("Pids"),"oomKills":p.scalar(&format!("{prefix}Oom"))})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits_and_missing_series_are_per_container() {
        let now = Daily::now(1800000000).unwrap();
        let raw = br#"[{"field":"synapseCpuLimit","value":2},{"field":"linkedinOom","value":0}]"#;
        let p = Summary::matrix(now).reply(raw).unwrap();
        assert!(Summary::proton(now).reply(raw).is_none());
        let lines = Lines::from([("whatsappCpu".to_owned(), vec![Some(1.)])]);
        let db = gauges("synapse", &p, &lines);
        assert_eq!(db["cpu"]["limit"], 2.);
        assert_eq!(db["cpu"]["spark"], json!([]));
        assert!(db["oomKills"].is_null());
        assert_eq!(gauges("whatsapp", &p, &lines)["cpu"]["spark"], json!([1.0]));
        assert_eq!(gauges("linkedin", &p, &lines)["oomKills"], 0.);
    }
}
