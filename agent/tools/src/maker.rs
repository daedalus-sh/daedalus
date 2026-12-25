//! What a tool's maker says: its newest version, and each build's
//! fingerprint. Both the home (writing the list) and the computer that
//! installs ask at the addresses in the tool's file, so neither takes the
//! other's word for a fingerprint.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use crate::file::{filled, Print, Tool};
use crate::version;

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Maker {
    /// Releases on GitHub: its API says each file's digest.
    Github {
        newest: String,
        says: String,
        /// The release's tag for a version.
        tag: String,
    },
    /// A page with the newest version alone, and one JSON document a version
    /// (`platforms.<build>.{binary,checksum,size}`).
    Manifest {
        newest: String,
        says: String,
        signature: Option<Signature>,
    },
}

/// The maker's own signature over that document, checked by the home.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signature {
    pub file: String,
    pub key: String,
    pub fingerprint: String,
}

/// The most read of either answer.
pub const MAX_ANSWER: u64 = 8 << 20;

impl Maker {
    pub(crate) fn urls(&self) -> Vec<&String> {
        match self {
            Maker::Github { newest, says, .. } => vec![newest, says],
            Maker::Manifest {
                newest,
                says,
                signature,
            } => {
                let mut all = vec![newest, says];
                if let Some(s) = signature {
                    all.extend([&s.file, &s.key]);
                }
                all
            }
        }
    }

    /// Where to ask for the newest version.
    pub fn newest_url(&self) -> &str {
        match self {
            Maker::Github { newest, .. } | Maker::Manifest { newest, .. } => newest,
        }
    }

    /// Where to ask what `version`'s builds are.
    pub fn says_url(&self, version: &str) -> String {
        match self {
            Maker::Github { says, .. } | Maker::Manifest { says, .. } => filled(says, version),
        }
    }

    pub fn signature(&self, version: &str) -> Option<Signature> {
        match self {
            Maker::Manifest {
                signature: Some(s), ..
            } => Some(Signature {
                file: filled(&s.file, version),
                ..s.clone()
            }),
            _ => None,
        }
    }

    /// The version in the answer from `newest_url`.
    pub fn newest(&self, answer: &[u8]) -> Result<String, String> {
        let v = match self {
            Maker::Manifest { .. } => String::from_utf8_lossy(answer).trim().to_string(),
            Maker::Github { tag, .. } => {
                let said: Value = serde_json::from_slice(answer).map_err(|e| e.to_string())?;
                let name = said["tag_name"].as_str().unwrap_or_default();
                let (before, after) = tag.split_once("{version}").unwrap_or((tag, ""));
                name.strip_prefix(before)
                    .and_then(|r| r.strip_suffix(after))
                    .ok_or_else(|| format!("its newest release is {name:?}"))?
                    .to_string()
            }
        };
        if !version::valid(&v) {
            return Err("its newest version is not one".into());
        }
        Ok(v)
    }
}

/// Every build of `v` with its fingerprint, from the answer of `says_url`. A
/// build the maker did not publish is missing; none at all is an error.
pub fn builds(tool: &Tool, v: &str, answer: &[u8]) -> Result<BTreeMap<String, Print>, String> {
    let said: Value = serde_json::from_slice(answer).map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    for (system, b) in &tool.builds {
        let name = b.name(v);
        let print = match &tool.maker {
            Maker::Manifest { .. } => {
                if said["version"].as_str() != Some(v) {
                    return Err(format!("its maker's page is not about {v}"));
                }
                let p = &said["platforms"][&name];
                let file = b.url(v);
                let file = file.rsplit('/').next().unwrap_or_default();
                (p["binary"].as_str() == Some(file)).then(|| (p["checksum"].clone(), &p["size"]))
            }
            Maker::Github { tag, .. } => {
                if said["tag_name"].as_str() != Some(&filled(tag, v)) {
                    return Err(format!("its maker's page is not about {v}"));
                }
                said["assets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|a| a["name"].as_str() == Some(&name))
                    .map(|a| {
                        let digest = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:"));
                        (digest.map_or(Value::Null, Value::from), &a["size"])
                    })
            }
        };
        let Some((sha, size)) = print else { continue };
        let print = Print {
            sha256: sha.as_str().unwrap_or_default().to_string(),
            size: size.as_u64().unwrap_or_default(),
        };
        print.check().map_err(|e| format!("{name}: {e}"))?;
        out.insert(system.clone(), print);
    }
    if out.is_empty() {
        return Err(format!("its maker published no build of {v}"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::find;

    const MANIFEST: &[u8] = include_bytes!("../fixtures/claude-code-2.1.358.json");
    const CODEX: &[u8] = include_bytes!("../fixtures/codex-0.180.0.json");
    const T3: &[u8] = include_bytes!("../fixtures/t3code-0.1.17.json");

    #[test]
    fn what_each_maker_says_today_is_read() {
        for (id, v, text, systems) in [
            ("claude-code", "2.1.358", MANIFEST, 6),
            ("codex", "0.180.0", CODEX, 6),
            // No build of its command line for a Mac with an Intel processor.
            ("t3code", "0.1.17", T3, 5),
        ] {
            let tool = find(id).unwrap();
            let all = builds(tool, v, text).unwrap();
            assert_eq!(all.len(), systems, "{id}");
            assert!(builds(tool, "9.9.9", text).is_err());
        }
        assert_eq!(
            find("codex").unwrap().maker.newest(CODEX).unwrap(),
            "0.180.0"
        );
        assert_eq!(find("t3code").unwrap().maker.newest(T3).unwrap(), "0.1.17");
        let claude = &find("claude-code").unwrap().maker;
        assert_eq!(claude.newest(b"2.1.358\n").unwrap(), "2.1.358");
        assert!(claude.newest(b"<html>").is_err());
        assert!(claude.signature("1.2.3").unwrap().file.contains("/1.2.3/"));
    }

    #[test]
    fn a_page_without_a_fingerprint_is_refused() {
        let tool = find("codex").unwrap();
        let text = String::from_utf8_lossy(CODEX).replace("sha256:", "md5:");
        assert!(builds(tool, "0.180.0", text.as_bytes()).is_err());
        let none = br#"{"tag_name":"rust-v0.180.0","assets":[]}"#;
        assert!(builds(tool, "0.180.0", none).is_err());
    }
}
