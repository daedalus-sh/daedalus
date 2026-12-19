use super::*;
use crate::controller::authority::Authority;
use daedalus_core::{identity::Identity, tunnel::wg_key};
use daedalus_store::ownership::{enrollment::Snapshot, Executor};
use std::{
    fs::{File, Permissions},
    io::Read,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{fs::PermissionsExt, process::CommandExt},
    },
    process::{Child, Command, Stdio},
    ptr::null_mut,
};

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn pair() -> Result<(File, File)> {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: openpty writes two owned descriptors. No name buffer.
    unsafe {
        ensure!(libc::openpty(&mut master, &mut slave, null_mut(), null_mut(), null_mut()) == 0);
        Ok((File::from_raw_fd(master), File::from_raw_fd(slave)))
    }
}

fn until(master: &mut File, marker: &str) -> Result<Zeroizing<String>> {
    let mut input = Zeroizing::new(String::new());
    let mut fd = libc::pollfd {
        fd: master.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    while !input.contains(marker) {
        let mut buf = [0; 4096];
        // SAFETY: a single live descriptor. Never report the transcript on failure.
        ensure!(
            input.len() < 8192 && unsafe { libc::poll(&mut fd, 1, 30000) } == 1,
            "terminal timeout"
        );
        let n = master.read(&mut buf)?;
        ensure!(n > 0);
        input.push_str(std::str::from_utf8(&buf[..n])?);
    }
    Ok(input)
}

fn launch(root: &Fixture, action: &str) -> Result<(File, Child)> {
    let redirect = action == "redirect";
    let (master, slave) = pair()?;
    let tty = fs::read_link(format!("/proc/self/fd/{}", slave.as_raw_fd()))?;
    let mut command = Command::new(env::current_exe()?);
    command
        .args([
            "--exact",
            "controller::enrollment::issuance::tests::migration_over_lan_ssh",
        ])
        .env_clear()
        .env("TEST_SSH_CHILD", action)
        .env("SSH_CONNECTION", "192.168.1.20 43210 192.168.1.5 22")
        .env("SSH_TTY", tty)
        .env("DAEDALUS_WEB_SIGNIN", "alongside")
        .env("DAEDALUS_AGENT_DATA_DIR", &root.0)
        .env("DAEDALUS_CONTROLLER_STORE", root.0.join("store"))
        .env("DAEDALUS_ENROLLMENT_AUTHORITY", root.0.join("authority"))
        .env("DAEDALUS_ENROLLMENT_WITNESS", root.0.join("witness"))
        .env("DAEDALUS_ENROLLMENT_GENERATION", "2")
        .stdin(slave.try_clone()?)
        .stdout(if redirect {
            Stdio::null()
        } else {
            Stdio::from(slave.try_clone()?)
        })
        .stderr(slave);
    // SAFETY: only async-signal-safe syscalls before exec. Attach the new
    // session to its own slave terminal like an interactive SSH login.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok((master, command.spawn()?))
}

#[test]
fn migration_over_lan_ssh() -> Result<()> {
    match env::var("TEST_SSH_CHILD").as_deref() {
        Ok("redirect") => {
            ensure!(Terminal::open().is_err());
            return Ok(());
        }
        Ok("interactive") => return run_ssh(),
        Ok("manage") => return manage::run_ssh(),
        _ => {}
    }
    let root = Fixture(env::temp_dir().join(format!("issuer-{}", Identity::generate().node_id())));
    fs::create_dir(&root.0)?;
    let (_master, mut refused) = launch(&root, "redirect")?;
    ensure!(refused.wait()?.success());
    let authority = root.0.join("authority");
    let witness = root.0.join("witness");
    fs::create_dir(&authority)?;
    fs::create_dir(&witness)?;
    for (path, mode) in [(&root.0, 0o755), (&authority, 0o755), (&witness, 0o700)] {
        fs::set_permissions(path, Permissions::from_mode(mode))?;
    }
    let server = identity::load_or_create_at(&root.0.join(identity::FILE))?;
    let site = "1".repeat(32);
    let body = format!(
        r#"{{"controller":"{}","generation":1,"nonce":"{}","site":"{}","version":1}}"#,
        server.public_key_hex(),
        "2".repeat(32),
        site
    );
    let record = authority.join("record");
    fs::write(
        &record,
        format!("{body}\n{}\n", hex::encode(Sha256::digest(&body))),
    )?;
    fs::set_permissions(&record, Permissions::from_mode(0o644))?;
    if root.0.metadata()?.uid() != 0 {
        // Run the trusted path as namespace root in the offline container.
        ensure!(Authority::load(&authority, &server).is_err());
        return Ok(());
    }
    let a = Authority::load(&authority, &server)?;
    let db = root.0.join("store");
    let password = Identity::generate().node_id();
    let owner: Zeroizing<[u8; 32]> = {
        let people = People::open(&db)?;
        let setup = people.mint_setup_code(now()?)?.unwrap();
        let (token, actor) = people.setup(&setup, "owner", &password, now()?)?.unwrap();
        people
            .add(&actor, "recipient", Role::Member, &password, now()?)?
            .unwrap();
        Zeroizing::new(Sha256::digest(token.as_str()).into())
    };
    let mut store = Store::open(&db)?;
    let legacy = a.fence(Executor::Legacy, 1);
    store.enroll_family(legacy)?;
    store.pause(legacy)?;
    let snapshot = Snapshot::parse(
        br#"{"node_tokens":[],"node_tunnels":[],"node_pair_tickets":[],"enroll_codes":[]}"#,
    )?;
    let ck = snapshot.checkpoint()?;
    store.import_enrollment(legacy, &snapshot, &ck)?;
    let rust = store.transfer(legacy, Executor::Rust, &ck, &ck)?;
    store.resume(rust, &ck)?;
    store.enable_invitations(rust)?;
    store.initialize_enrollment_witness(&witness, rust)?;

    for (username, join) in [("recipient", false), ("owner", false), ("owner", true)] {
        let machine = Identity::generate();
        let (mut terminal, mut child) = launch(&root, "interactive")?;
        until(&mut terminal, "owner username: ")?;
        writeln!(terminal, "{username}")?;
        until(&mut terminal, "(hidden): ")?;
        writeln!(terminal, "{password}")?;
        if username != "owner" {
            let refused = until(&mut terminal, "test result:")?;
            ensure!(!refused.contains(&password) && !refused.contains("Invite which"));
            ensure!(!child.wait()?.success());
            continue;
        }
        let prompt = until(&mut terminal, "username? ")?;
        ensure!(!prompt.contains(&password));
        for (answer, next) in [
            ("recipient", "machine/device"),
            ("machine", "remote/local"),
            ("remote", "hex digits"),
        ] {
            writeln!(terminal, "{answer}")?;
            until(&mut terminal, next)?;
        }
        writeln!(terminal, "{}", machine.public_key_hex())?;
        let review = until(&mut terminal, "Type issue")?;
        ensure!(
            review.contains(&server.fingerprint())
                && review.contains("recipient (member)")
                && review.contains(&machine.public_key_hex())
        );
        writeln!(terminal, "issue")?;
        let output = until(&mut terminal, "Press Return")?;
        let encoded = output
            .lines()
            .find(|s| s.starts_with('{'))
            .ok_or_else(|| anyhow!("no invitation"))?;
        let invitation: Invitation = serde_json::from_str(encoded)?;
        let mut host = Host {
            authority: &authority,
            witness: &witness,
            identity: &server,
            generation: 2,
            store: &mut store,
        };
        if join {
            join_mac(&mut host, &machine, invitation, &site)?;
            writeln!(terminal)?;
            ensure!(child.wait()?.success());
            host.open_link(machine.public_key().to_bytes(), Purpose::Machine)?;
            for account in ["recipient", "owner"] {
                let (mut terminal, mut child) = launch(&root, "manage")?;
                until(&mut terminal, "owner username: ")?;
                writeln!(terminal, "{account}")?;
                until(&mut terminal, "(hidden): ")?;
                writeln!(terminal, "{password}")?;
                if account == "recipient" {
                    let response = until(&mut terminal, "test result:")?;
                    ensure!(!response.contains("Signed grants") && !response.contains(&password));
                } else {
                    let response = until(&mut terminal, "Return to finish: ")?;
                    ensure!(
                        response.contains(&machine.public_key_hex())
                            && !response.contains(&password)
                    );
                    writeln!(terminal, "1")?;
                    until(&mut terminal, "Type revoke")?;
                    writeln!(terminal, "revoke")?;
                    until(&mut terminal, "Tunnel removal is unconfirmed")?;
                }
                ensure!(!child.wait()?.success());
            }
            manage::tests::exercise(&mut host, &owner, &site, &machine)?;
            continue;
        }
        let attempt = invitation.begin(
            &machine,
            Purpose::Machine,
            &site,
            Some(&identity::digest(&server.public_key().to_bytes())),
            Some(wg_key(&[7; 32])),
            now()?,
        )?;
        let hello = attempt.hello();
        ensure!(hello.scope.remote && hello.scope.role == "member" && hello.scope.person == 2);
        let challenge = host.challenge(hello, Purpose::Machine)?;
        let (proof, _) = attempt.prove(&machine, challenge, now()?)?;
        writeln!(terminal)?;
        ensure!(child.wait()?.success());
        let invitation: Invitation = serde_json::from_str(encoded)?;
        let attempt = invitation.begin(
            &machine,
            Purpose::Machine,
            &site,
            None,
            Some(wg_key(&[7; 32])),
            now()?,
        )?;
        ensure!(host.challenge(attempt.hello(), Purpose::Machine).is_err());
        ensure!(host
            .redeem_remote(proof, Purpose::Machine, |_, _| panic!(
                "revoked consent reached provider"
            ))
            .is_err());
    }
    Ok(())
}

// Real client and signed exchange, inert peer provider. No VPN or sockets.
fn join_mac(
    host: &mut Host<'_>,
    machine: &Identity,
    invitation: Invitation,
    site: &str,
) -> Result<()> {
    use crate::node::enroll::invited::{exchange, Remote};
    use daedalus_core::tunnel::{
        enrollment::{LocalKey, PeerConfig},
        testbox::{BOX, MACHINE},
    };
    let fingerprint = host.identity.fingerprint();
    let host = std::cell::RefCell::new(host);
    let joined = exchange(
        machine,
        invitation,
        site,
        Some(&fingerprint),
        || now().unwrap(),
        |hello| host.borrow_mut().challenge(hello, Purpose::Machine),
        |proof| {
            host.borrow_mut()
                .redeem_remote(proof, Purpose::Machine, |_, key| {
                    Ok(Remote {
                        address: std::net::SocketAddrV4::new(BOX, 7788),
                        peer: PeerConfig {
                            client_public_key: key.to_owned(),
                            address: MACHINE.into(),
                            server_public_key: LocalKey::generate().public_key(),
                            preshared_key: None,
                            endpoint: "example.invalid:51820".into(),
                            allowed_ips: vec![format!("{BOX}/32")],
                        },
                    })
                })
        },
    )?;
    ensure!(joined.controller.pin == fingerprint);
    Ok(())
}
