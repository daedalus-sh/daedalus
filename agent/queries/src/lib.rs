//! Typed inputs and projections for isolated outbound readers.
//! No arbitrary URL, selector, range, credential or display label crosses IPC.
#![forbid(unsafe_code)]
pub mod actions;
pub mod app_status;
pub mod broke;
pub mod buildinfo;
pub mod cloudflare;
pub mod deploy;
pub mod health;
pub mod history;
pub mod host;
pub mod labels;
pub mod loki;
mod monitoring;
mod prom;
pub mod release;
pub mod reporting;
mod resources;
pub mod runners;
pub mod scope;
pub mod service;
pub mod services;
pub mod sources;
pub mod summary;
pub mod targets;
pub mod traefik;
pub mod vpn;

/// Storage roots are resolved by the isolated reader, never by the caller.
#[derive(Clone, Copy, Debug)]
pub enum StorageRoot {
    Photos,
    Books,
    Tv,
}
fn encoded_group(
    queries: &[(&str, &str)],
    label: Option<scope::Name>,
    root: Option<StorageRoot>,
    resolve: impl FnOnce(StorageRoot) -> Option<String>,
) -> Option<String> {
    let query = queries
        .iter()
        .map(|(key, expr)| format!(r#"label_replace(({expr}),"projection","{key}","","")"#))
        .collect::<Vec<_>>()
        .join(" or ");
    let query = match (label, query.contains("@scope")) {
        (Some(name), true) => query.replace("@scope", name.label()),
        (None, false) => query,
        _ => return None,
    };
    let query = if let Some(root) = root {
        let mount = resolve(root)?;
        if !mount.starts_with('/')
            || mount.len() > 1024
            || mount.chars().any(char::is_control)
            || mount.split('/').any(|c| matches!(c, "." | ".."))
        {
            return None;
        }
        // JSON quoted strings escape quotes and backslashes in PromQL double quotes.
        query.replace("@mount", &serde_json::to_string(&mount).ok()?)
    } else {
        query
    };
    Some(encode(&query))
}
fn encode(query: &str) -> String {
    use std::fmt::Write;
    let mut url = String::new();
    for byte in query.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'_' {
            url.push(char::from(byte))
        } else {
            write!(url, "%{byte:02X}").unwrap()
        }
    }
    url
}
use serde::{Deserialize, Serialize};
pub const DAY: u64 = 86_400;
pub const WINDOW: u64 = 14 * DAY;
pub const MAX_BODY: usize = 16 * 1024;
pub const MAX_REPLY: usize = 2048;
const MAGIC: &[u8; 8] = b"DAILY01\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Daily(u64);

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub at: u64,
    pub requests: Option<f64>,
}

fn frame(magic: &[u8; 8], end: u64) -> [u8; 16] {
    let mut frame = [0; 16];
    frame[..8].copy_from_slice(magic);
    frame[8..].copy_from_slice(&end.to_be_bytes());
    frame
}
fn decode(magic: &[u8; 8], frame: [u8; 16], now: u64) -> Option<u64> {
    let end = u64::from_be_bytes(frame[8..].try_into().ok()?);
    if &frame[..8] != magic || end > now.saturating_add(2) || now.saturating_sub(end) > 30 {
        return None;
    }
    (WINDOW..=253402300799).contains(&end).then_some(end)
}
impl Daily {
    pub fn now(end: u64) -> Option<Self> {
        (WINDOW..=253402300799).contains(&end).then_some(Self(end))
    }
    pub fn as_of(self) -> u64 {
        self.0
    }
    pub fn encode(self) -> [u8; 16] {
        frame(MAGIC, self.0)
    }
    pub fn decode(frame: [u8; 16], now: u64) -> Option<Self> {
        decode(MAGIC, frame, now).map(Self)
    }
    pub fn path(self) -> String {
        format!("/api/v1/query_range?query=sum%28increase%28traefik_entrypoint_requests_total%5B1d%5D%29%29&start={}&end={}&step={DAY}", self.0-WINDOW, self.0)
    }
    fn valid(self, points: &[Point]) -> bool {
        points.len() <= 15
            && points.iter().all(|p| {
                (self.0 - WINDOW..=self.0).contains(&p.at)
                    && (self.0 - p.at).is_multiple_of(DAY)
                    && p.requests.is_none_or(|v| v.is_finite() && v >= 0.)
            })
            && points.windows(2).all(|p| p[0].at < p[1].at)
    }
    // Validate the projection again on the receiving side of the socket.
    pub fn reply(self, bytes: &[u8]) -> Option<Vec<Point>> {
        if bytes.len() > MAX_REPLY {
            return None;
        }
        let points: Vec<Point> = serde_json::from_slice(bytes).ok()?;
        self.valid(&points).then_some(points)
    }
    pub fn project(self, bytes: &[u8]) -> Option<Vec<u8>> {
        if bytes.len() > MAX_BODY {
            return None;
        }
        let response: Response = serde_json::from_slice(bytes).ok()?;
        let data = response.data;
        if response.status != "success"
            || !response.warnings.is_empty()
            || data.result_type != "matrix"
            || data.result.len() > 1
        {
            return None;
        }
        let mut points = Vec::new();
        if let Some(series) = data.result.into_iter().next() {
            if !series.metric.is_empty() || series.values.len() > 15 {
                return None;
            }
            for (at, raw) in series.values {
                let requests = match raw.as_str() {
                    "NaN" | "+Inf" | "-Inf" => None,
                    value => Some(value.parse().ok()?),
                };
                points.push(Point { at, requests });
            }
        }
        if !self.valid(&points) {
            return None;
        }
        serde_json::to_vec(&points)
            .ok()
            .filter(|v| v.len() <= MAX_REPLY)
    }
}

#[derive(Deserialize)]
struct Response {
    status: String,
    #[serde(default)]
    warnings: Vec<String>,
    data: Matrix,
}
#[derive(Deserialize)]
struct Matrix {
    #[serde(rename = "resultType")]
    result_type: String,
    result: Vec<Series>,
}
#[derive(Deserialize)]
struct Series {
    metric: serde_json::Map<String, serde_json::Value>,
    values: Vec<(u64, String)>,
}

#[cfg(test)]
mod tests;
