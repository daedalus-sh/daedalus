//! A WireGuard client config and a peer as they travel: plain strings, on every target
//! — the tunnel that checks and runs one (tunnel/) exists only where its
//! crypto builds.

use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

/// A wg-easy client config, as wg-quick names its fields: what the app
/// reads back from wg-easy for the machine (`[Interface]` PrivateKey and
/// Address, `[Peer]` PublicKey, PresharedKey, Endpoint and AllowedIPs), and
/// what the machine keeps in `tunnel.toml` (tunnel/). Its keys are wiped
/// from memory when it is dropped, and it is never printed.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireguardConfig {
    pub private_key: String,
    /// This machine inside the tunnel, `a.b.c.d` — wg-easy writes a prefix
    /// (`/24`), which is ignored.
    pub address: String,
    pub server_public_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub preshared_key: Option<String>,
    /// `host:port`.
    pub endpoint: String,
    /// Exactly one: the box's LAN address, `/32`.
    pub allowed_ips: Vec<String>,
}

impl Drop for WireguardConfig {
    fn drop(&mut self) {
        self.private_key.zeroize();
        if let Some(k) = self.preshared_key.as_mut() {
            k.zeroize();
        }
    }
}

/// A WireGuard key as `wg` writes it: standard base64 of its 32 bytes.
pub fn wg_key(key: &[u8; 32]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(key)
}

/// The inverse of `wg_key`, strict: 44 characters that decode to 32 bytes.
pub fn parse_wg_key(s: &str) -> Result<[u8; 32], String> {
    use base64::Engine as _;
    let bad = || "not a WireGuard key (44 characters of base64)".to_string();
    if s.len() != 44 {
        return Err(bad());
    }
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .ok()
        .and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok())
        .ok_or_else(bad)
}

/// The authenticated controller echoes the peer it actually configured.
/// Reject legacy replies with a private key instead of silently using it.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerConfig {
    pub client_public_key: String,
    pub address: String,
    pub server_public_key: String,
    pub preshared_key: Option<String>,
    pub endpoint: String,
    pub allowed_ips: Vec<String>,
}

impl Drop for PeerConfig {
    fn drop(&mut self) {
        self.preshared_key.zeroize();
    }
}

/// The box's end of a tunnel: where its link is inside it, and the peer it
/// made for the key it was sent. Holds a preshared key: never logged.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Remote {
    pub address: std::net::SocketAddrV4,
    pub peer: PeerConfig,
}
