//! Policy is data: which images move together (lockstep), which need their
//! name typed (ceremony), and which cannot be moved by a pin edit
//! (`updatable = false`, an engine pin, a hand-moved base). Declared by the
//! modules, rendered by nix into the registry the verb reads (`PINS`), and
//! read here.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Where a pin's value lives.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedIn {
    /// `config` or `engine`.
    pub repo: String,
    pub path: String,
    /// The lock key, when it is not the container's name (a shared pin).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_id: Option<String>,
}

/// One entry of the image registry (`daedalus-image-pins.json`): a digest
/// pin, or (`local`) the base of an image the box builds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pin {
    #[serde(default, deserialize_with = "null_default")]
    pub repo: String,
    #[serde(default, deserialize_with = "null_default")]
    pub tag: String,
    #[serde(default, deserialize_with = "null_default")]
    pub digest: String,
    pub updatable: bool,
    #[serde(default, deserialize_with = "null_default")]
    pub local: bool,
    #[serde(default, deserialize_with = "null_default")]
    pub lockstep: Vec<String>,
    #[serde(default)]
    pub ceremony: Option<String>,
    #[serde(default)]
    pub major_ceremony: Option<String>,
    /// A local base: the containers running an image built on it.
    #[serde(default, deserialize_with = "null_default")]
    pub containers: Vec<String>,
    /// A local base: the label mkLocalImage stamps the base digest under.
    #[serde(default, deserialize_with = "null_default")]
    pub label: String,
    #[serde(default, deserialize_with = "null_default")]
    pub pinned_in: PinnedIn,
}

/// The registry as nix renders it writes `null` for a field a pin does not
/// have (a hand-moved base has no digest and no label): read as absent.
fn null_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

pub type Pins = BTreeMap<String, Pin>;

/// The facts of the box a run reads at its start and keeps: replaying the
/// journal against the same context rebuilds the same machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Site {
    /// site.json `developer.engineOverride == true`.
    pub engine_override: bool,
    /// The configuration checkout (`$FLAKE`), for the sentences that name it.
    pub flake: String,
    pub hostname: String,
    /// The shared rebuild lock (`fleet.rebuildLock`).
    pub lockfile: String,
    /// The workspaces directory whose `.lock` guards the engine clone.
    pub workspaces: String,
}

impl Site {
    /// host/lib.sh `reboot_note`.
    pub fn reboot_note(&self, reasons: &str, what: &str) -> String {
        format!(
            "{reasons}\n\n{what} Install it for the next boot and reboot:\n  sudo nixos-rebuild boot --flake {}#{} && sudo systemctl reboot",
            self.flake, self.hostname
        )
    }
}

/// The override refusal, as image-, engine- and claude-code-update.sh word it.
pub const OVERRIDE: &str = "clear the engine override first: the running system is built from the engine clone, not from the pinned engine (site.json developer.engineOverride, Settings › Developer)";

// ── the ceremony (lib/image-ceremony.ts) ──────────────────────────────────

/// `ceremonyArmed`: trimmed, never case-folded.
pub fn ceremony_armed(container: &str, ceremony: Option<&str>, typed: Option<&str>) -> bool {
    match ceremony {
        None => true,
        Some(_) => js_trim(typed.unwrap_or("")) == container,
    }
}

/// `ceremonyRefusal`.
pub fn ceremony_refusal(container: &str, ceremony: &str) -> String {
    format!("Updating {container} {ceremony}. Pass confirm: \"{container}\" to proceed.")
}

/// `majorOf`: `/^v?(\d+)/`.
fn major_of(tag: &str) -> Option<&str> {
    let t = tag.strip_prefix('v').unwrap_or(tag);
    let n = t.bytes().take_while(u8::is_ascii_digit).count();
    (n > 0).then(|| &t[..n])
}

/// `ceremonyFor`: the pin's own ceremony, else its `majorCeremony` when the
/// move changes the leading version number.
pub fn ceremony_for(
    tag: &str,
    ceremony: Option<&str>,
    major_ceremony: Option<&str>,
    to_tag: Option<&str>,
) -> Option<String> {
    if let Some(c) = ceremony {
        return Some(c.to_string());
    }
    let mc = major_ceremony?;
    let to = to_tag.filter(|t| *t != tag)?;
    match (major_of(tag), major_of(to)) {
        (Some(a), Some(b)) if a != b => Some(mc.to_string()),
        _ => None,
    }
}

/// JavaScript's `String.prototype.trim` (WhiteSpace and LineTerminator).
fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| {
        matches!(
            c,
            '\u{9}'
                | '\u{a}'
                | '\u{b}'
                | '\u{c}'
                | '\u{d}'
                | ' '
                | '\u{a0}'
                | '\u{1680}'
                | '\u{2000}'
                ..='\u{200a}'
                    | '\u{2028}'
                    | '\u{2029}'
                    | '\u{202f}'
                    | '\u{205f}'
                    | '\u{3000}'
                    | '\u{feff}'
        )
    })
}

// ── the shapes the verbs accept ───────────────────────────────────────────

/// image-update.sh: `^[A-Za-z0-9_][A-Za-z0-9._-]{0,127}$`.
pub fn well_formed_tag(t: &str) -> bool {
    let b = t.as_bytes();
    !b.is_empty()
        && b.len() <= 128
        && (b[0].is_ascii_alphanumeric() || b[0] == b'_')
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// image-lock.sh: `^sha256:[0-9a-f]{64}$`.
pub fn well_formed_digest(d: &str) -> bool {
    d.strip_prefix("sha256:").is_some_and(|h| {
        h.len() == 64
            && h.bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    })
}

/// version-update: `^[A-Za-z0-9._+-]{1,64}$`, the charset no nix string or
/// sed replacement can be broken out of.
pub fn safe_value(v: &str) -> bool {
    (1..=64).contains(&v.len())
        && v.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-'))
}

/// `^[a-z0-9-]+$`: a version target, as both the flow and the verb hold it.
pub fn target_name(t: &str) -> bool {
    !t.is_empty()
        && t.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// `^[a-z]+$`: a version field.
pub fn field_name(f: &str) -> bool {
    !f.is_empty() && f.bytes().all(|c| c.is_ascii_lowercase())
}

/// `^[0-9]+\.[0-9]+\.[0-9]+$`: a Claude Code release.
pub fn release_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shapes() {
        assert!(well_formed_tag("v3.1.0-openvino"));
        assert!(well_formed_tag("_x"));
        assert!(!well_formed_tag("-x"));
        assert!(!well_formed_tag(""));
        assert!(!well_formed_tag(&"a".repeat(129)));
        assert!(well_formed_tag(&"a".repeat(128)));
        assert!(well_formed_digest(&format!("sha256:{}", "a".repeat(64))));
        assert!(!well_formed_digest(&format!("sha256:{}", "A".repeat(64))));
        assert!(safe_value("2.0.73+b1"));
        assert!(!safe_value("1 2"));
        assert!(release_version("2.1.89"));
        assert!(!release_version("2.1"));
        assert!(!release_version("2.1.x"));
    }
    #[test]
    fn ceremony() {
        assert_eq!(major_of("v3.1.0"), Some("3"));
        assert_eq!(major_of("24-slim"), Some("24"));
        assert_eq!(major_of("latest"), None);
        assert_eq!(
            ceremony_for("16", None, Some("migrates"), Some("17")).as_deref(),
            Some("migrates")
        );
        assert_eq!(ceremony_for("16", None, Some("m"), Some("16.4")), None);
        assert_eq!(ceremony_for("16", None, Some("m"), None), None);
        assert!(ceremony_armed("pg", Some("x"), Some("  pg\n")));
        assert!(!ceremony_armed("pg", Some("x"), Some("PG")));
        assert!(ceremony_armed("pg", None, None));
    }
}
