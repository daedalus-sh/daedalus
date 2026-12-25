//! The TCP connections of a Mac, as `net.inet.tcp.pcblist_n` lists them:
//! after a head (`xinpgen`) a row of records for each, of a length and a kind
//! they say themselves (`struct xinpcb_n`, `struct xsocket_n`).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

const SOCKET: u32 = 0x001;
const CONNECTION: u32 = 0x010;

fn number(record: &[u8], at: usize) -> Option<u32> {
    let bytes = record.get(at..at + 4)?;
    Some(u32::from_ne_bytes(bytes.try_into().ok()?))
}

/// The address and port of a connection's end, both as the network has them.
fn end(record: &[u8], port: usize, address: usize) -> Option<SocketAddr> {
    let port = u16::from_be_bytes(record.get(port..port + 2)?.try_into().ok()?);
    let bytes: [u8; 16] = record.get(address..address + 16)?.try_into().ok()?;
    let v4 = record.get(44)? & 1 != 0;
    let ip: IpAddr = if v4 {
        Ipv4Addr::new(bytes[12], bytes[13], bytes[14], bytes[15]).into()
    } else {
        Ipv6Addr::from(bytes).into()
    };
    Some((ip, port).into())
}

/// The uid of the socket at `from` that is connected to `to`.
pub fn tcp_uid(list: &[u8], from: SocketAddr, to: SocketAddr) -> Option<u32> {
    let same = |a: SocketAddr, b: SocketAddr| a.ip() == b.ip() && a.port() == b.port();
    let mut at = number(list, 0)? as usize;
    let mut this = false;
    loop {
        let length = number(list, at)? as usize;
        let record = list.get(at..at + length)?;
        if length < 8 {
            return None;
        }
        match number(record, 4)? {
            CONNECTION => {
                this = same(end(record, 18, 64)?, from) && same(end(record, 16, 48)?, to);
            }
            SOCKET if this => return number(record, 64),
            _ => {}
        }
        at += length.next_multiple_of(8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: u32, length: usize, put: &[(usize, &[u8])]) -> Vec<u8> {
        let mut all = vec![0; length];
        all[..4].copy_from_slice(&(length as u32).to_ne_bytes());
        all[4..8].copy_from_slice(&kind.to_ne_bytes());
        for (at, bytes) in put {
            all[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        all.resize(length.next_multiple_of(8), 0);
        all
    }
    fn connection(from: SocketAddr, to: SocketAddr, uid: u32) -> Vec<u8> {
        let v6 = |ip: IpAddr| match ip {
            IpAddr::V4(ip) => ip.to_ipv6_compatible().octets(),
            IpAddr::V6(ip) => ip.octets(),
        };
        let mut all = record(
            CONNECTION,
            104,
            &[
                (16, &to.port().to_be_bytes()),
                (18, &from.port().to_be_bytes()),
                (44, &[if from.is_ipv4() { 1 } else { 2 }]),
                (48, &v6(to.ip())),
                (64, &v6(from.ip())),
            ],
        );
        all.extend(record(SOCKET, 100, &[(64, &uid.to_ne_bytes())]));
        all.extend(record(0x002, 28, &[]));
        all
    }

    #[test]
    fn a_macs_connection_is_the_one_who_holds_it() {
        let at = |text: &str| text.parse::<SocketAddr>().unwrap();
        let mut list = record(0, 24, &[]);
        list.extend(connection(at("127.0.0.1:80"), at("127.0.0.1:50000"), 0));
        list.extend(connection(at("127.0.0.1:50000"), at("127.0.0.1:80"), 501));
        list.extend(connection(at("[::1]:50000"), at("[::1]:80"), 502));
        list.extend(record(0, 24, &[]));
        let uid = |from: &str, to: &str| tcp_uid(&list, at(from), at(to));
        assert_eq!(uid("127.0.0.1:50000", "127.0.0.1:80"), Some(501));
        assert_eq!(uid("[::1]:50000", "[::1]:80"), Some(502));
        // One that is not there, and a list cut anywhere.
        assert_eq!(uid("127.0.0.1:50001", "127.0.0.1:80"), None);
        for cut in 0..200 {
            let found = tcp_uid(&list[..cut], at("127.0.0.1:50000"), at("127.0.0.1:80"));
            assert_eq!(found, None);
        }
        assert_eq!(
            tcp_uid(&[0; 64], at("127.0.0.1:1"), at("127.0.0.1:2")),
            None
        );
    }
}
