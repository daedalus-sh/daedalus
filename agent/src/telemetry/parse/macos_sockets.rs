//! One open socket of a Mac's program, as `proc_pidfdinfo` gives it
//! (`struct socket_fdinfo`, `<sys/proc_info.h>`), which the `libc` crate does
//! not have. Offsets from its start, the same on Apple silicon and Intel.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// `PROC_PIDFDSOCKETINFO`, and what it fills.
pub const FLAVOR: i32 = 3;
pub const SIZE: usize = 792;

/// `psi.soi_kind`, and its value for TCP.
const KIND: usize = 256;
const TCP: i32 = 2;
/// `psi.soi_proto.pri_tcp.tcpsi_ini`: the two ports, whether the addresses are
/// IPv4, and the two addresses.
const THERE_PORT: usize = 264;
const HERE_PORT: usize = 268;
const FAMILY: usize = 288;
const THERE: usize = 296;
const HERE: usize = 312;

fn end(info: &[u8], port: usize, address: usize) -> Option<SocketAddr> {
    let port = u16::from_be_bytes(info.get(port..port + 2)?.try_into().ok()?);
    let bytes: [u8; 16] = info.get(address..address + 16)?.try_into().ok()?;
    let ip: IpAddr = if info.get(FAMILY)? & 1 != 0 {
        Ipv4Addr::new(bytes[12], bytes[13], bytes[14], bytes[15]).into()
    } else {
        Ipv6Addr::from(bytes).into()
    };
    Some((ip, port).into())
}

/// Both ends of a TCP connection, the program's own first; None for any other
/// socket.
pub fn ends(info: &[u8]) -> Option<(SocketAddr, SocketAddr)> {
    let kind = info.get(KIND..KIND + 4)?.try_into().ok()?;
    if i32::from_ne_bytes(kind) != TCP {
        return None;
    }
    Some((end(info, HERE_PORT, HERE)?, end(info, THERE_PORT, THERE)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_macs_socket_says_both_its_ends() {
        let socket = |here: SocketAddr, there: SocketAddr| {
            let v6 = |ip: IpAddr| match ip {
                IpAddr::V4(ip) => ip.to_ipv6_compatible().octets(),
                IpAddr::V6(ip) => ip.octets(),
            };
            let mut all = vec![0; SIZE];
            all[KIND..KIND + 4].copy_from_slice(&TCP.to_ne_bytes());
            all[THERE_PORT..THERE_PORT + 2].copy_from_slice(&there.port().to_be_bytes());
            all[HERE_PORT..HERE_PORT + 2].copy_from_slice(&here.port().to_be_bytes());
            all[FAMILY] = if here.is_ipv4() { 1 } else { 2 };
            all[THERE..THERE + 16].copy_from_slice(&v6(there.ip()));
            all[HERE..HERE + 16].copy_from_slice(&v6(here.ip()));
            all
        };
        for (here, there) in [
            ("127.0.0.1:50000", "127.0.0.1:80"),
            ("[::1]:50000", "[::1]:80"),
        ] {
            let both = (here.parse().unwrap(), there.parse().unwrap());
            let mut info = socket(both.0, both.1);
            assert_eq!(ends(&info), Some(both));
            assert_eq!(ends(&info[..300]), None);
            info[KIND] = 1;
            assert_eq!(ends(&info), None, "not TCP");
        }
    }
}
