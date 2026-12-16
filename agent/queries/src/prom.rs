use serde::Deserialize;
use std::collections::BTreeMap;
pub(super) fn number(text: &str) -> Option<Option<f64>> {
    if matches!(text, "NaN" | "+Inf" | "-Inf") {
        return Some(None);
    }
    let v = text.parse::<f64>().ok()?;
    (v.is_finite() && v >= 0.).then_some(Some(v))
}
#[derive(Deserialize)]
pub(super) struct Response {
    pub(super) status: String,
    #[serde(default)]
    pub(super) warnings: Vec<String>,
    pub(super) data: Data,
}
#[derive(Deserialize)]
pub(super) struct Data {
    #[serde(rename = "resultType")]
    pub(super) kind: String,
    pub(super) result: Vec<Series>,
}
#[derive(Deserialize)]
pub(super) struct Series {
    pub(super) metric: BTreeMap<String, String>,
    pub(super) value: Option<(u64, String)>,
    pub(super) values: Option<Vec<(u64, String)>>,
}

// Prometheus and Loki share the same numeric response envelope.
pub(super) fn rows(bytes: &[u8], kind: &str, max: usize, cap: usize) -> Option<Vec<Series>> {
    if bytes.len() > cap {
        return None;
    }
    let r: Response = serde_json::from_slice(bytes).ok()?;
    (r.status == "success"
        && r.warnings.is_empty()
        && r.data.kind == kind
        && r.data.result.len() <= max)
        .then_some(r.data.result)
}
