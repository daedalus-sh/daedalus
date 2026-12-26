//! A first site, from a few answers: answers in, files out. No disk, no
//! clock and no Nix, so every system's setup writes the same one.
//!
//! What nobody was asked stays empty (no domain, no mail, no accounts) and is
//! set later in the app. Every file is written by the encoder that writes it
//! afterwards (`daedalus-controller-core`), so the first change from the app
//! shows that change and nothing else.
#![forbid(unsafe_code)]

pub mod nixos;

use daedalus_controller_core::{render, site_modules::render_version};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, net::Ipv4Addr};

/// Relative paths and what each holds.
pub type Files = BTreeMap<String, String>;

/// The name every home network may use for itself (RFC 8375). It stands where
/// the site's domain goes until the owner has one.
pub const HOME: &str = "home.arpa";

/// Where the control plane answers, in front of the domain.
pub const PAGE: &str = "daedalus-app";

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Answers {
    /// The machine's name.
    pub name: String,
    /// The address other machines at home reach it at.
    pub address: Ipv4Addr,
    /// The network interface that holds the address, where the system needs
    /// to be told.
    pub interface: Option<String>,
    /// The owner's name on the machine.
    pub owner: String,
    pub timezone: String,
}

/// Why a name cannot be the machine's.
pub fn name(s: &str) -> Result<(), String> {
    let ok = (1..=63).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-');
    ok.then_some(())
        .ok_or_else(|| "Use small letters, numbers and dashes, like \"home\".".into())
}

/// Why an address cannot be the machine's.
pub fn address(a: Ipv4Addr) -> Result<(), String> {
    let bad = a.is_loopback()
        || a.is_unspecified()
        || a.is_multicast()
        || a.is_broadcast()
        || a.is_link_local();
    (!bad)
        .then_some(())
        .ok_or_else(|| format!("Other machines cannot reach {a}."))
}

/// Why a name cannot be the owner's: it is also an account's.
pub fn owner(s: &str) -> Result<(), String> {
    let ok = (1..=31).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        && s.starts_with(|c: char| c.is_ascii_lowercase());
    if !ok {
        return Err("Use small letters, numbers and dashes, like \"alice\".".into());
    }
    if s == "root" {
        return Err("Use a person's name, not root.".into());
    }
    Ok(())
}

impl Answers {
    pub fn check(&self) -> Result<(), String> {
        name(&self.name)?;
        address(self.address)?;
        owner(&self.owner)?;
        // Both are written into files another program reads as code.
        let plain = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/_+-.@".contains(&b))
        };
        if !plain(&self.timezone) {
            return Err(format!("{:?} is not a time zone.", self.timezone));
        }
        if self.interface.as_deref().is_some_and(|i| !plain(i)) {
            return Err("That network interface has no usable name.".into());
        }
        Ok(())
    }
}

/// Every file of `site/`. `modules` is what this system's Controller cannot
/// run without; nothing else is switched on.
pub fn site(answers: &Answers, modules: &[&str]) -> Result<Files, String> {
    answers.check()?;
    let address = answers.address.to_string();
    let document = json!({
        "schemaVersion": 1,
        "identity": {
            "hostname": answers.name,
            "baseDomain": HOME,
            "controlPlane": PAGE,
            "timezone": answers.timezone,
            "owner": "",
            "operator": {"user": answers.owner, "group": "users"},
        },
        "network": {
            "lanIp": address,
            "interface": answers.interface,
            "gateway": null,
            "wanHost": address,
            "ddns": {"host": "", "interval": "300s"},
            "dhcp": {"active": false, "router": "", "start": "", "end": "", "leaseTime": "8h"},
            "dnsUpstreams": [],
        },
        "mail": {"sender": "", "alertTo": ""},
        "cloudflare": {"accountId": "", "zoneId": "", "tunnelId": ""},
    });
    let none = json!([]);
    let modules: BTreeMap<_, _> = modules
        .iter()
        .map(|id| (*id, json!({"enabled": true})))
        .collect();
    let written = [
        ("site.json", render::site(&document)),
        (
            "apps.json",
            render::registry::managed_document(BTreeMap::new()),
        ),
        ("nodes.json", render::nodes::render(&none)),
        ("README.md", render::readme(&document)),
        ("modules.json", managed(json!({"modules": modules}))),
        (
            "infrastructure.json",
            managed(json!({"roles": {}, "accounts": {}})),
        ),
        (
            "network.json",
            managed(json!({"allocations": {}, "exits": {}, "overrides": {}})),
        ),
        (
            "storage.json",
            managed(json!({"roots": {}, "datasets": {}, "replications": {}})),
        ),
        ("images.lock.json", managed(json!({"images": {}}))),
    ];
    written
        .into_iter()
        .map(|(name, bytes)| {
            bytes
                .and_then(|b| String::from_utf8(b).ok())
                .map(|text| (format!("site/{name}"), text))
                .ok_or_else(|| format!("site/{name} could not be written."))
        })
        .collect()
}

fn managed(body: Value) -> Option<Vec<u8>> {
    Some(render_version(body.as_object()?, 1).into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_answer_says_what_to_type() {
        for bad in ["", "Home", "my home", "-a", "a-", "a.b", &"a".repeat(64)] {
            assert!(name(bad).is_err(), "{bad}");
        }
        assert!(name("home-2").is_ok());
        for bad in ["", "Alice", "1a", "root", "a b", "a\"b"] {
            assert!(owner(bad).is_err(), "{bad}");
        }
        assert!(owner("alice").is_ok());
        for bad in ["127.0.0.1", "0.0.0.0", "169.254.1.1", "224.0.0.1"] {
            assert!(address(bad.parse().unwrap()).is_err(), "{bad}");
        }
        assert!(address("192.0.2.10".parse().unwrap()).is_ok());
    }
}
