//! New remote enrollments only. Existing profiles keep their original keys.
//! The application authenticates the box separately before accepting a reply.
use super::{parse_wg_key, wg_key, WireguardConfig};
use boringtun::x25519::{PublicKey, StaticSecret};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

/// One attempt. The private key never enters the enrollment request or reply.
pub struct LocalKey(StaticSecret);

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

impl LocalKey {
    pub fn generate() -> Self {
        Self(StaticSecret::random_from_rng(rand_core::OsRng))
    }

    pub fn public_key(&self) -> String {
        wg_key(PublicKey::from(&self.0).as_bytes())
    }

    /// Build the existing private profile locally. Pin and identity checks
    /// belong to the enclosing exchange. Never substitute a server key for
    /// the peer requested by this attempt.
    pub fn finish(self, mut peer: PeerConfig) -> Result<WireguardConfig, &'static str> {
        if peer.client_public_key != self.public_key() {
            return Err("different enrollment peer");
        }
        let public = parse_wg_key(&peer.server_public_key).map_err(|_| "invalid peer key")?;
        if public == *PublicKey::from(&self.0).as_bytes()
            || !self
                .0
                .diffie_hellman(&PublicKey::from(public))
                .was_contributory()
        {
            return Err("invalid WireGuard server");
        }
        let config = WireguardConfig {
            private_key: wg_key(self.0.as_bytes()),
            address: std::mem::take(&mut peer.address),
            server_public_key: std::mem::take(&mut peer.server_public_key),
            preshared_key: peer.preshared_key.take(),
            endpoint: std::mem::take(&mut peer.endpoint),
            allowed_ips: std::mem::take(&mut peer.allowed_ips),
        };
        config
            .checked()
            .map_err(|_| "invalid tunnel configuration")?;
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tunnel::{testbox::*, Tunnel};
    use std::time::Duration;

    fn reply(local: &LocalKey, b: &TestBox) -> PeerConfig {
        PeerConfig {
            client_public_key: local.public_key(),
            address: MACHINE.into(),
            server_public_key: wg_key(&b.public),
            preshared_key: Some(wg_key(&b.psk)),
            endpoint: b.addr.to_string(),
            allowed_ips: vec![format!("{BOX}/32")],
        }
    }

    #[test]
    fn responder_knows_only_public_key() {
        let key = LocalKey::generate();
        let peer = PublicKey::from(parse_wg_key(&key.public_key()).unwrap());
        let b = spawn_for_peer(peer, 7788, 0);
        let info = reply(&key, &b);
        let mut body = serde_json::to_value(&info).unwrap();
        assert!(body.get("private_key").is_none());
        body["private_key"] = "untrusted".into();
        assert!(serde_json::from_value::<PeerConfig>(body).is_err());
        assert!(LocalKey::generate().finish(reply(&key, &b)).is_err());
        let config = key.finish(info).unwrap();
        let tunnel = Tunnel::start(config.checked().unwrap()).unwrap();
        let stream = tunnel.connect(7788, Duration::from_secs(10)).unwrap();
        assert!(echo(&stream, b"enrolled") == b"enrolled");
    }

    #[test]
    fn refuses_bad_keys_and_wide_routes() {
        let b = spawn_for_peer(PublicKey::from([9; 32]), 7788, 0);
        for variant in 0..3 {
            let key = LocalKey::generate();
            let mut peer = reply(&key, &b);
            match variant {
                0 => peer.server_public_key = wg_key(&[0; 32]),
                1 => peer.server_public_key = key.public_key(),
                _ => peer.allowed_ips = vec!["0.0.0.0/0".into()],
            }
            assert!(key.finish(peer).is_err());
        }
    }
}
