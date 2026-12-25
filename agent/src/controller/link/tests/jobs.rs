//! Where the jobs of the home live, as the link tells it, and the computers
//! that joined with an older agent.

use super::*;
use daedalus_core::jobs::{Job, JobHome};

/// A server that holds all five jobs, listening.
fn home(seed: u8) -> Ctl {
    let (id, events) = (id(seed), events());
    let registry =
        Arc::new(Registry::new(Arc::clone(&events), fast()).with_jobs(Job::ALL.to_vec()));
    let listener = listen("127.0.0.1:0".parse().unwrap(), &id, Arc::clone(&registry)).unwrap();
    Ctl {
        id,
        registry,
        listener,
        events,
    }
}

/// What a 0.46 or 0.47 agent reads of `hello`'s answer, as it was written then.
#[derive(serde::Deserialize)]
struct WelcomeBefore {
    proto: u32,
    node_id: String,
    state: NodeState,
    controller: ControllerId,
    policy: Option<crate::link::wire::Policy>,
}

#[test]
fn a_computer_that_joined_with_an_older_agent_is_served_as_before() {
    let ctl = home(210);
    let nid = id(211);
    approve(&ctl.registry, &nid, claude_policy());
    let client = ltls::Client::new(&nid).unwrap();
    let sock = TcpStream::connect(ctl.listener.local_addr).unwrap();
    let mut t = client
        .connect(sock, pin_of(&ctl.id), Duration::from_secs(5))
        .unwrap();
    // 0.47's own words.
    t.send(&format!(
        concat!(
            r#"{{"id":1,"m":"hello","p":{{"proto":1,"node_id":"{}","agent_version":"0.47.0","#,
            r#""os":"macos","arch":"aarch64","hostname":"Mac","mac":null,"lan_ip":null,"#,
            r#""facts":{{"os_name":"macOS","os_version":"27.0","cpu":"M4","memory_bytes":64}},"#,
            r#""capabilities":["claude.remote_control"],"telemetry":"full"}}}}"#
        ),
        nid.node_id()
    ))
    .unwrap();
    let line = loop {
        if let ltls::Recv::Line(l) = t.recv().unwrap() {
            break String::from_utf8(l).unwrap();
        }
    };
    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
    let w: WelcomeBefore = serde_json::from_value(v["ok"].clone()).unwrap();
    assert_eq!((w.proto, w.state), (PROTO, NodeState::Approved));
    assert_eq!(w.node_id, nid.node_id());
    assert_eq!(w.controller.fingerprint, ctl.id.fingerprint());
    assert!(w.policy.unwrap().claude_remote_control);
    // Beside them, for the ones that know: where all five jobs live.
    let jobs: Vec<JobHome> = serde_json::from_value(v["ok"]["jobs"].clone()).unwrap();
    assert_eq!(jobs.iter().map(|j| j.job).collect::<Vec<_>>(), Job::ALL);
    for j in &jobs {
        assert_eq!(
            (&j.key, &j.node_id),
            (&ctl.id.fingerprint(), &ctl.id.node_id())
        );
    }
}

#[test]
fn a_computer_remembers_where_the_jobs_live_with_nobody_there() {
    let ctl = home(212);
    let addr = ctl.listener.local_addr.to_string();
    let nid = id(213);
    approve(&ctl.registry, &nid, claude_policy());
    let files = scratch("remembers").join("config.toml");
    let cfg = Config {
        settings_address: Some(addr),
        settings_key: Some(ctl.id.fingerprint()),
        ..Config::default()
    };
    let start = || {
        let (shared, stop) = (node_shared(), Shutdown::new());
        let (s, st, nid, cfg, files) = (
            Arc::clone(&shared),
            stop.clone(),
            nid.clone(),
            cfg.clone(),
            files.clone(),
        );
        let thread = std::thread::spawn(move || {
            crate::node::link::run_loop_at(cfg, nid, facts(), s, st, &files)
        });
        (shared, stop, thread)
    };
    let jobs = |shared: &Shared| shared.link.status().map(|l| l.jobs).unwrap_or_default();
    let (shared, stop, thread) = start();
    wait_for("the jobs", 5, || jobs(&shared).len() == 5);
    stop.stop();
    thread.join().unwrap();
    let pin = ctl.id.fingerprint();
    drop(ctl.listener);

    // The next start, with every other computer off.
    let (shared, stop, thread) = start();
    wait_for("what it kept", 5, || jobs(&shared).len() == 5);
    assert!(jobs(&shared).iter().all(|j| j.key == pin));
    stop.stop();
    thread.join().unwrap();
}

/// The real thing: `OLD_AGENT` names a released 0.46 or 0.47 binary, which
/// joins this server from a config.toml of its own, and starts again from one
/// this release wrote.
#[test]
#[ignore = "needs OLD_AGENT, a released agent"]
fn a_released_older_agent_joins_and_comes_back() {
    let old = std::env::var("OLD_AGENT").unwrap();
    let ctl = home(214);
    let (addr, pin) = (ctl.listener.local_addr.to_string(), ctl.id.fingerprint());
    let dir = scratch("released");
    let file = dir.join("config.toml");
    std::fs::write(
        &file,
        format!(
            "controller_address = \"{addr}\"\ncontroller_pin = \"{pin}\"\nupdates = \"report\"\n"
        ),
    )
    .unwrap();
    let mut key = None;
    for turn in 0..2 {
        let mut child = std::process::Command::new(&old)
            .arg("serve")
            .env("DAEDALUS_AGENT_DATA_DIR", &dir)
            .spawn()
            .unwrap();
        wait_for("it to come", 20, || {
            ctl.registry.list().iter().any(|n| n.connected)
        });
        let n = ctl
            .registry
            .list()
            .into_iter()
            .find(|n| n.connected)
            .unwrap();
        println!(
            "{} is {:?}",
            n.agent_version.as_deref().unwrap_or("?"),
            n.state
        );
        let bytes: [u8; 32] = hex::decode(&n.public_key).unwrap().try_into().unwrap();
        if turn == 0 {
            assert_eq!(n.state, NodeState::Pending);
            ctl.registry.set_desired(vec![DesiredEntry {
                id: n.id.clone(),
                public_key: bytes,
                ..entry(&id(1), DesiredState::Approved, claude_policy())
            }]);
        } else {
            assert_eq!(key, Some(bytes));
        }
        key = Some(bytes);
        wait_for("its report", 20, || {
            ctl.registry.metrics().contains("daedalus_agent_link_up")
                && ctl
                    .registry
                    .list()
                    .iter()
                    .any(|n| n.connected && n.state == NodeState::Approved)
        });
        child.kill().unwrap();
        child.wait().unwrap();
        wait_for("it to go", 20, || {
            !ctl.registry.list().iter().any(|n| n.connected)
        });
        // This release was there for a moment and wrote the file its way.
        let cfg: Config = toml::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        std::fs::write(&file, toml::to_string_pretty(&cfg).unwrap()).unwrap();
    }
}
