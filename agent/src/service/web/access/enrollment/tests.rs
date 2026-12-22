use super::*;
use crate::controller::enrollment::Approval;
use daedalus_core::{
    invitation::{Challenge, Receipt},
    tunnel::enrollment::{LocalKey, PeerConfig},
};
use daedalus_store::ownership::enrollment::Snapshot;
use hyper::{service::service_fn, Request as Http};
use hyper_util::rt::TokioIo;
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};

pub(in crate::service::web::access) struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(in crate::service::web::access) async fn send(
    gate: Arc<Gate>,
    req: Http<Body>,
) -> Result<(StatusCode, Vec<u8>)> {
    assert!(super::super::owns(req.uri().path()));
    let (client, server) = tokio::net::UnixStream::pair()?;
    tokio::spawn(async move {
        let service = service_fn(move |req: Http<Incoming>| {
            let gate = gate.clone();
            async move {
                let (parts, body) = req.into_parts();
                gate.handle(parts, body).await
            }
        });
        let _ = hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .serve_connection(TokioIo::new(server), service)
            .await;
    });
    let (mut tx, connection) = hyper::client::conn::http1::handshake(TokioIo::new(client)).await?;
    tokio::spawn(connection);
    let res = tx.send_request(req).await?;
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    Ok((
        res.status(),
        res.into_body().collect().await?.to_bytes().to_vec(),
    ))
}
pub(in crate::service::web::access) fn post<T: serde::Serialize>(
    path: &str,
    input: &T,
) -> Http<Body> {
    Http::post(path)
        .header("content-type", "application/json")
        .body(full(serde_json::to_vec(input).unwrap()))
        .unwrap()
}

#[test]
fn no_browser_credentials_or_query_or_legacy_callback() {
    assert!(!owns("/api/agent/enroll"));
    assert!(!owns("/api/agent/enroll/redeem/"));
    for header in [
        "origin",
        "sec-fetch-site",
        "authorization",
        "cookie",
        "content-encoding",
        "x-reader-token",
    ] {
        let req = Http::head(CHALLENGE)
            .header(header, "present")
            .body(())
            .unwrap();
        assert!(parse(&req.into_parts().0, &[]).is_err());
    }
    for req in [
        Http::get(CHALLENGE),
        Http::head(REDEEM),
        Http::head(format!("{CHALLENGE}?other")),
        Http::post(REDEEM),
    ] {
        assert!(parse(&req.body(()).unwrap().into_parts().0, &[]).is_err());
    }
}

#[tokio::test]
async fn machine_proof_crosses_the_private_gate_once() -> Result<()> {
    exchange(
        Purpose::Machine,
        CHALLENGE,
        REDEEM,
        PAIR_CHALLENGE,
        PAIR_REDEEM,
    )
    .await
}

#[tokio::test]
async fn device_pair_ticket_cannot_enroll_a_machine() -> Result<()> {
    exchange(
        Purpose::Device,
        PAIR_CHALLENGE,
        PAIR_REDEEM,
        CHALLENGE,
        REDEEM,
    )
    .await
}

/// The browser's session check while a machine's report keeps the witness:
/// the store cannot say, which is no answer about the session.
async fn a_busy_witness_never_says_signed_out(
    file: &Path,
    witness: &Path,
    host: Authority,
) -> Result<()> {
    struct Guard(Authority, PathBuf);
    impl daedalus_people::EnrollmentAuthority for Guard {
        fn fence(&self) -> daedalus_store::ownership::Fence<'_> {
            self.0.fence(Executor::Rust, 2)
        }
        fn witness(&self) -> &Path {
            &self.1
        }
    }
    let people = People::open_guarded(file, Box::new(Guard(host, witness.into())))?;
    let gate = Gate::new(Some(Arc::new(people)), "https://example.invalid");
    let mut headers = HeaderMap::new();
    let cookie = format!("{COOKIE_SECURE}={}", "A".repeat(43));
    headers.insert(header::COOKIE, cookie.parse()?);
    let access = Access::SignIn;
    assert_eq!(gate.decide(&headers, access).await?, Decision::Absent);
    let hold = fs::File::open(witness)?;
    hold.lock()?;
    let refused = gate.decide(&headers, access).await.unwrap_err();
    assert!(refused.is::<Down>());
    Ok(())
}

type Built = (Scratch, Enrollment, Arc<People>);
/// A controller store with its people, authority and witness, and the door
/// over it. None unless root, as the authority's record must be.
pub(in crate::service::web::access) fn paired_store(
    server: &Identity,
    people_in: impl FnOnce(&People) -> Result<()>,
) -> Result<Option<Built>> {
    let dir = Scratch(std::env::temp_dir().join(format!("private-login-{}", server.node_id())));
    fs::create_dir(&dir.0)?;
    let root = dir.0.join("authority");
    let witness = dir.0.join("witness");
    let file = dir.0.join("db");
    fs::create_dir(&root)?;
    fs::create_dir(&witness)?;
    for (path, mode) in [(&dir.0, 0o755), (&root, 0o755), (&witness, 0o700)] {
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    let record = root.join("record");
    let body = format!(
        r#"{{"controller":"{}","generation":1,"nonce":"{}","site":"{}","version":1}}"#,
        server.public_key_hex(),
        "b".repeat(32),
        "a".repeat(32),
    );
    fs::write(
        &record,
        format!("{body}\n{}\n", hex::encode(Sha256::digest(body.as_bytes()))),
    )?;
    fs::set_permissions(&record, fs::Permissions::from_mode(0o644))?;
    if fs::metadata(&dir.0)?.uid() != 0 {
        assert!(Authority::load(&root, server).is_err());
        return Ok(None);
    }
    let people = Arc::new(People::open(&file)?);
    people_in(&people)?;
    let mut db = Store::open(&file)?;
    let a = Authority::load(&root, server)?;
    let old = a.fence(Executor::Legacy, 1);
    db.enroll_family(old)?;
    db.pause(old)?;
    let snapshot = Snapshot::parse(
        br#"{"node_tokens":[],"node_tunnels":[],"node_pair_tickets":[],"enroll_codes":[]}"#,
    )?;
    let checkpoint = snapshot.checkpoint()?;
    db.import_enrollment(old, &snapshot, &checkpoint)?;
    let f = db.transfer(old, Executor::Rust, &checkpoint, &checkpoint)?;
    db.resume(f, &checkpoint)?;
    db.enable_invitations(f)?;
    db.initialize_enrollment_witness(&witness, f)?;
    db.witnessed_enrollment(&witness, f, |s| s.bind_legacy_peers(f, &[], &[]))?;
    let enrollment = Enrollment {
        authority: root,
        witness,
        file,
        identity: server.clone(),
        generation: 2,
        provider: None,
        slot: Semaphore::new(1),
        tickets: Mutex::default(),
    };
    Ok(Some((dir, enrollment, people)))
}
impl Enrollment {
    pub(in crate::service::web::access) fn with_vpn(
        self,
        provision: impl Fn(Purpose, &[u8; 32], &str) -> Result<Remote> + Send + Sync + 'static,
        remove: impl Fn(&[u8; 32], &str) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self {
            provider: Some(Vpn {
                provision: Box::new(provision),
                remove: Box::new(remove),
            }),
            ..self
        }
    }
}

async fn exchange(
    purpose: Purpose,
    challenge_path: &str,
    redeem_path: &str,
    wrong_challenge: &str,
    wrong_redeem: &str,
) -> Result<()> {
    let server = Identity::generate();
    let client = Identity::generate();
    let session = [5; 32];
    let Some((_dir, enrollment, people)) = paired_store(&server, |_| {
        let at = now();
        let mut db = Store::open(
            &std::env::temp_dir().join(format!("private-login-{}/db", server.node_id())),
        )?;
        db.setup_code_mint(&[2; 32], at, 600)?;
        db.setup_first_owner(
            &[2; 32],
            "fixture",
            "$argon2id$fixture",
            &session,
            at,
            TIMING,
        )?;
        Ok(())
    })?
    else {
        return Ok(());
    };
    let (root, witness, file) = (
        enrollment.authority.clone(),
        enrollment.witness.clone(),
        enrollment.file.clone(),
    );
    let site = "a".repeat(32);
    let record = root.join("record");
    let mut gate = Gate::new(Some(people), "https://example.invalid");
    let mut db = Store::open(&file)?;
    let a = Authority::load(&root, &server)?;
    if purpose == Purpose::Machine {
        a_busy_witness_never_says_signed_out(&file, &witness, a).await?;
    } else {
        drop(a);
    }
    let mut host = Host {
        authority: &root,
        witness: &witness,
        identity: &server,
        generation: 2,
        store: &mut db,
    };
    let id = client.public_key().to_bytes();
    let i = host.issue(
        &session,
        Approval {
            person: 1,
            role: Role::Owner,
            purpose,
            key: id,
            remote: true,
        },
    )?;
    let local = LocalKey::generate();
    let peer = local.public_key();
    let attempt = i.begin(&client, purpose, &site, None, Some(peer.clone()), now())?;
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let provider = move |verified: Purpose, _: &[u8; 32], requested: &str| {
        assert!(verified == purpose);
        assert!(requested == peer);
        observed.fetch_add(1, Ordering::SeqCst);
        Ok(Remote {
            address: "192.0.2.1:7788".parse()?,
            peer: PeerConfig {
                client_public_key: requested.into(),
                address: "10.0.0.2/32".into(),
                server_public_key: LocalKey::generate().public_key(),
                preshared_key: None,
                endpoint: "127.0.0.1:51820".into(),
                allowed_ips: vec!["192.0.2.1/32".into()],
            },
        })
    };
    gate.enrollment = Some(Arc::new(
        enrollment.with_vpn(provider, |_, _| anyhow::bail!("no removal here")),
    ));
    if purpose == Purpose::Device {
        // The page's half of a phone's join has its own tests (phones/tests.rs).
        gate.enrollment
            .as_ref()
            .unwrap()
            .tickets()
            .approved_for_test(id, local.public_key(), now() + 60);
    }
    let probe = || Http::head(challenge_path).body(full("")).unwrap();
    let mut plain = Gate::new(gate.people.get().cloned(), "http://localhost");
    plain.enrollment = gate.enrollment.clone();
    assert_eq!(send(Arc::new(plain), probe()).await?.0, 503);
    let gate = Arc::new(gate);
    assert_eq!(send(gate.clone(), probe()).await?.0, 204);
    let hello = attempt.hello();
    assert_eq!(
        send(gate.clone(), post(wrong_challenge, &hello)).await?.0,
        403
    );
    let mut browser = post(challenge_path, &hello);
    browser
        .headers_mut()
        .insert(header::COOKIE, HeaderValue::from_static("ignored"));
    assert_eq!(send(gate.clone(), browser).await?.0, 400);
    let (status, bytes) = send(gate.clone(), post(challenge_path, &hello)).await?;
    assert_eq!(status, 200);
    let challenge: Challenge = serde_json::from_slice(&bytes)?;
    let (proof, pending) = attempt.prove(&client, challenge, now())?;
    assert!(host.open_link(id, purpose).is_err());
    assert_eq!(send(gate.clone(), post(wrong_redeem, &proof)).await?.0, 403);
    let (status, bytes) = send(gate.clone(), post(redeem_path, &proof)).await?;
    assert_eq!(status, 200);
    let receipt: Receipt<Remote> = serde_json::from_slice(&bytes)?;
    let (_, remote) = pending.accept(receipt, now())?;
    assert!(local.finish(remote.peer).is_ok());
    assert!(host.open_link(id, purpose).is_ok());
    assert_eq!(send(gate.clone(), post(redeem_path, &proof)).await?.0, 403);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    use crate::controller::enrollment::cleanup::poll_without_provider;
    let stamp = || fs::read(witness.join("current"));
    let idle = stamp()?;
    poll_without_provider(&host, file.clone())?;
    assert!(stamp()? == idle);
    let grant = host.open_link(id, purpose)?;
    host.revoke(&session, &grant.exchange())?;
    assert!(host.open_link(id, purpose).is_err());
    assert!(poll_without_provider(&host, file.clone()).is_err());
    assert!(poll_without_provider(&host, file.clone()).is_err());
    // The missing provider did not clear the outstanding effect.
    assert_eq!(host.reconcile(|_, _| Ok(()))?, 1);
    poll_without_provider(&host, file)?;
    fs::write(&record, "invalid")?;
    assert_eq!(send(gate, probe()).await?.0, 403);
    Ok(())
}
