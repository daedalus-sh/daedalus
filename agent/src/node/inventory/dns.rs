//! Whom this computer asks for the address behind a name, and who said so.

use std::net::IpAddr;

use super::{Found, Known, Part, Thing, Whose};

/// Who chose a DNS server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum By {
    /// The network this computer is on, as it joined.
    Network,
    /// Somebody, in the system's settings.
    Hand,
    /// The program that writes the system's file.
    Program(String),
    NotTold,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub at: String,
    pub by: By,
}

pub fn part(found: Found<Server>, known: &Known) -> Part {
    let decided = known.site.as_ref().and_then(|s| s.setting("dns"));
    let mut things: Vec<Thing> = Vec::new();
    for s in found.all {
        if things.iter().any(|t| t.what == s.at) {
            continue;
        }
        let mut notes = Vec::new();
        let ip =
            s.at.split('%')
                .next()
                .and_then(|a| a.parse::<IpAddr>().ok());
        if ip.is_some_and(|a| a.is_loopback()) {
            notes.push("A program on this computer answers".into());
        }
        let whose = match (&decided, s.by) {
            (Some(w), _) => w.clone(),
            (None, By::Network) => {
                notes.push("Given by the network it is on".into());
                Whose::system("network settings")
            }
            (None, By::Hand) => {
                notes.push("Set by hand".into());
                Whose::other("somebody, in this computer's settings")
            }
            (None, By::Program(p)) => Whose::other(p),
            (None, By::NotTold) => Whose::unknown(),
        };
        things.push(Thing {
            what: s.at,
            notes,
            reach: None,
            whose,
            wrong: None,
        });
    }
    let mut untold = found.untold;
    if things.is_empty() && untold.is_empty() {
        untold.push("This computer has no DNS server set.".into());
    }
    Part {
        id: "dns".into(),
        name: "DNS".into(),
        things,
        more: 0,
        untold,
    }
}

/// Linux's resolv.conf. The program that writes it says so in its first
/// lines; one without such a line was written by somebody else.
pub fn resolv_conf(text: &str) -> Vec<Server> {
    let writer = text
        .lines()
        .take_while(|l| l.starts_with('#') || l.trim().is_empty())
        .find_map(|l| {
            let l = l.trim_start_matches(['#', ' ']);
            let (_, by) = l.split_once("enerated by ").or_else(|| {
                // "This is /run/systemd/resolve/stub-resolv.conf managed by
                // man:systemd-resolved(8)."
                l.split_once("managed by man:")
            })?;
            let by = by.split([' ', '(', ',']).next()?.trim_end_matches('.');
            (!by.is_empty()).then(|| by.to_string())
        });
    let at = |l: &str| {
        let mut words = l.split_whitespace();
        (words.next()? == "nameserver").then(|| words.next().map(str::to_string))?
    };
    text.lines()
        .filter_map(at)
        .map(|at| Server {
            at,
            by: writer.clone().map_or(By::NotTold, By::Program),
        })
        .collect()
}

/// macOS: `scutil --dns`, the resolvers it asks first for every name, and the
/// addresses somebody wrote into its settings (`by_hand`).
pub fn scutil(said: &str, by_hand: &[String]) -> Vec<Server> {
    let mut all: Vec<Server> = Vec::new();
    // The first resolver is the one for every name; those with a domain are for that
    // domain, and the list for scoped questions repeats them.
    let first = said.split("resolver #").nth(1).unwrap_or_default();
    for line in first.lines() {
        let Some((key, at)) = line.split_once(" : ") else {
            continue;
        };
        let at = at.trim().to_string();
        if key.trim().starts_with("nameserver[") {
            let by = if by_hand.contains(&at) {
                By::Hand
            } else {
                By::Network
            };
            all.push(Server { at, by });
        }
    }
    all
}

/// The addresses under `ServerAddresses` in macOS's network settings, as XML:
/// only what was typed in is there.
pub fn macos_by_hand(xml: &str) -> Vec<String> {
    let mut all = Vec::new();
    for part in xml.split("<key>ServerAddresses</key>").skip(1) {
        let list = part.split("</array>").next().unwrap_or_default();
        for one in list.split("<string>").skip(1) {
            if let Some((at, _)) = one.split_once("</string>") {
                all.push(at.trim().to_string());
            }
        }
    }
    all
}

/// Windows: `reg query …\Tcpip\Parameters\Interfaces /s`, for IPv4 and IPv6. What was typed
/// in is `NameServer`, what the network gave `DhcpNameServer`. A connection
/// that is not in use keeps its own: only the one with an address of `mine`
/// counts, when there is one.
pub fn windows(said: &str, mine: Option<&str>) -> Vec<Server> {
    let mut each: Vec<(bool, Vec<Server>)> = Vec::new();
    for line in said.lines() {
        if line.starts_with("HKEY_") {
            each.push((false, Vec::new()));
            continue;
        }
        let Some((here, servers)) = each.last_mut() else {
            continue;
        };
        let mut words = line.split_whitespace();
        let (Some(name), Some(_type)) = (words.next(), words.next()) else {
            continue;
        };
        // Several are apart by a comma or a space, by what wrote them.
        let values: Vec<&str> = words
            .flat_map(|w| w.split([',', '\\']))
            .filter(|w| w.parse::<IpAddr>().is_ok())
            .collect();
        let mut push = |by: By| {
            servers.extend(values.iter().map(|v| Server {
                at: v.to_string(),
                by: by.clone(),
            }))
        };
        match name {
            "NameServer" => push(By::Hand),
            "DhcpNameServer" => push(By::Network),
            "IPAddress" | "DhcpIPAddress" => {
                *here |= mine.is_some_and(|m| values.contains(&m));
            }
            _ => {}
        }
    }
    let used = each.iter().any(|(here, _)| *here);
    each.into_iter()
        .filter(|(here, _)| *here || !used)
        .flat_map(|(_, servers)| {
            // What was typed in is asked instead of what the network gave.
            let by_hand = servers.iter().any(|s| s.by == By::Hand);
            servers
                .into_iter()
                .filter(move |s| !by_hand || s.by == By::Hand)
        })
        .collect()
}
