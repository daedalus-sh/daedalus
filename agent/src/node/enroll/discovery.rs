//! Address hints for invitation login. The HTTPS enrollment endpoint is
//! distinct from the raw machine link, whose SRV port speaks a different
//! protocol. No invitation, machine identity or cookies go to a probe.
//! The tray always lets the operator type an address instead.
use super::{app_url, invited};
use crate::dns::{self, Srv};
use std::{net::UdpSocket, time::Duration};

const SERVICE: &str = "_daedalus-enroll._tcp";
const LOCAL: &str = "Daedalus._daedalus-enroll._tcp.local";

/// Legacy unicast mDNS query from an ephemeral port. The answer is an
/// untrusted address hint. The controller pin never comes from DNS.
fn announcement() -> Option<Vec<Srv>> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.set_multicast_ttl_v4(255).ok()?;
    socket
        .set_read_timeout(Some(Duration::from_millis(600)))
        .ok()?;
    let id = rand_core::RngCore::next_u32(&mut rand_core::OsRng) as u16;
    let mut query = dns::srv_query(id, LOCAL)?;
    query[2] = 0;
    socket.send_to(&query, "224.0.0.251:5353").ok()?;
    let mut buf = [0; 1500];
    for _ in 0..3 {
        let (n, from) = socket.recv_from(&mut buf).ok()?;
        if from.port() == 5353 {
            if let Some(records) = dns::parse_srv_answer(id, &buf[..n]) {
                return Some(records);
            }
        }
    }
    None
}

fn address(records: &[Srv]) -> Option<String> {
    let (host, port) = dns::pick(records)?;
    app_url(&format!("https://{}:{port}", host.trim_end_matches('.'))).ok()
}

fn find(
    last: Option<&str>,
    suffixes: &[String],
    lookup: impl Fn(&str) -> Vec<Srv>,
    local: impl FnOnce() -> Option<Vec<Srv>>,
    tunnel: Option<&str>,
    mut reachable: impl FnMut(&str) -> bool,
) -> Option<String> {
    if let Some(url) = last.and_then(|s| app_url(s).ok()).filter(|s| reachable(s)) {
        return Some(url);
    }
    for suffix in suffixes {
        if let Some(url) = address(&lookup(&format!("{SERVICE}.{suffix}"))).filter(|s| reachable(s))
        {
            return Some(url);
        }
    }
    if let Some(url) = local()
        .and_then(|records| address(&records))
        .filter(|s| reachable(s))
    {
        return Some(url);
    }
    // A saved link port is not an HTTPS port. Try the same host over the
    // system's existing routes, preserving any configured VPN profile.
    let (host, _) = tunnel?.rsplit_once(':')?;
    app_url(&format!("https://{host}"))
        .ok()
        .filter(|s| reachable(s))
}

pub fn suggest() -> Option<String> {
    let cfg = crate::core::config::load_for_user().ok()?;
    let agent = invited::client();
    let suffixes = crate::net::primary().dns_suffixes;
    find(
        cfg.app_url.as_deref(),
        &suffixes,
        crate::os::srv_lookup,
        announcement,
        cfg.controller_address.as_deref(),
        |url| {
            agent
                .head(&format!("{url}{}", invited::CHALLENGE))
                .timeout(Duration::from_secs(2))
                .call()
                .is_ok_and(|r| r.status() == 204)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn record(host: &str) -> Vec<Srv> {
        vec![Srv {
            target: host.into(),
            port: 8443,
            priority: 0,
            weight: 1,
        }]
    }
    #[test]
    fn address_hints_are_ordered_and_never_required() {
        let order = [
            "https://last.invalid",
            "https://dns.invalid:8443",
            "https://local.invalid:8443",
            "https://192.0.2.1",
        ];
        for stop in 0..=order.len() {
            let mut calls = Vec::new();
            let selected = find(
                Some(order[0]),
                &["example.invalid".into()],
                |q| {
                    assert_eq!(q, "_daedalus-enroll._tcp.example.invalid");
                    record("dns.invalid.")
                },
                || Some(record("local.invalid")),
                Some("192.0.2.1:7788"),
                |url| {
                    calls.push(url.to_owned());
                    calls.len() == stop + 1
                },
            );
            assert_eq!(calls, order[..(stop + 1).min(order.len())]);
            assert_eq!(selected.as_deref(), order.get(stop).copied());
        }
        assert!(find(
            Some("http://unsafe.invalid"),
            &["invalid".into()],
            |_| record("foo@host.invalid"),
            || Some(record("host.invalid/secret")),
            None,
            |_| panic!()
        )
        .is_none());
    }
}
