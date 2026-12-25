//! A tool's file, read.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::maker::Maker;

include!(concat!(env!("OUT_DIR"), "/files.rs"));

/// The systems a build can be for, as a tool's file and the list name them.
pub const SYSTEMS: [&str; 6] = [
    "linux-x64",
    "linux-arm64",
    "mac-x64",
    "mac-arm64",
    "windows-x64",
    "windows-arm64",
];

/// This computer's; None for one no tool is built for.
pub fn here() -> Option<&'static str> {
    let os = match std::env::consts::OS {
        "macos" => "mac",
        os => os,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return None,
    };
    SYSTEMS
        .into_iter()
        .find(|s| s.strip_prefix(os).and_then(|r| r.strip_prefix('-')) == Some(arch))
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    /// The file's name: the tool's id everywhere.
    #[serde(skip)]
    pub id: String,
    pub name: String,
    /// What a person types to start it.
    pub command: String,
    /// The page that says what changed.
    pub notes: String,
    /// The arguments of its version question.
    pub version: Vec<String>,
    /// Set for it whenever it is started from where Daedalus put it.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    pub maker: Maker,
    /// By system (`SYSTEMS`); one that is missing has no build.
    pub builds: BTreeMap<String, Build>,
    /// The maker's app with a window, by os: it updates itself.
    #[serde(default)]
    pub apps: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub installers: Vec<Installer>,
    /// What only Nix needs to know (nix/platform/lib/tool-lib.nix).
    #[serde(default)]
    pub nix: serde_json::Value,
}

/// One system's build. `{version}` in each text is the version.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    /// Its name in what the maker says (maker.rs).
    pub name: String,
    pub url: String,
    pub packed: Packed,
    /// Where the program is once unpacked.
    pub program: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Packed {
    /// The program alone, compressed.
    #[serde(rename = "zst")]
    Zst,
    #[serde(rename = "tar.gz")]
    TarGz,
    #[serde(rename = "zip")]
    Zip,
}

/// An installer that can bring this tool, and its name there.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Installer {
    Homebrew {
        package: String,
    },
    HomebrewCask {
        package: String,
    },
    Npm {
        package: String,
    },
    Winget {
        package: String,
    },
    /// The maker's own: the folders it installs into, and what the program is
    /// told to update itself.
    Maker {
        folders: Vec<String>,
        update: Vec<String>,
    },
}

/// A build's fingerprint, as the list and the maker say it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Print {
    /// SHA-256, in small hex.
    pub sha256: String,
    pub size: u64,
}

impl Print {
    pub fn check(&self) -> Result<[u8; 32], String> {
        let mut out = [0u8; 32];
        let small = self.sha256.bytes().all(|b| !b.is_ascii_uppercase());
        if !small || hex::decode_to_slice(&self.sha256, &mut out).is_err() {
            return Err("a fingerprint is 64 small hex digits".into());
        }
        if self.size == 0 || self.size > MAX_SIZE {
            return Err(format!("a build of {} bytes is not one", self.size));
        }
        Ok(out)
    }
}

/// The largest download taken.
pub const MAX_SIZE: u64 = 2 << 30;

pub(crate) fn filled(text: &str, version: &str) -> String {
    text.replace("{version}", version)
}

impl Build {
    pub fn url(&self, version: &str) -> String {
        filled(&self.url, version)
    }
    pub fn name(&self, version: &str) -> String {
        filled(&self.name, version)
    }
    pub fn program(&self, version: &str) -> String {
        filled(&self.program, version)
    }
}

/// Every tool, in its id's order.
pub fn all() -> &'static [Tool] {
    static ALL: OnceLock<Vec<Tool>> = OnceLock::new();
    ALL.get_or_init(|| {
        FILES
            .iter()
            .map(|(id, text)| {
                read(id, text).unwrap_or_else(|e| panic!("the tool file {id}.json: {e}"))
            })
            .collect()
    })
}

pub fn find(id: &str) -> Option<&'static Tool> {
    all().iter().find(|t| t.id == id)
}

/// A tool's file, checked.
pub fn read(id: &str, text: &str) -> Result<Tool, String> {
    let mut tool: Tool = serde_json::from_str(text).map_err(|e| e.to_string())?;
    tool.id = id.to_string();
    let plain = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    if !plain(id) || !plain(&tool.command) {
        return Err("its id and its command are small letters, digits and dashes".into());
    }
    let mut urls = tool.maker.urls();
    urls.push(&tool.notes);
    for (system, b) in &tool.builds {
        if !SYSTEMS.contains(&system.as_str()) {
            return Err(format!("{system} is not a system"));
        }
        urls.push(&b.url);
        crate::unpack::inside(&b.program("1.0.0"))?;
    }
    for url in urls {
        // The host is fixed text: a version cannot move an address elsewhere.
        let host = url
            .strip_prefix("https://")
            .and_then(|r| r.split_once('/'))
            .map(|(h, _)| h);
        if !host.is_some_and(|h| !h.is_empty() && !h.contains(['{', '@', '?', '#'])) {
            return Err(format!("{url} is not an https address"));
        }
    }
    Ok(tool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_reads_and_has_a_build_for_a_linux_server() {
        assert!(all().len() >= 3);
        for t in all() {
            assert!(t.builds.contains_key("linux-x64"), "{}", t.id);
            assert!(!t.version.is_empty(), "{}", t.id);
        }
    }

    #[test]
    fn a_file_that_could_lead_elsewhere_does_not_read() {
        let text = FILES[0].1;
        assert!(read("x", text).is_ok());
        for (from, to) in [
            (
                "https://downloads.claude.ai/",
                "http://downloads.claude.ai/",
            ),
            (
                "https://downloads.claude.ai/",
                "https://{version}.example.org/",
            ),
            ("\"program\": \"claude\"", "\"program\": \"../claude\""),
            ("\"command\": \"claude\"", "\"command\": \"a b\""),
            ("\"linux-x64\": {", "\"plan9-x64\": {"),
        ] {
            assert!(text.contains(from), "{from}");
            assert!(read("x", &text.replace(from, to)).is_err(), "{to}");
        }
        assert!(read("../x", text).is_err());
    }

    #[test]
    fn a_fingerprint_is_checked_for_its_shape() {
        let p = |s: &str, size| Print {
            sha256: s.into(),
            size,
        };
        assert!(p(&"ab".repeat(32), 1).check().is_ok());
        for bad in [
            p(&"AB".repeat(32), 1),
            p("ab", 1),
            p(&"zz".repeat(32), 1),
            p(&"ab".repeat(32), 0),
            p(&"ab".repeat(32), MAX_SIZE + 1),
        ] {
            assert!(bad.check().is_err());
        }
    }
}
