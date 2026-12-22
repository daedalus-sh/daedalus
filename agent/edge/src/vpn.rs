//! Isolated enrollment VPN broker. Fixed upstream, one request per connection.
//! Only the already-bound controller UID may create or withdraw a peer.
//! The host binds the link and session ports, never the incoming frame.
use serde_json::{json, Value};
use std::{
    io::{self, Read},
    net::{Ipv4Addr, SocketAddrV4},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(super) const SOCKET: &str = "/run/queries/vpn.sock";
#[derive(Clone, Copy)]
enum Purpose {
    Machine,
    Device,
}

impl Purpose {
    // Preserve the original machine marker. The provider can reconstruct
    // the policy at startup without retaining an in-memory enrollment map.
    fn name(self, tag: &str) -> String {
        let prefix = match self {
            Self::Machine => "dd",
            Self::Device => "dv",
        };
        format!("{prefix}-{tag}")
    }
    fn firewall(self, link: SocketAddrV4, alias: Ipv4Addr, session: u16) -> [String; 2] {
        // The host DNATs link/session to the pasta alias. Traefik's
        // published bridge port is already at the controller address.
        let second = match self {
            Self::Machine => format!("{alias}:{session}/tcp"),
            Self::Device => format!("{}:443/tcp", link.ip()),
        };
        [format!("{alias}:{}/tcp", link.port()), second]
    }
}

struct Binding {
    auth: String,
    link: SocketAddrV4,
    alias: Ipv4Addr,
    session: u16,
    client: ureq::Agent,
    deadline: Instant,
}

fn valid_key(key: &str) -> bool {
    key.len() == 44
        && key.ends_with('=')
        && key.as_bytes()[..43]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || b"+/".contains(c))
}

fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut matches = text
        .lines()
        .filter_map(|line| line.strip_prefix(name)?.strip_prefix(" = "));
    let value = matches.next()?;
    (!value.is_empty() && matches.next().is_none()).then_some(value)
}

/// Whether no client of this exchange (`names`) is left. None when one is,
/// or when the list cannot be read. `Some(true)`: another client, of the
/// owner's or of another exchange, has this very key. A machine names its own
/// key, so it can name anyone's: that client is not this cleanup's to touch,
/// and its live peer says nothing about ours.
fn withdrawn(clients: &Value, names: &[String], key: &str) -> Option<bool> {
    let mut elsewhere = false;
    for item in clients.as_array()? {
        let name = item["name"].as_str()?;
        if names.iter().any(|n| n == name) {
            return None;
        }
        elsewhere |= item["publicKey"].as_str()? == key;
    }
    Some(elsewhere)
}

impl Binding {
    fn remaining(&self) -> Option<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .map(|d| d.min(Duration::from_secs(3)))
    }
    fn request(&self, method: &str, path: &str, body: Option<Value>) -> Option<String> {
        let req = self
            .client
            .request(method, &format!("http://wg-easy:51821/api/{path}"))
            .timeout(self.remaining()?)
            .set("Authorization", &self.auth)
            .set("Content-Type", "application/json");
        let reply = match body {
            Some(value) => req.send_string(&value.to_string()),
            None => req.call(),
        }
        .ok()?;
        if !(200..300).contains(&reply.status()) {
            return None;
        }
        let mut text = String::new();
        reply
            .into_reader()
            .take(262145)
            .read_to_string(&mut text)
            .ok()?;
        (text.len() <= 262144).then_some(text)
    }
    fn get(&self, path: &str) -> Option<Value> {
        serde_json::from_str(&self.request("GET", path, None)?).ok()
    }
    fn present(&self, key: &str) -> Option<bool> {
        let reply = self
            .client
            .get("http://wg-easy:51821/api/client")
            .timeout(self.remaining()?)
            .set("Authorization", &self.auth)
            .set("X-Daedalus-Peer", key)
            .call()
            .ok()?;
        if reply.status() != 200 {
            return None;
        }
        let mut bytes = Vec::new();
        reply.into_reader().take(65).read_to_end(&mut bytes).ok()?;
        if bytes.len() > 64 {
            return None;
        }
        serde_json::from_slice::<Value>(&bytes).ok()?["present"].as_bool()
    }
    // A nonnumeric path is deliberate. If the adapter patch is missing
    // upstream rejects it before it can reach an unconditional delete.
    fn conditional_delete(
        &self,
        id: u64,
        ip: Ipv4Addr,
        key: &str,
        name: Option<&str>,
    ) -> Option<()> {
        let mut req = self
            .client
            .delete("http://wg-easy:51821/api/client/conditional")
            .timeout(self.remaining()?)
            .set("Authorization", &self.auth)
            .set("X-Daedalus-Client", &id.to_string())
            .set("X-Daedalus-Address", &ip.to_string())
            .set("X-Daedalus-Peer", key)
            .set(
                "X-Daedalus-Kind",
                if name.is_some() { "device" } else { "legacy" },
            );
        if let Some(n) = name {
            req = req.set("X-Daedalus-Name", n);
        }
        let reply = req.call().ok()?;
        if reply.status() != 200 {
            return None;
        }
        let mut bytes = Vec::new();
        reply.into_reader().take(65).read_to_end(&mut bytes).ok()?;
        (serde_json::from_slice::<Value>(&bytes).ok()? == json!({"removed":true})).then_some(())
    }

    fn inventory(&self) -> Option<Value> {
        let reply = self
            .client
            .get("http://wg-easy:51821/api/client")
            .timeout(self.remaining()?)
            .set("Authorization", &self.auth)
            .set("X-Daedalus-Inventory", "1")
            .call()
            .ok()?;
        if reply.status() != 200 {
            return None;
        }
        let mut bytes = Vec::new();
        reply
            .into_reader()
            .take(262145)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > 262144 {
            return None;
        }
        serde_json::from_slice::<Value>(&bytes).ok()
    }
    // None is a failure to observe. Some(None) means all three identifiers
    // are absent. A recycled id, address or key requires reconciliation.
    fn legacy_row(&self, id: u64, ip: Ipv4Addr, key: &str) -> Option<Option<String>> {
        let inventory = self.inventory()?;
        let mut found = None;
        for row in inventory["inventory"].as_array()? {
            let candidate = row["id"].as_u64()?;
            let addr = row["address"].as_str()?.parse::<Ipv4Addr>().ok()?;
            let peer = row["peer"].as_str()?;
            let legacy = row["legacy"].as_bool()?;
            if !valid_key(peer) {
                return None;
            }
            if candidate == id || addr == ip || key == peer {
                if found.is_some() || candidate != id || addr != ip || !legacy || key != peer {
                    return None;
                }
                found = Some(peer.to_owned());
            }
        }
        if let Some(peer) = &found {
            if inventory["inventory"]
                .as_array()?
                .iter()
                .filter(|r| r["peer"] == peer.as_str())
                .count()
                != 1
            {
                return None;
            }
        }
        Some(found)
    }
    fn legacy(&self, frame: &[u8]) -> Option<Vec<u8>> {
        use sha2::Digest;
        if frame.len() != 97 || &frame[..4] != b"VP02" {
            return None;
        }
        let identity = &frame[5..37];
        if identity == [0; 32] || sha2::Sha256::digest(identity)[..8] != frame[37..45] {
            return None;
        }
        let id = i32::from_be_bytes(frame[45..49].try_into().ok()?);
        let ip = Ipv4Addr::from(<[u8; 4]>::try_from(&frame[49..53]).ok()?);
        if id <= 0 || ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast() {
            return None;
        }
        let id = id as u64;
        let payload = &frame[53..];
        match frame[4] {
            4 => {
                let key = std::str::from_utf8(payload).ok()?;
                if !valid_key(key) {
                    return None;
                }
                if self.legacy_row(id, ip, key)?.is_some() {
                    self.conditional_delete(id, ip, key, None)?;
                }
                if self.legacy_row(id, ip, key)?.is_some() || self.present(key)? {
                    return None;
                }
                Some(b"absent".to_vec())
            }
            _ => None,
        }
    }
    fn remove(&self, tag: &str, key: &str) -> Option<Vec<u8>> {
        // The cleanup journal stores the exchange and full peer. Both
        // markers are recoverable even after an interrupted provision.
        let names = [Purpose::Machine.name(tag), Purpose::Device.name(tag)];
        let clients = self.get("client")?;
        for item in clients.as_array()? {
            let id = item["id"].as_u64()?;
            let name = item["name"].as_str()?;
            if !names.iter().any(|n| n == name) {
                continue;
            }
            let path = format!("client/{id}");
            let current = self.get(&path)?;
            if current["name"] != name || current["publicKey"] != key {
                return None;
            }
            let config = self.request("GET", &format!("{path}/configuration"), None)?;
            if field(&config, "# DevicePublicKey")? != key || config.contains("PrivateKey") {
                return None;
            }
            let ip = current["ipv4Address"].as_str()?.parse().ok()?;
            self.conditional_delete(id, ip, key, Some(name))?;
        }
        let elsewhere = withdrawn(&self.get("client")?, &names, key)?;
        (elsewhere || !self.present(key)?).then(|| b"absent".to_vec())
    }
    fn create(&self, purpose: Purpose, tag: &str, key: &str) -> Option<Vec<u8>> {
        if self.present(key)? || self.get("admin/interface")?["firewallEnabled"] != true {
            return None;
        }
        let name = purpose.name(tag);
        let created: Value = serde_json::from_str(&self.request(
            "POST",
            "client",
            Some(json!({"name":name,"expiresAt":null,"publicKey":key})),
        )?)
        .ok()?;
        let path = format!("client/{}", created["clientId"].as_u64()?);
        let mut pending = self.get(&path)?;
        if pending["enabled"] != false || pending["publicKey"] != key || pending["name"] != name {
            return None;
        }
        let target = format!("{}/32", self.link.ip());
        let firewall = purpose.firewall(self.link, self.alias, self.session);
        pending["firewallIps"] = json!(firewall);
        pending["allowedIps"] = json!([target]);
        pending["mtu"] = json!(1280);
        pending["persistentKeepalive"] = json!(25);
        self.request("POST", &path, Some(pending))?;
        let check = |enabled| -> Option<Ipv4Addr> {
            let row = self.get(&path)?;
            if row["enabled"] != Value::Bool(enabled)
                || row["publicKey"] != key
                || row["name"] != name
                || row["firewallIps"] != json!(firewall)
                || row["allowedIps"] != json!([target])
                || row["mtu"] != 1280
                || row["persistentKeepalive"] != 25
            {
                return None;
            }
            row["ipv4Address"].as_str()?.parse().ok()
        };
        let ip = check(false)?;
        let config = self.request("GET", &format!("{path}/configuration"), None)?;
        if config.contains("PrivateKey")
            || field(&config, "# DevicePublicKey")? != key
            || field(&config, "AllowedIPs")? != target
        {
            return None;
        }
        let address = field(&config, "Address")?;
        let server = field(&config, "PublicKey")?;
        let psk = field(&config, "PresharedKey")?;
        let endpoint = field(&config, "Endpoint")?;
        if address.split('/').next()?.parse::<Ipv4Addr>().ok()? != ip
            || !valid_key(server)
            || server == key
            || !valid_key(psk)
            || endpoint.len() > 255
        {
            return None;
        }
        let response=serde_json::to_vec(&json!({"address":self.link,"peer":{"client_public_key":key,"server_public_key":server,"address":address,"endpoint":endpoint,"preshared_key":psk,"allowed_ips":[target]}})).ok()?;
        self.request("POST", &format!("{path}/enable"), Some(json!({})))?;
        if check(true)? != ip || self.get("admin/interface")?["firewallEnabled"] != true {
            return None;
        }
        self.present(key)?.then_some(response)
    }
    fn process(&self, frame: &[u8]) -> Option<Vec<u8>> {
        if frame.starts_with(b"VP02") {
            return self.legacy(frame);
        }
        if frame.len() != 81 || &frame[..4] != b"VP01" {
            return None;
        }
        let key = std::str::from_utf8(&frame[37..]).ok()?;
        if !valid_key(key) {
            return None;
        }
        use sha2::Digest;
        let digest = sha2::Sha256::digest(&frame[5..37]);
        let tag = format!(
            "{:028x}",
            u128::from_be_bytes(digest[..16].try_into().ok()?) >> 16
        );
        match frame[4] {
            1 => self.create(Purpose::Machine, &tag, key),
            5 => self.create(Purpose::Device, &tag, key),
            2 => self.remove(&tag, key),
            _ => None,
        }
    }
}
fn configured() -> io::Result<(u32, Binding)> {
    let bad = || io::Error::other("invalid VPN binding");
    let env = |k| std::env::var(k).map_err(|_| bad());
    let peer: u32 = env("CONTROLLER_UID")?.parse().map_err(|_| bad())?;
    let encoded = std::fs::read_to_string("/run/binding/basic")?;
    let encoded = encoded.trim_end_matches('\n');
    let link: SocketAddrV4 = env("VPN_LINK")?.parse().map_err(|_| bad())?;
    let session = env("VPN_SESSION_PORT")?.parse().map_err(|_| bad())?;
    let alias: Ipv4Addr = env("VPN_HOST_ALIAS")?.parse().map_err(|_| bad())?;
    if encoded.is_empty()
        || encoded.len() > 1024
        || !encoded
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c))
        || session == 443
        || link.port() == 443
        || alias == *link.ip()
        || session == 0
        || session == link.port()
        || link.port() == 0
        || alias.is_unspecified()
        || link.ip().is_unspecified()
    {
        return Err(bad());
    }
    let binding = Binding {
        deadline: Instant::now(),
        auth: format!("Basic {encoded}"),
        link,
        alias,
        session,
        client: ureq::AgentBuilder::new()
            .redirects(0)
            .try_proxy_from_env(false)
            .timeout(Duration::from_secs(3))
            .build(),
    };
    Ok((peer, binding))
}

// The scheduled socket check stays cheap. On demand the census additionally
// verifies authenticated reads through the broker's own private binding,
// including the provider patch. Only a verdict leaves this process.
fn healthy(interface: &Value, clients: &Value) -> bool {
    interface["firewallEnabled"] == true
        && clients["inventory"].as_array().is_some_and(|rows| {
            rows.iter().all(|row| {
                row["id"].as_u64().is_some_and(|id| id > 0)
                    && row["address"]
                        .as_str()
                        .is_some_and(|s| s.parse::<Ipv4Addr>().is_ok())
                    && row["peer"].as_str().is_some_and(valid_key)
                    && row["legacy"].is_boolean()
            })
        })
}
pub(super) fn probe() -> io::Result<()> {
    std::os::unix::net::UnixStream::connect(SOCKET)?;
    let (_, mut binding) = configured()?;
    binding.deadline = Instant::now() + Duration::from_secs(6);
    let failed = || io::Error::other("VPN enrollment provider unavailable");
    let interface = binding.get("admin/interface").ok_or_else(failed)?;
    let clients = binding.inventory().ok_or_else(failed)?;
    if !healthy(&interface, &clients) {
        return Err(failed());
    }
    Ok(())
}
pub fn run() -> io::Result<()> {
    let (peer, binding) = configured()?;
    let binding = Arc::new(Mutex::new(binding));
    super::listener::listen(SOCKET, 1, Duration::from_secs(7), move |mut client| {
        let binding = Arc::clone(&binding);
        let deadline = Instant::now() + Duration::from_secs(6);
        async move {
            if client.peer_cred()?.uid() != peer {
                return Ok(());
            }
            let mut frame = Vec::with_capacity(98);
            (&mut client).take(98).read_to_end(&mut frame).await?;
            if !matches!(frame.len(), 81 | 97) {
                return Ok(());
            }
            let reply = tokio::task::spawn_blocking(move || {
                let mut bound = binding.try_lock().ok()?;
                bound.deadline = deadline;
                bound.process(&frame)
            })
            .await;
            if let Ok(Some(bytes)) = reply {
                client.write_all(&bytes).await?;
            }
            Ok(())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vpn_probe_requires_patched_provider_and_firewall() {
        let ok = json!({"firewallEnabled":true});
        let empty = json!({"inventory":[]});
        assert!(healthy(&ok, &empty));
        assert!(!healthy(&json!({"firewallEnabled":false}), &empty));
        assert!(!healthy(&ok, &json!([])));
        assert!(!healthy(&ok, &json!({"inventory":[{"id":1}]})));
        let row = json!({"id":1,"address":"10.0.0.2","peer":format!("{}=","a".repeat(43)),"legacy":false});
        assert!(healthy(&ok, &json!({"inventory":[row]})));
    }
    #[test]
    fn a_key_that_is_another_clients_does_not_hold_a_cleanup() {
        let names = ["dd-tag".to_owned(), "dv-tag".to_owned()];
        let row = |name: &str, key: &str| json!({"name":name,"publicKey":key});
        let of = |rows: Value| withdrawn(&rows, &names, "ours");
        assert_eq!(of(json!([])), Some(false));
        assert_eq!(of(json!([row("phone", "theirs")])), Some(false));
        assert_eq!(of(json!([row("phone", "ours")])), Some(true));
        // Ours is still there, whatever key it has now.
        assert_eq!(of(json!([row("dd-tag", "ours")])), None);
        assert_eq!(of(json!([row("phone", "ours"), row("dv-tag", "x")])), None);
        assert_eq!(of(json!({})), None);
        assert_eq!(of(json!([{"name":"phone"}])), None);
    }
    #[test]
    fn enrollment_firewall_separates_session_from_private_https() {
        let link = "192.0.2.2:12345".parse().unwrap();
        let alias = "192.0.2.3".parse().unwrap();
        assert_eq!(
            Purpose::Device.firewall(link, alias, 12346),
            ["192.0.2.3:12345/tcp", "192.0.2.2:443/tcp"]
        );
        assert_eq!(
            Purpose::Machine.firewall(link, alias, 12346),
            ["192.0.2.3:12345/tcp", "192.0.2.3:12346/tcp"]
        );
        assert_ne!(Purpose::Machine.name("tag"), Purpose::Device.name("tag"));
    }
}
