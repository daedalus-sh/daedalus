//! Stable browser releases for the Chromium tab. Neither OS nor architecture
//! can supply a URL. In particular Linux must never inherit the Windows feed.
use super::{bounded, get, Failure};
use serde_json::{json, Value};
use std::{io, time::Duration};

const BRAVE: &str = "https://api.github.com/repos/brave/brave-browser/releases/latest";
const EDGE: &str = "https://edgeupdates.microsoft.com/api/products?view=enterprise";

#[derive(Debug, PartialEq)]
enum Browser {
    Chrome(&'static str),
    Edge(&'static str, &'static str),
    Brave,
}

fn sources(os: &str, arch: &str, kinds: &[String]) -> Vec<Browser> {
    let arm = match arch.to_ascii_lowercase().as_str() {
        "arm64" | "aarch64" => Some(true),
        "x86_64" | "x64" | "amd64" => Some(false),
        _ => None,
    };
    let mut out = Vec::new();
    for kind in kinds {
        let reader = match (kind.as_str(), os, arm) {
            ("chrome", "macos", Some(true)) => Browser::Chrome("mac_arm64"),
            ("chrome", "macos", Some(false)) => Browser::Chrome("mac"),
            ("chrome", "windows", Some(true)) => Browser::Chrome("win_arm64"),
            ("chrome", "windows", Some(false)) => Browser::Chrome("win64"),
            ("chrome", "linux", Some(false)) => Browser::Chrome("linux"),
            ("edge", "linux", Some(false)) => Browser::Edge("Linux", "x64"),
            ("edge", "macos", Some(_)) => Browser::Edge("MacOS", "universal"),
            ("edge", "windows", Some(true)) => Browser::Edge("Windows", "arm64"),
            ("edge", "windows", Some(false)) => Browser::Edge("Windows", "x64"),
            ("brave", _, _) => Browser::Brave,
            _ => continue,
        };
        if !out.contains(&reader) {
            out.push(reader);
        }
    }
    out
}

impl Browser {
    fn source(&self) -> String {
        match self {
            Self::Chrome(platform) => format!("https://versionhistory.googleapis.com/v1/chrome/platforms/{platform}/channels/stable/versions"),
            Self::Edge(..) => EDGE.into(),
            Self::Brave => BRAVE.into(),
        }
    }

    fn row(&self, body: Option<&Value>) -> Value {
        let (kind, error) = match self {
            Self::Chrome(_) => ("chrome", "VersionHistory did not answer"),
            Self::Edge(..) => ("edge", "the Edge update service did not answer"),
            Self::Brave => ("brave", "GitHub did not answer"),
        };
        let release = body.and_then(|v| self.project(v));
        json!({
            "kind":kind, "source":self.source(),
            "latest":release.map(|(v, _)| v),
            "publishedAt":release.and_then(|(_, d)| d),
            "error":release.is_none().then_some(error),
        })
    }

    fn project<'a>(&self, body: &'a Value) -> Option<(&'a str, Option<&'a str>)> {
        let (version, date, count) = match self {
            Self::Chrome(platform) => {
                let first = body.get("versions")?.get(0)?;
                let v = first.get("version")?.as_str()?;
                if let Some(name) = first.get("name") {
                    if name.as_str()?
                        != format!("chrome/platforms/{platform}/channels/stable/versions/{v}")
                    {
                        return None;
                    }
                }
                (v, None, 4)
            }
            Self::Edge(platform, arch) => {
                let stable = body.as_array()?.iter().find(|p| p["Product"] == "Stable")?;
                let rel = stable.get("Releases")?.as_array()?.iter().find(|r| {
                    r["Platform"].as_str() == Some(*platform)
                        && r["Architecture"]
                            .as_str()
                            .is_some_and(|s| s.eq_ignore_ascii_case(arch))
                })?;
                (
                    rel.get("ProductVersion")?.as_str()?,
                    rel.get("PublishedTime"),
                    4,
                )
            }
            Self::Brave => {
                if ["draft", "prerelease"]
                    .iter()
                    .any(|k| body.get(*k).is_some_and(|v| v.as_bool() != Some(false)))
                {
                    return None;
                }
                let tag = body.get("tag_name")?.as_str()?;
                (
                    tag.strip_prefix('v').unwrap_or(tag),
                    body.get("published_at"),
                    3,
                )
            }
        };
        if version.len() > 64
            || version.split('.').count() != count
            || !version
                .split('.')
                .all(|n| n.bytes().all(|c| c.is_ascii_digit()) && n.parse::<u32>().is_ok())
        {
            return None;
        }
        let published = date.and_then(Value::as_str).filter(|s| {
            // Edge publishes its times without a zone; Node passes them on as given.
            s.len() <= 64
                && (chrono::DateTime::parse_from_rfc3339(s).is_ok()
                    || chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").is_ok())
        });
        Some((version, published))
    }

    fn request(&self) -> String {
        let mut url = self.source();
        if matches!(self, Self::Chrome(_)) {
            url.push_str("?pageSize=1");
        }
        url
    }

    fn fetch(&self) -> Result<Value, Failure> {
        let (response, _, _) = get(&self.request(), Duration::from_secs(6))?;
        let bytes = bounded(response.into_reader())?;
        serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)
    }
}

/// `browserLatest(kinds, os, arch)` for the live reader: one row per
/// supported feed, in first-asked order, each read through `fetch`.
pub(super) fn latest(
    os: &str,
    arch: &str,
    kinds: &[String],
    mut fetch: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Value {
    Value::Array(
        sources(os, arch, kinds)
            .iter()
            .map(|r| {
                let body = fetch(&r.request()).and_then(|b| serde_json::from_slice(&b).ok());
                r.row(body.as_ref())
            })
            .collect(),
    )
}

pub(super) fn check(args: &[String]) -> io::Result<()> {
    let [os, arch, kinds @ ..] = args else {
        return Err(io::Error::other(
            "expected OS, architecture and browser kinds",
        ));
    };
    let readers = sources(os, arch, kinds);
    if readers.is_empty() {
        return Err(io::Error::other("no supported browser feeds"));
    }
    let rows: Vec<_> = readers
        .iter()
        .map(|r| r.row(r.fetch().ok().as_ref()))
        .collect();
    println!("{}", Value::Array(rows));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_platforms_are_bounded_and_keep_first_seen_order() {
        let requested = ["arc", "edge", "brave", "edge", "chrome", "opera"].map(String::from);
        for (os, arch, chrome, product, cpu) in [
            ("macos", "aarch64", "mac_arm64", "MacOS", "universal"),
            ("macos", "x86_64", "mac", "MacOS", "universal"),
            ("windows", "ARM64", "win_arm64", "Windows", "arm64"),
            ("windows", "amd64", "win64", "Windows", "x64"),
            ("linux", "x86_64", "linux", "Linux", "x64"),
        ] {
            assert_eq!(
                sources(os, arch, &requested),
                [
                    Browser::Edge(product, cpu),
                    Browser::Brave,
                    Browser::Chrome(chrome)
                ]
            );
        }
        for (os, arch) in [
            ("linux", "aarch64"),
            ("windows", "x64?redirect"),
            ("https://invalid", "arm64"),
        ] {
            assert_eq!(sources(os, arch, &requested), [Browser::Brave]);
        }
    }

    #[test]
    fn stable_edge_selects_the_right_arch_and_drops_downloads() {
        let body = json!([
            {"Product":"Beta","Releases":[{"Platform":"Windows","Architecture":"arm64","ProductVersion":"123.4.5.6"}]},
            {"Product":"Stable","Releases":[
                {"Platform":"Windows","Architecture":"x64","ProductVersion":"122.4.5.6"},
                {"Platform":"Windows","Architecture":"ARM64","ProductVersion":"122.4.5.7","PublishedTime":"2026-01-01T00:00:00Z","Artifacts":["ignore"]}
            ]}
        ]);
        assert_eq!(
            Browser::Edge("Windows", "arm64").row(Some(&body)),
            json!({
                "kind":"edge","latest":"122.4.5.7","publishedAt":"2026-01-01T00:00:00Z","source":EDGE,"error":null
            })
        );
        assert!(Browser::Edge("MacOS", "universal").row(Some(&body))["error"].is_string());
    }

    #[test]
    fn chrome_and_brave_fail_closed_on_malformed_or_unstable_versions() {
        let chrome = Browser::Chrome("mac");
        let releases = json!({"versions":[{"version":"154.0.8037.58","name":"chrome/platforms/mac/channels/stable/versions/154.0.8037.58"},{"version":"152.0.1.0"}]});
        assert_eq!(chrome.row(Some(&releases))["latest"], "154.0.8037.58");
        assert!(Browser::Chrome("win64").row(Some(&releases))["latest"].is_null());
        assert_eq!(
            Browser::Brave.row(Some(
                &json!({"tag_name":"v1.95.104","published_at":"2026-01-01T02:00:00Z"})
            )),
            json!({"kind":"brave","latest":"1.95.104","publishedAt":"2026-01-01T02:00:00Z","source":BRAVE,"error":null})
        );
        for invalid in [
            json!({"tag_name":"v1.95.104","prerelease":true}),
            json!({"tag_name":"v1.2."}),
            json!({"tag_name":"1.2.3-rc"}),
            json!({}),
        ] {
            assert_eq!(Browser::Brave.row(Some(&invalid)), Browser::Brave.row(None));
        }
    }
}
