//! Registered service projections. Credentials and destinations stay in the outbound role.
pub mod ai;
mod arr;
pub mod calls;
mod clock;
pub mod downloads;
pub mod gateway;
pub mod home;
pub mod indexer;
pub mod library;
pub mod open_webui;
pub mod pantry;
mod projection;
pub mod reader;
pub mod registries;
#[cfg(test)]
mod registry;
pub mod routes;
pub mod seerr;
pub mod wanted;
use serde::Deserialize;

pub const ROUTER_BODY: usize = 512 * 1024;
pub const ROUTER_REPLY: usize = 256 * 1024;

/// The DNS tab needs every alias across both tables. Only names cross
/// the local socket, never complete router rules or service targets.
pub fn host_names(bytes: &[u8]) -> Option<std::collections::BTreeSet<String>> {
    #[derive(Deserialize)]
    struct Rule {
        rule: String,
    }
    if bytes.len() > ROUTER_BODY {
        return None;
    }
    let rows: Vec<Rule> = serde_json::from_slice(bytes).ok()?;
    if rows.len() > 1024 {
        return None;
    }
    let mut names = std::collections::BTreeSet::new();
    for row in rows {
        for marker in ["Host(`", "HostSNI(`"] {
            for entry in row.rule.split(marker).skip(1) {
                let Some((name, _)) = entry.split_once("`)") else {
                    continue;
                };
                if name.is_empty()
                    || name.len() > 256
                    || name.contains('`')
                    || name.chars().any(char::is_control)
                {
                    return None;
                }
                names.insert(name.to_owned());
                if names.len() > 2048 {
                    return None;
                }
            }
        }
    }
    Some(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dns_names_include_aliases_and_tcp_without_paths() {
        let rows=br#"[{"rule":"Host(`a.example`) || Host(`b.example`) && Path(`/private`)"},{"rule":"HostSNI(`db.example`)"},{"rule":"Host(`a.example`)"}]"#;
        assert_eq!(
            host_names(rows).unwrap().into_iter().collect::<Vec<_>>(),
            ["a.example", "b.example", "db.example"]
        );
        assert!(host_names(br#"[{}]"#).is_none());
        assert!(host_names(b"[]").unwrap().is_empty());
    }
}
