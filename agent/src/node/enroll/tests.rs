use std::path::Path;

use super::*;
use crate::core::role::Role;
use crate::link::LinkState;
use daedalus_core::wireguard::PeerConfig;

fn fp(n: u8) -> String {
    crate::identity::format_fingerprint(&[n; 32])
}

fn wg(n: u8) -> String {
    crate::node::tunnel::wg_key(&[n; 32])
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("daedalus-enroll-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn files(dir: &Path) -> Files {
    Files {
        tunnel: dir.join("tunnel.toml"),
        config: dir.join("config.toml"),
        policy: dir.join("policy.json"),
    }
}

/// A machine paired with the box (`fp(1)`) and, when `linked`, approved.
fn node(f: &Files, linked: bool) -> Shared {
    crate::node::pair::Pairing::new(&fp(1), Some("box.lan:7788"))
        .unwrap()
        .write_at(&f.config)
        .unwrap();
    let s = Shared::new(
        Role::plain(),
        crate::core::facts::Facts::default(),
        crate::core::state::State::default(),
        crate::link::wire::Policy::default(),
        crate::util::Shutdown::new(),
    );
    crate::node::pair::reload(&s, &f.config).unwrap();
    s.link.set_status(|l| {
        l.connected = linked;
        l.state = Some(if linked {
            LinkState::Approved
        } else {
            LinkState::Pending
        });
    });
    s
}

/// What the box answers for `peer`: its link on 192.168.0.2:7788.
fn remote(peer: &str) -> Remote {
    Remote {
        address: "192.168.0.2:7788".parse().unwrap(),
        peer: PeerConfig {
            client_public_key: peer.into(),
            address: "10.8.0.5/32".into(),
            server_public_key: wg(3),
            preshared_key: Some(wg(4)),
            endpoint: "192.0.2.1:51820".into(),
            allowed_ips: vec!["192.168.0.2/32".into()],
        },
    }
}

/// Ask for a tunnel, the link answering with `answer` of the key it was sent.
fn ask(
    s: &Shared,
    f: &Files,
    answer: impl FnOnce(&str) -> Result<Remote, String> + Send,
) -> Result<String, ApiError> {
    std::thread::scope(|t| {
        t.spawn(|| loop {
            if let Some((key, reply)) = s.link.take_tunnel() {
                let _ = reply.send(answer(&key));
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        });
        tunnel(s, f)
    })
}

#[test]
fn only_the_operator_asks_for_a_tunnel_or_leaves() {
    assert!(may_enroll(Some(&Peer::Uid(0))));
    assert!(may_enroll(Some(&Peer::Uid(crate::os::own_uid().unwrap()))));
    assert!(!may_enroll(Some(&Peer::Uid(4_000_000))));
    assert!(!may_enroll(None));
}

#[test]
fn an_approved_machine_gets_a_tunnel_and_leaving_takes_it_down() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("flow");
    let f = files(&dir);
    std::fs::write(&f.config, "# mine\ntelemetry = \"minimal\"\n").unwrap();

    // Not approved: nothing is asked.
    let waiting = node(&f, false);
    let e = tunnel(&waiting, &f).unwrap_err();
    assert!(e.msg.contains("must have approved"), "{}", e.msg);
    assert!(waiting.link.take_tunnel().is_none() && !f.tunnel.exists());

    let s = node(&f, true);
    // The box refused.
    let e = ask(&s, &f, |_| Err("the VPN is off".into())).unwrap_err();
    assert!(e.msg.contains("the VPN is off"), "{}", e.msg);
    // Another machine's peer, a tunnel that reaches more than the box, a
    // controller outside it: refused, and nothing written.
    type Answer = fn(&str) -> Remote;
    let bad: [(&str, Answer); 4] = [
        ("another peer", |_| remote(&wg(9))),
        ("AllowedIPs 0.0.0.0/0", |k| {
            let mut r = remote(k);
            r.peer.allowed_ips = vec!["0.0.0.0/0".into()];
            r
        }),
        ("a controller outside the tunnel", |k| Remote {
            address: "192.168.0.9:7788".parse().unwrap(),
            ..remote(k)
        }),
        ("no port", |k| Remote {
            address: "192.168.0.2:0".parse().unwrap(),
            ..remote(k)
        }),
    ];
    let before = std::fs::read_to_string(&f.config).unwrap();
    for (why, answer) in bad {
        assert!(ask(&s, &f, move |k| Ok(answer(k))).is_err(), "{why}");
        assert!(!f.tunnel.exists(), "{why}: written");
        assert_eq!(std::fs::read_to_string(&f.config).unwrap(), before, "{why}");
        assert!(matches!(s.link.dialer(), Dialer::Direct), "{why}");
    }

    // Made: the file is root's, the link goes through it, the pin is the
    // one it was paired with.
    ask(&s, &f, |k| Ok(remote(k))).unwrap();
    let mode = std::fs::metadata(&f.tunnel).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let text = std::fs::read_to_string(&f.config).unwrap();
    assert!(text.starts_with("# mine\ntelemetry = \"minimal\"\n"));
    let cfg = crate::core::config::load_at(&f.config).unwrap();
    assert_eq!(cfg.settings_key.as_deref(), Some(fp(1).as_str()));
    assert_eq!(cfg.settings_address.as_deref(), Some("192.168.0.2:7788"));
    assert!(matches!(s.link.dialer(), Dialer::Tunnel(_)));
    assert_eq!(s.link.tunnel_status().unwrap().address, "10.8.0.5");
    // Asked again: it has one.
    assert!(tunnel(&s, &f).unwrap().contains("already"));

    // The service starting again takes the tunnel up from the file.
    let again = node(&f, false);
    start(&again, &f);
    assert!(matches!(again.link.dialer(), Dialer::Tunnel(_)));
    // Paired with another box while it ran: `pair` took the file away.
    std::fs::rename(&f.tunnel, dir.join("kept")).unwrap();
    drop_stale_tunnel(&again, &f);
    assert!(matches!(again.link.dialer(), Dialer::Direct));
    std::fs::rename(dir.join("kept"), &f.tunnel).unwrap();

    // Leaving, with the box out of reach: everything of it goes.
    std::fs::write(&f.policy, "{}").unwrap();
    s.link.set_status(|l| l.connected = false);
    assert!(leave(&s, &f)
        .unwrap()
        .ends_with(crate::remove::STILL_LISTED));
    assert_eq!(s.settings.raw_policy(), paths::node_policy(false, None));
    let allow = s.settings.allow();
    assert!(crate::core::allow::Entry::all().all(|e| !allow.permits(e)));
    for p in [&f.tunnel, &f.policy] {
        assert!(!p.exists(), "{}", p.display());
    }
    let cfg = crate::core::config::load_at(&f.config).unwrap();
    assert!(cfg.settings_key.is_none() && cfg.settings_address.is_none());
    assert!(matches!(s.link.dialer(), Dialer::Direct));
    assert!(!s.link.keys().0.paired());
    // Left already is no error.
    assert!(!leave(&s, &f).unwrap().contains(crate::remove::STILL_LISTED));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_tunnel_config_that_does_not_parse_refuses_every_dial() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("broken");
    let f = files(&dir);
    std::fs::write(&f.tunnel, "address = 1\n").unwrap();
    std::fs::set_permissions(&f.tunnel, std::fs::Permissions::from_mode(0o600)).unwrap();
    let s = node(&f, false);
    start(&s, &f);
    assert!(matches!(s.link.dialer(), Dialer::Refused(_)));
    assert!(s.link.tunnel_status().unwrap().error.is_some());
    let _ = std::fs::remove_dir_all(dir);
}
