//! Who gets in. `decide` is the one place that says yes, and it says no
//! unless every check did. It is asked where a visit comes in and again on
//! the computer that has the app.
//!
//! **On the same computer** a program reaches 127.0.0.1 whoever runs it, so
//! the system says whose the other end of the connection is (`os::caller`):
//! the person Daedalus was installed by, the service itself, and nobody else.
//! Another account's browser is refused, and so is an app in its container,
//! which runs as the apps' own user.
//!
//! **In the person's own browser** any page they visit may ask for
//! `photos.localhost`. What a browser says of a request, and no page can
//! change, tells them apart: the name it asked for (`Host`: a page that turned its
//! own name to this computer still sends that name), the page that asked
//! (`Origin`) and how (`Sec-Fetch-*`). Another page may only open the app, as
//! a link does: never send to it, read from it or show it inside itself.

use std::net::IpAddr;

use daedalus_plan::document::Who;

use super::http::Head;
use crate::ipc::door::{peer_allowed, Allowed, Peer};

/// How a visit came.
#[derive(Clone, Debug)]
pub enum From {
    /// From this computer: whose the connection is, and who may.
    Here {
        caller: Option<Peer>,
        allowed: Allowed,
    },
    /// Over the direct line. The other end proved its key, and the home said
    /// yes to it.
    Line,
    /// To the port an app has on the home network.
    Network(IpAddr),
}

/// The name it has to ask for.
#[derive(Clone, Copy, Debug)]
pub enum Named<'a> {
    /// `<label>.localhost`, and the port when it is not 80.
    App { label: &'a str, port: u16 },
    /// What this app may be called on the computer the visit came in at:
    /// `<app>` or `<app>--<computer>`, and whatever port that one has.
    Carried { app: &'a str },
    /// This computer's address on the network, or its own name there.
    Address { computer: &'a str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    /// Another account, an app, or nobody the system can name.
    Stranger,
    /// Not for this app's name.
    Name,
    /// Another page asked for it.
    Page,
}

/// The whole of a host: what comes before a port, and the port.
pub fn host(text: &str) -> (&str, Option<&str>) {
    match text.rsplit_once(':') {
        Some((name, port)) if !port.contains(']') => (name, Some(port)),
        _ => (text, None),
    }
}

/// `<label>` of `<label>.localhost`.
pub fn label(host: &str) -> Option<String> {
    let host = host.to_ascii_lowercase();
    let label = host.strip_suffix(".localhost")?;
    (!label.is_empty() && !label.contains('.')).then(|| label.to_string())
}

/// An address of a home, or of this computer itself: never one of the
/// internet's.
fn at_home(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_loopback(),
    }
}

fn asks_for(head: &Head, named: Named) -> Option<No> {
    let Some(text) = head.one("host") else {
        return Some(No::Name);
    };
    let (name, port) = host(text);
    let ok = match named {
        Named::App {
            label: own,
            port: at,
        } => {
            let same = match port {
                None => at == 80,
                Some(port) => port.parse() == Ok(at),
            };
            same && label(name).as_deref() == Some(own)
        }
        Named::Carried { app } => label(name).is_some_and(|l| {
            let rest = l.strip_prefix(&app.to_ascii_lowercase());
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with("--"))
        }),
        Named::Address { computer } => {
            let ip = name.trim_start_matches('[').trim_end_matches(']');
            let name = name.to_ascii_lowercase();
            let own = computer.to_ascii_lowercase();
            // An address in numbers is nobody's to turn elsewhere.
            ip.parse::<IpAddr>().is_ok()
                || (!own.is_empty() && name.strip_suffix(".local").unwrap_or(&name) == own)
        }
    };
    (!ok).then_some(No::Name)
}

/// Whether a page other than the app's own asked, for more than to open it.
fn another_page(head: &Head) -> bool {
    let own = format!("http://{}", head.one("host").unwrap_or_default());
    let opens = matches!(head.first[0].as_str(), "GET" | "HEAD");
    // Said twice is not said by a browser.
    let twice = |name: &str| head.has(name) && head.one(name).is_none();
    let words = [
        "origin",
        "sec-fetch-site",
        "sec-fetch-mode",
        "sec-fetch-dest",
    ];
    if words.iter().any(|w| twice(w)) {
        return true;
    }
    if head
        .one("origin")
        .is_some_and(|o| !o.eq_ignore_ascii_case(&own))
    {
        return true;
    }
    let is = |name: &str, word: &str| head.one(name) == Some(word);
    match head.one("sec-fetch-site") {
        Some("same-origin" | "none") => false,
        Some(_) => !(opens && is("sec-fetch-mode", "navigate") && is("sec-fetch-dest", "document")),
        // Its own page, by a browser that says less.
        None if head.has("origin") => false,
        None => {
            let browser = head
                .one("user-agent")
                .is_some_and(|a| a.starts_with("Mozilla/"));
            let from = head.one("referer").unwrap_or_default();
            let inside = from.len() > own.len()
                && from.is_char_boundary(own.len())
                && from[..own.len()].eq_ignore_ascii_case(&own)
                && from[own.len()..].starts_with('/');
            let page = head.one("accept").is_some_and(|a| a.contains("text/html"));
            browser && !inside && !(opens && page)
        }
    }
}

/// Whether this visit gets to an app that is open to `who`, and on the home
/// network with `network`.
pub fn decide(from: &From, who: Who, network: bool, head: &Head, named: Named) -> Result<(), No> {
    let known = match (from, who) {
        // Whoever else it is open to later, it is open to the person's own.
        (From::Here { caller, allowed }, Who::Devices | Who::Invited | Who::Everyone) => {
            peer_allowed(caller.as_ref(), allowed)
        }
        (From::Line, Who::Devices | Who::Invited | Who::Everyone) => true,
        (From::Network(ip), _) => network && at_home(*ip),
    };
    if !known {
        return Err(No::Stranger);
    }
    if let Some(no) = asks_for(head, named) {
        return Err(no);
    }
    if another_page(head) {
        return Err(No::Page);
    }
    Ok(())
}
