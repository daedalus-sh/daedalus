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
