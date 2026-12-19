//! A fixed-size readiness exchange. No forwarding, payload or operation
//! selector on this socket. Both endpoints impose their own deadlines.
#![forbid(unsafe_code)]
use std::io::{self, Read, Write};
const HELLO: &[u8; 8] = b"EDGE\x00\x01?\n";
const READY: &[u8; 8] = b"CORE\x00\x01!\n";

fn expect(mut reader: impl Read, expected: &[u8; 8]) -> io::Result<()> {
    let mut frame = [0; 8];
    reader.read_exact(&mut frame)?;
    if &frame != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incompatible edge protocol",
        ));
    }
    Ok(())
}
pub fn respond(reader: impl Read, mut writer: impl Write) -> io::Result<()> {
    expect(reader, HELLO)?;
    writer.write_all(READY)
}
pub fn probe(mut stream: impl Read + Write) -> io::Result<()> {
    stream.write_all(HELLO)?;
    expect(stream, READY)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_supported_handshake_gets_a_reply() {
        let mut out = Vec::new();
        for input in [&HELLO[..3], b"EDGE\x00\x02?\n", b"execute\n", READY] {
            assert!(respond(input, &mut out).is_err());
            assert!(out.is_empty());
        }
        respond(&HELLO[..], &mut out).unwrap();
        assert_eq!(&out, READY);
    }
    #[cfg(unix)]
    #[test]
    fn socket_roundtrip() {
        let (server, client) = std::os::unix::net::UnixStream::pair().unwrap();
        let thread = std::thread::spawn(move || respond(&server, &server));
        probe(client).unwrap();
        thread.join().unwrap().unwrap();
    }
}

/// Single-use dedicated socket, distinct from readiness and web ingress.
/// Negotiate the version before transferring the bounded projection.
pub mod webhook {
    pub const HELLO: &[u8; 8] = b"HOOK\0\x01?\n";
    pub const READY: &[u8; 8] = b"HOOK\0\x01!\n";
    pub const MAX_FRAME: usize = 6 * 1024 * 1024;
    pub const MAX_REPLY: usize = 4096;
}
