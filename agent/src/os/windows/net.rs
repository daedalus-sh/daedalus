//! The adapter this machine talks through, from `GetAdaptersAddresses`, and
//! whose a connection of this machine is, from `GetExtendedTcpTable`.

use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::ipc::door::Peer;
use crate::net::Adapter;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_BUFFER_OVERFLOW, ERROR_INSUFFICIENT_BUFFER, HANDLE,
};
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GetExtendedTcpTable, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_ADDRESSES_LH,
    MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN};
use windows::Win32::Security::TOKEN_QUERY;
use windows::Win32::System::Threading::{
    OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

pub fn primary_adapter() -> Adapter {
    let mut out = Adapter::default();
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    let mut buf: Vec<u8> = Vec::new();
    // SAFETY: the buffer is sized by the call itself; the list it returns
    // is walked only within that buffer.
    unsafe {
        for _ in 0..3 {
            buf.resize(size as usize, 0);
            let rc = GetAdaptersAddresses(
                AF_UNSPEC.0 as u32,
                flags,
                None,
                Some(buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()),
                &mut size,
            );
            if rc == ERROR_BUFFER_OVERFLOW.0 {
                continue;
            }
            if rc != 0 {
                return out;
            }
            break;
        }
        let mut cur = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !cur.is_null() {
            let a = &*cur;
            let up = a.OperStatus == IfOperStatusUp;
            let loopback = a.IfType == IF_TYPE_SOFTWARE_LOOPBACK;
            if !a.DnsSuffix.is_null() {
                let s = a.DnsSuffix.to_string().unwrap_or_default();
                if !s.is_empty() && !out.dns_suffixes.contains(&s) {
                    out.dns_suffixes.push(s);
                }
            }
            if up && !loopback && out.ipv4.is_none() {
                let mut ua = a.FirstUnicastAddress;
                while !ua.is_null() {
                    let sa = (*ua).Address.lpSockaddr;
                    if !sa.is_null() && (*sa).sa_family == AF_INET {
                        let v4 = &*(sa.cast::<SOCKADDR_IN>());
                        let b = v4.sin_addr.S_un.S_un_b;
                        out.ipv4 = Some(format!("{}.{}.{}.{}", b.s_b1, b.s_b2, b.s_b3, b.s_b4));
                        let n = a.PhysicalAddressLength as usize;
                        if n > 0 {
                            out.mac = Some(
                                a.PhysicalAddress[..n]
                                    .iter()
                                    .map(|x| format!("{x:02x}"))
                                    .collect::<Vec<_>>()
                                    .join(":"),
                            );
                        }
                        break;
                    }
                    ua = (*ua).Next;
                }
            }
            cur = a.Next;
        }
    }
    out
}

/// Whose the program at `from` is, connected to `to` here; both ends are this
/// computer's. None for a connection the system no longer lists.
pub fn caller(from: SocketAddr, to: SocketAddr) -> Option<Peer> {
    let pid = holder(from, to)?;
    // SAFETY: each handle is closed, and used only while it is open.
    let sid = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut token = HANDLE::default();
        let opened = OpenProcessToken(process, TOKEN_QUERY, &mut token);
        let sid = opened.ok().and_then(|()| {
            let sid = super::pipe::token_sid(token);
            let _ = CloseHandle(token);
            sid
        });
        let _ = CloseHandle(process);
        sid?
    };
    // It is still that program's: its number was not given to another.
    (holder(from, to) == Some(pid)).then_some(Peer::Sid(sid))
}

/// The process with the socket at `from` that is connected to `to`.
fn holder(from: SocketAddr, to: SocketAddr) -> Option<u32> {
    let family = if from.is_ipv4() { AF_INET } else { AF_INET6 };
    let mut size = 32 * 1024u32;
    // u64s, so that the rows in it are aligned.
    let mut table: Vec<u64> = Vec::new();
    let mut read = false;
    for _ in 0..4 {
        table.resize((size as usize).div_ceil(8), 0);
        // SAFETY: the buffer is at least `size` long.
        let rc = unsafe {
            GetExtendedTcpTable(
                Some(table.as_mut_ptr().cast::<c_void>()),
                &mut size,
                false,
                u32::from(family.0),
                TCP_TABLE_OWNER_PID_CONNECTIONS,
                0,
            )
        };
        if rc == ERROR_INSUFFICIENT_BUFFER.0 {
            continue;
        }
        read = rc == 0;
        break;
    }
    if !read {
        return None;
    }
    // A port is in the low half, as the network has it.
    let port = |p: u32| u16::from_be(p as u16);
    let v4 = |ip: u32| IpAddr::from(Ipv4Addr::from(ip.to_ne_bytes()));
    // SAFETY: the table is a count and then that many rows of its family's
    // kind, all in the buffer the call filled.
    unsafe {
        let start = table.as_ptr().cast::<u8>();
        let count = start.cast::<u32>().read() as usize;
        let rows = start.add(4);
        if from.is_ipv4() {
            let rows = std::slice::from_raw_parts(rows.cast::<MIB_TCPROW_OWNER_PID>(), count);
            rows.iter()
                .find(|r| {
                    from == (v4(r.dwLocalAddr), port(r.dwLocalPort)).into()
                        && to == (v4(r.dwRemoteAddr), port(r.dwRemotePort)).into()
                })
                .map(|r| r.dwOwningPid)
        } else {
            let v6 = |ip: [u8; 16]| IpAddr::from(Ipv6Addr::from(ip));
            let rows = std::slice::from_raw_parts(rows.cast::<MIB_TCP6ROW_OWNER_PID>(), count);
            rows.iter()
                .find(|r| {
                    from == (v6(r.ucLocalAddr), port(r.dwLocalPort)).into()
                        && to == (v6(r.ucRemoteAddr), port(r.dwRemotePort)).into()
                })
                .map(|r| r.dwOwningPid)
        }
    }
}
