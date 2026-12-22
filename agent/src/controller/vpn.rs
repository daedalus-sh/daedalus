//! The controller never holds the provider password. Only an authenticated
//! machine or device enrollment may request a confined peer from this adapter.
use crate::node::enroll::Remote;
use anyhow::{ensure, Result};
use daedalus_core::invitation::Purpose;
use daedalus_core::tunnel::{parse_wg_key, wg_key};
use daedalus_store::{
    ownership::{enrollment::handoff::bindings::LegacyPeer, Fence},
    Store,
};
use std::{
    io::{Read, Write},
    net::{Shutdown, SocketAddrV4},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

/// How long the broker may take over one request; it gives up after six.
const ANSWER: Duration = Duration::from_secs(7);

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
    fn call(
        &self,
        until: Instant,
        verb: u8,
        exchange: &[u8; 32],
        key: &str,
    ) -> Result<Zeroizing<Vec<u8>>> {
        let bytes = parse_wg_key(key).map_err(|_| anyhow::anyhow!("invalid peer"))?;
        ensure!(bytes != [0; 32] && wg_key(&bytes) == key, "invalid peer");
        let mut frame = Vec::with_capacity(81);
        frame.extend_from_slice(b"VP01");
        frame.push(verb);
        frame.extend_from_slice(exchange);
        frame.extend_from_slice(key.as_bytes());
        self.send(until, &frame)
    }

    /// The answer, by `until` and within `ANSWER`.
    fn send(&self, until: Instant, frame: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let left = until.saturating_duration_since(Instant::now()).min(ANSWER);
        ensure!(!left.is_zero(), "no time left for the VPN");
        let mut pipe = UnixStream::connect(&self.socket)?;
        ensure!(
            crate::os::peer_uid(&pipe) == Some(self.uid),
            "wrong VPN adapter"
        );
        pipe.set_read_timeout(Some(left))?;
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
        self.provision_by(Instant::now() + ANSWER, purpose, exchange, key)
    }
    pub fn provision_by(
        &self,
        until: Instant,
        purpose: Purpose,
        exchange: &[u8; 32],
        key: &str,
    ) -> Result<Remote> {
        // An older broker rejects the device verb. Never retry as a machine.
        let verb = match purpose {
            Purpose::Machine => 1,
            Purpose::Device => 5,
        };
        let response = self.call(until, verb, exchange, key)?;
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
        self.remove_by(Instant::now() + ANSWER, exchange, key)
    }
    pub fn remove_by(&self, until: Instant, exchange: &[u8; 32], key: &str) -> Result<()> {
        ensure!(
            self.call(until, 2, exchange, key)?.as_slice() == b"absent",
            "peer cleanup not verified"
        );
        Ok(())
    }

    // VP02 binds the imported full application identity and its derived
    // node id to the provider id, the IPv4 and the peer key sealed at import.
    fn legacy(&self, client: &LegacyPeer) -> Result<Zeroizing<Vec<u8>>> {
        let digest = crate::identity::digest(&client.identity);
        ensure!(
            client.identity != [0; 32]
                && crate::identity::node_id_of(&client.identity) == client.node_id
                && client.client_id > 0
                && !client.address.is_unspecified()
                && client.peer != [0; 32]
                && client.peer != client.identity,
            "invalid machine binding"
        );
        let mut frame = [0; 97];
        frame[..4].copy_from_slice(b"VP02");
        frame[4] = 4;
        frame[5..37].copy_from_slice(&client.identity);
        frame[37..45].copy_from_slice(&digest[..8]);
        frame[45..49].copy_from_slice(&client.client_id.to_be_bytes());
        frame[49..53].copy_from_slice(&client.address.octets());
        frame[53..].copy_from_slice(wg_key(&client.peer).as_bytes());
        self.send(Instant::now() + ANSWER, &frame)
    }

    /// Under witnessed_enrollment, read only immutable bindings for machines
    /// already withdrawn. A lost response leaves cleanup pending. A retry
    /// must observe absence again, including the live WireGuard interface.
    pub fn withdraw_legacy(&self, store: &mut Store, f: Fence) -> Result<usize> {
        let pending = store.withdrawn_tunnels(f)?;
        let mut complete = 0;
        for t in pending {
            if self
                .legacy(&t.binding)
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
        enrollment::{Snapshot, FAMILY},
        machines::Settled,
        Admission, Executor, Request,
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
        // Out of time: the broker is not asked at all.
        let late = provider.remove_by(Instant::now(), &[9; 32], &peer);
        assert!(late.unwrap_err().to_string().contains("no time left"));
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn a_lost_answer_never_acknowledges_a_legacy_removal() -> Result<()> {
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
        let hash = snapshot.checkpoint()?;
        let f = Fence {
            family: FAMILY,
            executor: Executor::Legacy,
            generation: 1,
            epoch: "test",
        };
        db.enroll_family(f)?;
        db.pause(f)?;
        db.import_enrollment(f, &snapshot, &hash)?;
        let f = db.transfer(f, Executor::Rust, &hash, &hash)?;
        db.resume(f, &hash)?;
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
            for n in 0..2 {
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
                ensure!(
                    bytes[4] == 4 && &bytes[53..] == peer.as_bytes(),
                    "wrong withdrawal"
                );
                if n == 1 {
                    conn.write_all(b"absent")?;
                }
            }
            Ok(())
        });
        let reviewed = LegacyPeer {
            node_id: id.clone(),
            identity,
            client_id: 21,
            address: "192.0.2.3".parse()?,
            peer: [7; 32],
        };
        let reviewed = std::slice::from_ref(&reviewed);
        db.witnessed_enrollment(&witness, f, |s| s.bind_legacy_peers(f, reviewed, reviewed))?;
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
