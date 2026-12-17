//! Shared framing and credential boundary for the isolated media readers.
use std::{
    io::{self, Read},
    net::SocketAddrV4,
};
use tokio::{io::AsyncReadExt, net::UnixStream};

fn mounted(path: &str) -> io::Result<String> {
    let mut value = String::new();
    std::fs::File::open(path)?
        .take(130)
        .read_to_string(&mut value)?;
    if value.len() > 129 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(value.strip_suffix('\n').unwrap_or(&value).to_owned())
}

fn binding(peer: &str, key: &str) -> io::Result<SocketAddrV4> {
    let addr: SocketAddrV4 = peer.parse().map_err(|_| io::ErrorKind::InvalidData)?;
    if !addr.ip().is_private()
        || addr.port() == 0
        || key.len() != 32
        || !key.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(addr)
}

// The launcher selects a role. Socket messages never select the binding.
pub(crate) fn config(app: &'static str) -> io::Result<(SocketAddrV4, String)> {
    let key = mounted(&format!("/run/binding/{app}-key"))?;
    let addr = binding(&mounted(&format!("/run/binding/{app}-peer"))?, &key)?;
    Ok((addr, key))
}

pub(crate) async fn authorize(client: &mut UnixStream, expected: &str) -> io::Result<()> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Request {
        operation: String,
    }
    let mut frame = [0; 128];
    let size = client.read_u8().await? as usize;
    let data = frame.get_mut(..size).ok_or(io::ErrorKind::InvalidInput)?;
    client.read_exact(data).await?;
    // Serde can deserialize a positional array as a struct.
    if !data.trim_ascii_start().starts_with(b"{")
        || !serde_json::from_slice::<Request>(data).is_ok_and(|r| r.operation == expected)
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}

pub(crate) fn encode(projected: &serde_json::Value, key: &str) -> io::Result<Vec<u8>> {
    let reply = serde_json::to_vec(projected).map_err(|_| io::ErrorKind::InvalidData)?;
    if reply
        .windows(key.len())
        .any(|w| w.eq_ignore_ascii_case(key.as_bytes()))
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    const DUMMY: &str = "00112233445566778899aabbccddeeff";
    #[test]
    fn only_mounted_private_peers() {
        for address in [
            "127.0.0.1:9696",
            "10.0.0.1:0",
            "host:9696",
            "192.0.2.1:9696",
            "169.254.169.254:80",
        ] {
            assert!(binding(address, DUMMY).is_err())
        }
        assert!(binding("10.2.3.4:9696", DUMMY).is_ok());
        assert!(binding("10.2.3.4:9696", "").is_err());
        assert!(binding("10.2.3.4:9696", &format!("{DUMMY}\r")).is_err());
    }
}
