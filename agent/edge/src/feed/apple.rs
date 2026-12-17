//! Sample the most recent security-table release of a named family.
//! No inventory or model identifier leaves the reader.
mod docc;
pub(super) mod releases;
mod security;

use serde::Deserialize;
use serde_json::Value;
use std::{
    io,
    sync::Arc,
    time::{Duration, Instant},
};
use ureq::rustls::{
    self,
    pki_types::{pem::PemObject, CertificateDer},
};

pub(super) const TABLE: &str = "https://support.apple.com/en-us/100100";
pub(super) const PMV: &str = "https://gdmf.apple.com/v2/pmv";

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Build {
    product_version: String,
    build: String,
    #[serde(default)]
    supported_devices: Vec<String>,
}
fn builds(os: &str, bytes: &[u8]) -> Option<Vec<Build>> {
    let mut response: Value = serde_json::from_slice(bytes).ok()?;
    let family = match os {
        "macos" => "macOS",
        "ios" | "ipados" | "watchos" => "iOS",
        _ => return None,
    };
    let rows: Vec<Build> =
        serde_json::from_value(response["PublicAssetSets"][family].take()).ok()?;
    (1..=4096).contains(&rows.len()).then_some(rows)
}

fn select<'a>(rows: &'a [Build], os: &str, v: &str, model: Option<&str>) -> Option<&'a str> {
    let prefix = match os {
        "macos" => "",
        "ios" => "iPhone",
        "ipados" => "iPad",
        "watchos" => "Watch",
        _ => return None,
    };
    let padded = format!("{v}.0");
    rows.iter()
        .filter(|r| r.product_version == v || (!v.contains('.') && r.product_version == padded))
        .filter(|r| {
            !r.build.is_empty()
                && r.build.len() <= 32
                && r.build.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        .filter(|r| prefix.is_empty() || r.supported_devices.iter().any(|m| m.starts_with(prefix)))
        .min_by_key(|r| {
            let exact = model.is_some_and(|m| {
                m.starts_with(prefix) && r.supported_devices.iter().any(|d| d == m)
            });
            let digits = r
                .build
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .strip_prefix(|c: char| c.is_ascii_uppercase())
                .unwrap_or("");
            let n = digits
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(u32::MAX);
            (!exact, n)
        })
        .map(|r| r.build.as_str())
}

// Same pinned Apple root as the legacy reader. Never use this trust
// store for the public support or developer endpoints.
pub(super) fn pinned(url: &str, timeout: Duration) -> Option<Vec<u8>> {
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_slice(include_bytes!("apple/apple-root.pem")).ok()?)
        .ok()?;
    let config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let response = ureq::AgentBuilder::new()
        .https_only(true)
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout(timeout)
        .tls_config(Arc::new(config))
        .build()
        .get(url)
        .set("User-Agent", "daedalus-release-reader")
        .call()
        .ok()?;
    if response.status() != 200 {
        return None;
    }
    super::bounded(response.into_reader()).ok()
}

pub(super) fn check(args: &[String]) -> io::Result<()> {
    let [os] = args else {
        return Err(io::Error::other("expected Apple system"));
    };
    if !matches!(os.as_str(), "macos" | "ios" | "ipados" | "watchos") {
        return Err(io::Error::other("unknown Apple system"));
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    let remaining = || {
        deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .map(|d| d.min(Duration::from_secs(5)))
    };
    let get = |url: &str| super::bounded(super::get(url, remaining()?).ok()?.0.into_reader()).ok();
    let text = |url: &str| String::from_utf8(get(url)?).ok();
    let rows = text(TABLE)
        .and_then(|body| security::table(os, &body))
        .ok_or_else(|| io::Error::other("Apple table unavailable"))?;
    let first = rows
        .first()
        .ok_or_else(|| io::Error::other("empty Apple table"))?;
    let version = first["version"]
        .as_str()
        .ok_or_else(|| io::Error::other("missing Apple version"))?;
    let feed = remaining()
        .and_then(|t| pinned(PMV, t))
        .and_then(|body| builds(os, &body));
    let matched = feed.as_ref().and_then(|b| select(b, os, version, None));
    let normalized = if version.contains('.') {
        version.to_owned()
    } else {
        format!("{version}.0")
    };
    let notes = docc::pages(os, &normalized)
        .unwrap_or_default()
        .into_iter()
        .find_map(|page| {
            let sections = docc::parse(&get(&page.request)?)?;
            Some(serde_json::json!({"source":page.url,"sections":sections.as_array()?.len()}))
        });
    let cves = first["url"]
        .as_str()
        .and_then(text)
        .and_then(|s| security::security(&s));
    println!(
        "{}",
        serde_json::json!({"sample":true,"rows":rows.len(),"version":version,"pmv":feed.is_some(),"familyBuild":matched,"notes":notes,"cves":cves})
    );
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolate_matching_version_across_device_families() {
        let b = builds(
            "ios",
            br#"{"PublicAssetSets":{"iOS":[
 {"ProductVersion":"27.0","Build":"24A2","SupportedDevices":["Watch1"]},
 {"ProductVersion":"27.0","Build":"24A40","SupportedDevices":["iPhone2"]},
 {"ProductVersion":"27.0","Build":"24A8","SupportedDevices":["iPhone1"]}]}}"#,
        )
        .unwrap();
        assert_eq!(select(&b, "ios", "27", None), Some("24A8"));
        assert_eq!(select(&b, "ios", "27", Some("iPhone2")), Some("24A40"));
        assert_eq!(select(&b, "watchos", "27", None), Some("24A2"));
        assert_eq!(select(&b, "ipados", "27", Some("Watch1")), None);
    }
}
