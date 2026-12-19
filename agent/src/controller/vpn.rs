//! The controller never holds the provider password. Only an authenticated
//! machine or device enrollment may request a confined peer from this adapter.
use crate::node::enroll::invited::Remote;
use anyhow::{ensure, Result};
use daedalus_core::invitation::Purpose;
use daedalus_core::tunnel::{parse_wg_key, wg_key};
use daedalus_store::{
    ownership::{
        enrollment::handoff::bindings::{LegacyClient, LegacyPeer},
        Fence,
    },
    Store,
};
use std::{
    io::{Read, Write},
    net::{Shutdown, SocketAddrV4},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};
use zeroize::Zeroizing;

pub struct Provider {
    socket: PathBuf,
    uid: u32,
    link: SocketAddrV4,
}
impl Provider {
    pub fn configured() -> Result<Option<Self>> {
        use std::env::var_os;
        let fields = (
            var_os("DAEDALUS_VPN_SOCKET"),
            var_os("DAEDALUS_VPN_UID"),
            var_os("DAEDALUS_VPN_LINK"),
        );
        let (socket, uid, link) = match fields {
            (None, None, None) => return Ok(None),
            (Some(s), Some(u), Some(l)) => (PathBuf::from(s), u, l),
            _ => anyhow::bail!("incomplete VPN adapter binding"),
        };
        let uid = uid
            .to_str()
            .and_then(|u| u.parse::<u32>().ok())
            .filter(|u| *u > 0)
            .ok_or_else(|| anyhow::anyhow!("invalid adapter uid"))?;
        let link = link
            .to_str()
            .and_then(|l| l.parse::<SocketAddrV4>().ok())
            .filter(|l| l.port() != 0 && !l.ip().is_unspecified())
            .ok_or_else(|| anyhow::anyhow!("invalid link"))?;
        ensure!(socket.is_absolute(), "invalid VPN socket");
        Ok(Some(Self { socket, uid, link }))
    }
    fn call(&self, verb: u8, exchange: &[u8; 32], key: &str) -> Result<Zeroizing<Vec<u8>>> {
        let bytes = parse_wg_key(key).map_err(|_| anyhow::anyhow!("invalid peer"))?;
        ensure!(bytes != [0; 32] && wg_key(&bytes) == key, "invalid peer");
        let mut frame = Vec::with_capacity(81);
        frame.extend_from_slice(b"VP01");
        frame.push(verb);
        frame.extend_from_slice(exchange);
        frame.extend_from_slice(key.as_bytes());
        self.send(&frame)
    }

    fn send(&self, frame: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let mut pipe = UnixStream::connect(&self.socket)?;
        ensure!(
            crate::os::peer_uid(&pipe) == Some(self.uid),
            "wrong VPN adapter"
        );
        pipe.set_read_timeout(Some(Duration::from_secs(7)))?;
        pipe.set_write_timeout(Some(Duration::from_secs(2)))?;
        pipe.write_all(frame)?;
        pipe.shutdown(Shutdown::Write)?;
        let mut reply = Zeroizing::new(Vec::new());
        pipe.take(4097).read_to_end(&mut reply)?;
        ensure!(
            !reply.is_empty() && reply.len() <= 4096,
            "VPN operation requires reconciliation"
        );
        Ok(reply)
    }
    pub fn provision(&self, purpose: Purpose, exchange: &[u8; 32], key: &str) -> Result<Remote> {
        // An older broker rejects the device verb. Never retry as a machine.
        let verb = match purpose {
            Purpose::Machine => 1,
            Purpose::Device => 5,
        };
        let response = self.call(verb, exchange, key)?;
        let remote: Remote = serde_json::from_slice(&response)
            .map_err(|_| anyhow::anyhow!("invalid VPN receipt"))?;
        ensure!(
            remote.address == self.link
                && remote.peer.allowed_ips == [format!("{}/32", self.link.ip())]
                && remote.peer.client_public_key == key,
            "wrong VPN binding"
        );
        Ok(remote)
    }
    pub fn remove(&self, exchange: &[u8; 32], key: &str) -> Result<()> {
        ensure!(
            self.call(2, exchange, key)?.as_slice() == b"absent",
            "peer cleanup not verified"
        );
        Ok(())
    }

    // VP02 binds the imported full application identity and its derived
    // node id to the provider id and IPv4. Lookup never supplies the expected
    // peer. Only withdrawal may carry a previously observed key.
    fn legacy(&self, client: &LegacyClient, peer: Option<&[u8; 32]>) -> Result<Zeroizing<Vec<u8>>> {
        let digest = crate::identity::digest(&client.identity);
        ensure!(
            client.identity != [0; 32]
                && crate::identity::node_id_of(&client.identity) == client.node_id
                && client.client_id > 0
                && !client.address.is_unspecified()
                && peer.is_none_or(|key| *key != [0; 32] && key != &client.identity),
            "invalid machine binding"
        );
        let mut frame = [0; 97];
        frame[..4].copy_from_slice(b"VP02");
        frame[4] = if peer.is_some() { 4 } else { 3 };
        frame[5..37].copy_from_slice(&client.identity);
        frame[37..45].copy_from_slice(&digest[..8]);
        frame[45..49].copy_from_slice(&client.client_id.to_be_bytes());
        frame[49..53].copy_from_slice(&client.address.octets());
        if let Some(key) = peer {
            frame[53..].copy_from_slice(wg_key(key).as_bytes());
        }
        self.send(&frame)
    }

    /// Read through the current authority and witness. Inventory is for
    /// comparison only and never conveys permission to delete a client.
    pub fn legacy_inventory(&self, store: &Store, f: Fence) -> Result<Vec<LegacyPeer>> {
        store
            .legacy_inventory(f)?
            .into_iter()
            .map(|c| {
                let reply = self.legacy(&c, None)?;
                let key = std::str::from_utf8(&reply)
                    .map_err(|_| anyhow::anyhow!("invalid provider key"))?;
                let peer =
                    parse_wg_key(key).map_err(|_| anyhow::anyhow!("invalid provider key"))?;
                ensure!(
                    peer != [0; 32] && peer != c.identity && wg_key(&peer) == key,
                    "invalid provider key"
                );
                Ok(LegacyPeer {
                    node_id: c.node_id,
                    identity: c.identity,
                    client_id: c.client_id,
                    address: c.address,
                    peer,
                })
            })
            .collect()
    }

    /// Called once inside witnessed_enrollment. Independently re-read every
    /// peer before sealing the reviewed inventory in the store.
    pub fn bind_legacy_peers(
        &self,
        store: &mut Store,
        f: Fence,
        reviewed: &[LegacyPeer],
    ) -> Result<()> {
        let actual = self.legacy_inventory(store, f)?;
        store.bind_legacy_peers(f, reviewed, &actual)
    }

    /// Under witnessed_enrollment, read only immutable bindings for machines
    /// already withdrawn. A lost response leaves cleanup pending. A retry
    /// must observe absence again, including the live WireGuard interface.
    pub fn withdraw_legacy(&self, store: &mut Store, f: Fence) -> Result<usize> {
        let pending = store.withdrawn_tunnels(f)?;
        let mut complete = 0;
        for t in pending {
            let b = &t.binding;
            let client = LegacyClient {
                node_id: b.node_id.clone(),
                identity: b.identity,
                client_id: b.client_id,
                address: b.address,
            };
            if self
                .legacy(&client, Some(&b.peer))
                .is_ok_and(|reply| reply.as_slice() == b"absent")
            {
                store.acknowledge_tunnel_removal(f, &t)?;
                complete += 1;
            }
        }
        ensure!(
            store.withdrawn_tunnels(f)?.is_empty(),
            "legacy VPN removal requires reconciliation"
        );
        Ok(complete)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_store::ownership::{
        enrollment::Snapshot, machines::Settled, Admission, Executor, Request,
    };
    use serde_json::json;
    use std::{
        fs,
        os::unix::{
            fs::{DirBuilderExt, MetadataExt},
            net::UnixListener,
        },
    };

    #[test]
    fn signed_device_uses_a_distinct_verb_and_never_falls_back_to_machine() -> Result<()> {
        let root = std::env::temp_dir().join(format!("vpn-purpose-{}", crate::util::mint_id()));
        fs::DirBuilder::new().mode(0o700).create(&root)?;
        let provider = Provider {
            socket: root.join("vpn"),
            uid: root.metadata()?.uid(),
            link: "192.0.2.1:7788".parse()?,
        };
        let server = UnixListener::bind(&provider.socket)?;
        let responder = std::thread::spawn(move || -> Result<()> {
            for verb in [5, 1, 2] {
                let (mut conn, _) = server.accept()?;
                let mut bytes = Vec::new();
                conn.read_to_end(&mut bytes)?;
                ensure!(
                    bytes.len() == 81
                        && &bytes[..4] == b"VP01"
                        && bytes[4] == verb
                        && bytes[5..37] == [9; 32]
                        && &bytes[37..] == wg_key(&[7; 32]).as_bytes(),
                    "wrong purpose or peer"
                );
                if verb == 2 {
                    conn.write_all(b"absent")?;
                }
                // Simulate an older broker refusing the new operation.
            }
            Ok(())
        });
        let peer = wg_key(&[7; 32]);
        for purpose in [Purpose::Device, Purpose::Machine] {
            assert!(provider.provision(purpose, &[9; 32], &peer).is_err());
        }
        provider.remove(&[9; 32], &peer)?;
        responder.join().unwrap()?;
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn legacy_inventory_is_observed_twice_and_loss_never_acknowledges_removal() -> Result<()> {
        let root = std::env::temp_dir().join(format!("vpn-adapter-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root)?;
        let witness = root.join("witness");
        fs::DirBuilder::new().mode(0o700).create(&witness)?;
        let mut db = Store::open(&root.join("test"))?;
        db.people_enable()?;
        let identity = [9; 32];
        let id = crate::identity::node_id_of(&identity);
        let m = Fence {
            family: "machines",
            executor: Executor::Legacy,
            generation: 1,
            epoch: "test",
        };
        db.enroll_family(m)?;
        db.pause(m)?;
        let image = json!({"id":id,"public_key":hex::encode(identity),"hostname":"test","os":"macos","state":"approved"});
        let hash = db.import_machines(m, &[image.as_object().unwrap().clone()])?;
        let m = db.transfer(m, Executor::Rust, &hash, &hash)?;
        db.resume(m, &hash)?;
        let snapshot = Snapshot::parse(&serde_json::to_vec(&json!({
            "node_tokens":[],"node_pair_tickets":[],"enroll_codes":[],
            "node_tunnels":[{"node_id":id,"client_id":21,"address":"192.0.2.3","created_at":50}]
        }))?)?;
        let f = db.stage_enrollment("test", &snapshot, &snapshot)?;
        db.resume(f, &snapshot.checkpoint()?)?;
        db.enable_invitations(f)?;
        db.initialize_enrollment_witness(&witness, f)?;

        let provider = Provider {
            socket: root.join("vpn"),
            uid: root.metadata()?.uid(),
            link: "192.0.2.1:7788".parse()?,
        };
        let server = UnixListener::bind(&provider.socket)?;
        let responder = std::thread::spawn(move || -> Result<()> {
            let peer = wg_key(&[7; 32]);
            for n in 0..5 {
                let (mut conn, _) = server.accept()?;
                let mut bytes = Vec::new();
                conn.read_to_end(&mut bytes)?;
                ensure!(
                    bytes.len() == 97
                        && &bytes[..4] == b"VP02"
                        && bytes[5..37] == identity
                        && bytes[37..45] == crate::identity::digest(&identity)[..8]
                        && bytes[45..49] == 21i32.to_be_bytes()
                        && bytes[49..53] == [192, 0, 2, 3],
                    "wrong binding"
                );
                if n < 3 {
                    ensure!(
                        bytes[4] == 3 && bytes[53..] == [0; 44],
                        "lookup leaked a prior observation"
                    );
                    let response = if n == 1 {
                        wg_key(&[8; 32])
                    } else {
                        peer.clone()
                    };
                    conn.write_all(response.as_bytes())?;
                } else {
                    ensure!(
                        bytes[4] == 4 && &bytes[53..] == peer.as_bytes(),
                        "wrong withdrawal"
                    );
                    if n == 4 {
                        conn.write_all(b"absent")?;
                    }
                }
            }
            Ok(())
        });
        let reviewed =
            db.with_current_sessions(&witness, f, |s| provider.legacy_inventory(s, f))?;
        assert!(db
            .witnessed_enrollment(&witness, f, |s| provider.bind_legacy_peers(s, f, &reviewed))
            .is_err());
        db.witnessed_enrollment(&witness, f, |s| provider.bind_legacy_peers(s, f, &reviewed))?;
        let req = Request {
            principal: "test",
            operation: "machine.write",
            target: &id,
            key: "remove",
            intent: &[2; 32],
        };
        let Admission::New(run) = db.admit(m, req, true)? else {
            unreachable!()
        };
        db.begin_effect(m, run, req, true)?;
        db.write_enrolled_machines(&witness, f, m, run, &[(id.clone(), None)])?;
        db.settle(m, run, Settled::Applied)?;
        assert!(db
            .witnessed_enrollment(&witness, f, |s| provider.withdraw_legacy(s, f))
            .is_err());
        assert_eq!(db.withdrawn_tunnels(f)?.len(), 1);
        assert_eq!(
            db.witnessed_enrollment(&witness, f, |s| provider.withdraw_legacy(s, f))?,
            1
        );
        assert!(db.withdrawn_tunnels(f)?.is_empty());
        responder.join().unwrap()?;
        drop(db);
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
