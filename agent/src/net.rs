//! This machine on its network: the adapter it talks through, its address,
//! its hardware address, and the DNS search suffixes DHCP handed it — the
//! last being how the agent finds the box (see discover.rs). How it reaches
//! the box — the `Dialer` and its `Sock` — is the shared crate's
//! (core/src/net.rs).
//!
//! The reading is per OS (`os::primary_adapter`): Windows reads
//! `GetAdaptersAddresses`, macOS asks `route`, `ifconfig` and `scutil`,
//! Linux reads `/proc/net/route`, sysfs, `getifaddrs` and resolv.conf.

pub use daedalus_core::net::{answering, Dialer, Sock};

#[derive(Clone, Debug, Default)]
pub struct Adapter {
    pub mac: Option<String>,
    pub ipv4: Option<String>,
    /// Connection-specific DNS suffixes, one per adapter that has one.
    pub dns_suffixes: Vec<String>,
}

/// The first adapter that is up, not loopback, and has an IPv4 address —
/// which on a desktop is the one connected to the LAN — plus every DNS
/// suffix seen on any adapter, since the search domain may be on another.
pub fn primary() -> Adapter {
    crate::os::primary_adapter()
}

/// Networks a program made here for its containers and small Linuxes: nobody
/// else is on them.
#[cfg(feature = "controller")]
const OURS_ALONE: [&str; 7] = [
    "podman", "docker", "br-", "bridge", "veth", "virbr", "vmnet",
];

/// Where others on its networks reach this computer: the address it goes out
/// by first. Not a VPN's, though that may be the way out: a phone at home is
/// not on it.
#[cfg(feature = "controller")]
pub fn near() -> Vec<String> {
    let mut all: Vec<_> = netdev::get_interfaces()
        .into_iter()
        .filter(|i| i.is_up() && !i.is_loopback() && !i.is_tun() && !i.is_point_to_point())
        .collect();
    all.sort_by_key(|i| !i.default);
    addresses(
        all.iter()
            .map(|i| (i.name.as_str(), i.ipv4_addrs()))
            .collect(),
    )
}

#[cfg(feature = "controller")]
fn addresses(all: Vec<(&str, Vec<std::net::Ipv4Addr>)>) -> Vec<String> {
    const MOST: usize = 8;
    all.into_iter()
        .filter(|(name, _)| !OURS_ALONE.iter().any(|p| name.starts_with(p)))
        .flat_map(|(_, ips)| ips)
        .filter(|ip| !ip.is_link_local() && !ip.is_loopback() && !ip.is_unspecified())
        .map(|ip| ip.to_string())
        .take(MOST)
        .collect()
}

#[cfg(all(test, feature = "controller"))]
mod tests {
    use super::*;

    #[test]
    fn a_phone_is_told_the_networks_it_can_be_on() {
        let ip = |s: &str| s.parse().unwrap();
        let all = vec![
            ("en0", vec![ip("192.0.2.4")]),
            ("en7", vec![ip("169.254.3.3")]),
            ("bridge100", vec![ip("192.168.64.1")]),
            ("podman1", vec![ip("10.89.0.1")]),
            ("en1", vec![ip("198.51.100.4")]),
        ];
        assert_eq!(addresses(all), ["192.0.2.4", "198.51.100.4"]);
    }
}
