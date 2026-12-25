//! The link end to end, in process: a controller listening on loopback and
//! machines connecting to it over real TLS, each with its own key, its own
//! `Shared` and a scratch store.

use crate::util::Shutdown;
use std::net::{IpAddr, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use crate::api::wire::{CommandOk, DesiredState, NodeSummary, SetDesiredOk};
use crate::claude::Report;
use crate::controller::rotation::Keys;
use crate::core::config::Config;
use crate::core::role::Role;
use crate::core::shared::Shared;
use crate::core::state::State;
use crate::identity::{digest, Identity};
use crate::ipc::rpc::Events;
use crate::ipc::rpc::{ErrorCode, Response};
use crate::link::asked::Asked;
use crate::link::tls as ltls;
use crate::link::wire::{self, name, Command, ControllerId, Hello, NodeState, Welcome, PROTO};
use crate::link::{PREAUTH_PER_IP, UNKNOWN_ADDRESSES};
use crate::node::link::{connect_once, hello_of, Cadence, Ended, Target};
use crate::telemetry::Telemetry;

mod jobs;

fn id(n: u8) -> Identity {
    Identity::from_seed([n; 32])
}

fn events() -> Arc<Events> {
    Arc::new(Events::default())
}

struct Ctl {
    id: Identity,
    registry: Arc<Registry>,
    listener: Listener,
    events: Arc<Events>,
}

fn controller(limits: Limits) -> Ctl {
    let cid = id(200);
    let events = events();
    let registry = Arc::new(Registry::new(Arc::clone(&events), limits));
    let listener = listen("127.0.0.1:0".parse().unwrap(), &cid, Arc::clone(&registry)).unwrap();
    Ctl {
        id: cid,
        registry,
        listener,
        events,
    }
}

fn fast() -> Limits {
    Limits {
        ack_timeout: Duration::from_secs(3),
        ..Limits::default()
    }
}

fn node_shared() -> Arc<Shared> {
    Arc::new(Shared::new(
        Role::plain(),
        crate::core::facts::Facts::default(),
        State::default(),
        crate::link::wire::Policy::default(),
        crate::util::Shutdown::new(),
    ))
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("daedalus-link-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cadence() -> Cadence {
    Cadence {
        heartbeat: Duration::from_millis(500),
        dead_after: Duration::from_secs(3),
        push_every: Duration::from_secs(60),
        push_check: Duration::from_millis(100),
    }
}

struct Node {
    shared: Arc<Shared>,
    stop: Shutdown,
    thread: std::thread::JoinHandle<Ended>,
    config: PathBuf,
}

impl Node {
    fn stop(self) -> Ended {
        self.stop.stop();
        let e = self.thread.join().unwrap();
        let _ = std::fs::remove_dir_all(self.config.parent().unwrap());
        e
    }
}

fn target(ctl: &Ctl, pin: [u8; 32]) -> Target {
    Target {
        address: ctl.listener.local_addr.to_string(),
        found_via: crate::link::FoundVia::Config,
        pin,
    }
}

fn pin_of(i: &Identity) -> [u8; 32] {
    digest(i.public_key().as_bytes())
}

fn spawn_node(t: Target, nid: Identity, shared: Arc<Shared>, name: &str) -> Node {
    let stop = Shutdown::new();
    let config = scratch(name).join("config.toml");
    let thread = {
        let (stop, shared, config) = (stop.clone(), Arc::clone(&shared), config.clone());
        std::thread::spawn(move || {
            let hello = hello_of(&Config::default(), &nid, &facts());
            let client = ltls::Client::new(&nid).unwrap();
            connect_once(&t, &client, hello, &shared, &stop, &config, &cadence())
        })
    };
    Node {
        shared,
        stop,
        thread,
        config,
    }
}

fn wait_for(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(secs);
    while !f() {
        assert!(Instant::now() < until, "waited {secs} s for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn entry(nid: &Identity, state: DesiredState, policy: crate::link::wire::Policy) -> DesiredEntry {
    DesiredEntry {
        id: nid.node_id(),
        public_key: *nid.public_key().as_bytes(),
        state,
        policy,
        kind: crate::link::wire::NodeKind::Agent,
        name: None,
        offer_lemonade: false,
        alert_link: true,
    }
}

fn approve(registry: &Registry, nid: &Identity, policy: crate::link::wire::Policy) -> SetDesiredOk {
    registry.set_desired(vec![entry(nid, DesiredState::Approved, policy)])
}

fn summary(ctl: &Ctl, nid: &Identity) -> Option<NodeSummary> {
    ctl.registry
        .list()
        .into_iter()
        .find(|n| n.id == nid.node_id())
}

fn claude_policy() -> crate::link::wire::Policy {
    crate::link::wire::Policy {
        awake_hold: false,
        claude_remote_control: true,
        claude_workdir: Some("/work".into()),
        ..Default::default()
    }
}

#[test]
fn an_approved_machine_connects_and_pushes() {
    let ctl = controller(fast());
    let nid = id(1);
    approve(&ctl.registry, &nid, claude_policy());
    let shared = node_shared();
    shared.telemetry.set(
        Telemetry {
            sampled_at: "t1".into(),
            process_count: Some(300),
            ..Default::default()
        },
        true,
    );
    shared.claude.take_report(
        Report {
            state: crate::claude::ClaudeState::Running,
            pid: Some(7),
            ..Default::default()
        },
        &shared.settings.policy(),
    );
    let node = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        nid.clone(),
        shared,
        "approved",
    );

    wait_for("the pushes", 5, || {
        ctl.registry
            .get(&nid.node_id(), true)
            .is_ok_and(|t| t.telemetry.is_some())
            && ctl
                .registry
                .claude(&nid.node_id())
                .is_ok_and(|c| c.report.is_some())
            && ctl
                .registry
                .get(&nid.node_id(), false)
                .is_ok_and(|d| d.node.status.is_some())
    });
    let s = summary(&ctl, &nid).unwrap();
    assert_eq!((s.state, s.connected), (NodeState::Approved, true));
    assert_eq!(s.claude.unwrap().state, crate::claude::ClaudeState::Running);
    let d = ctl.registry.get(&nid.node_id(), false).unwrap();
    assert_eq!(d.node.public_key, nid.public_key_hex());
    assert_eq!(d.hello.unwrap().node_id, nid.node_id());
    // The status document is the machine's page, without its telemetry,
    // with its view of the link.
    let status = d.node.status.unwrap();
    let link = status.controller.unwrap();
    assert_eq!(
        link.state,
        Some(crate::link::LinkState::Approved),
        "{link:?}"
    );
    assert_eq!(link.fingerprint, nid.fingerprint());
    assert_eq!(link.controller_fingerprint, Some(ctl.id.fingerprint()));
    // The policy from the answer applied.
    assert_eq!(node.shared.settings.policy(), claude_policy());
    assert_eq!(
        ctl.registry
            .get(&nid.node_id(), true)
            .unwrap()
            .telemetry
            .unwrap()
            .process_count,
        Some(300)
    );
    // /nodes/metrics: the machine's series, with the four labels; no
    // name from the app, so `machine` is the hostname.
    let m = ctl.registry.metrics();
    let os = ctl
        .registry
        .get(&nid.node_id(), false)
        .unwrap()
        .hello
        .unwrap()
        .os;
    let host = crate::telemetry::escape_label(&crate::core::facts::hostname());
    let labels = format!(
        "host=\"{host}\",machine=\"{host}\",node=\"{}\",os=\"{os}\"",
        nid.node_id()
    );
    assert!(
        m.contains(&format!("daedalus_agent_link_up{{{labels}}} 1\n")),
        "{m}"
    );
    assert!(
        m.contains(&format!(
            "daedalus_agent_link_alert{{node=\"{}\"}} 1\n",
            nid.node_id()
        )),
        "{m}"
    );
    assert!(
        m.contains(&format!("daedalus_agent_processes{{{labels}}} 300\n")),
        "{m}"
    );

    assert_eq!(node.stop(), Ended::Stopped);
    wait_for("the disconnect", 5, || {
        summary(&ctl, &nid).is_some_and(|s| !s.connected)
    });
    // Gone: its telemetry leaves the metrics, its link_up is 0.
    let m = ctl.registry.metrics();
    assert!(
        m.contains(&format!("daedalus_agent_link_up{{{labels}}} 0\n")),
        "{m}"
    );
    assert!(!m.contains("daedalus_agent_processes"), "{m}");
}

#[test]
fn a_machine_pushes_its_providers_and_the_controller_keeps_them() {
    let ctl = controller(fast());
    let nid = id(40);
    let mut e = entry(&nid, DesiredState::Approved, claude_policy());
    e.offer_lemonade = true;
    e.alert_link = false;
    ctl.registry.set_desired(vec![e]);
    // The alert switch is there before the machine ever says hello, so
    // Machine Link Down can leave it out after a controller restart.
    let m = ctl.registry.metrics();
    assert_eq!(
        m,
        format!(
            "daedalus_agent_link_alert{{node=\"{}\"}} 0\n",
            nid.node_id()
        )
    );
    // Before any document: known, and null.
    let none = ctl.registry.providers(&nid.node_id()).unwrap();
    assert_eq!((none.connected, none.providers.is_none()), (false, true));

    let shared = node_shared();
    shared
        .providers
        .set(vec![crate::node::providers::ProviderReport {
            kind: crate::node::providers::ProviderKind::Lemonade,
            port: 13305,
            running: true,
            healthy: true,
            models: Some(vec![crate::node::providers::ProviderModel {
                id: "Gemma-4".into(),
                downloaded: true,
                ..Default::default()
            }]),
            read_at: "2026-09-28T10:00:00Z".into(),
            ..Default::default()
        }]);
    let node = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        nid.clone(),
        shared,
        "approved",
    );
    wait_for("the providers", 5, || {
        ctl.registry
            .providers(&nid.node_id())
            .is_ok_and(|p| p.providers.is_some())
    });
    let p = ctl.registry.providers(&nid.node_id()).unwrap();
    assert!(p.connected && p.received_at.is_some());
    assert_eq!(
        p.providers.as_ref().unwrap()[0].models.as_ref().unwrap()[0].id,
        "Gemma-4"
    );
    // The full read carries them; the plain one does not.
    let d = ctl.registry.get(&nid.node_id(), true).unwrap();
    assert_eq!(d.providers, p.providers);
    assert!(ctl
        .registry
        .get(&nid.node_id(), false)
        .unwrap()
        .providers
        .is_none());
    let m = ctl.registry.metrics();
    assert!(
        m.contains("kind=\"lemonade\",port=\"13305\",version=\"\",offered=\"1\"} 1\n"),
        "{m}"
    );
    assert!(m.contains("daedalus_agent_provider_models{"), "{m}");

    // A document past its bounds is dropped; the last good one stands.
    node.shared.providers.set(vec![
        crate::node::providers::ProviderReport {
            kind: crate::node::providers::ProviderKind::Lemonade,
            ..Default::default()
        };
        crate::node::providers::MAX_PROVIDERS + 1
    ]);
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert_eq!(
        ctl.registry.providers(&nid.node_id()).unwrap().providers,
        p.providers
    );

    assert_eq!(node.stop(), Ended::Stopped);
    wait_for("the disconnect", 5, || {
        summary(&ctl, &nid).is_some_and(|s| !s.connected)
    });
    // Gone: the document is kept for the pages, its series are not served.
    let left = ctl.registry.providers(&nid.node_id()).unwrap();
    assert!(!left.connected && left.providers.is_some());
    assert!(!ctl.registry.metrics().contains("provider_up"));
}
#[test]
fn an_unknown_key_waits_and_is_approved_without_reconnecting() {
    let ctl = controller(fast());
    let rx = ctl.events.subscribe();
    let nid = id(2);
    let node = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        nid.clone(),
        node_shared(),
        "pending",
    );
    wait_for("pending", 5, || {
        summary(&ctl, &nid).is_some_and(|s| s.state == NodeState::Pending && s.connected)
    });
    wait_for("the computer sees pending", 5, || {
        node.shared
            .link
            .status()
            .is_some_and(|l| l.state == Some(crate::link::LinkState::Pending))
    });
    let link = node.shared.link.status().unwrap();
    assert!(link.connected);
    assert_eq!(link.controller_fingerprint, Some(ctl.id.fingerprint()));
    // A pending machine pushes nothing, and nothing it sends is kept.
    std::thread::sleep(Duration::from_millis(300));
    assert!(ctl
        .registry
        .get(&nid.node_id(), false)
        .unwrap()
        .node
        .status
        .is_none());
    let since = summary(&ctl, &nid).unwrap().since;

    let ok = approve(&ctl.registry, &nid, claude_policy());
    assert_eq!(ok.approved, vec![nid.node_id()]);
    wait_for("the policy", 5, || {
        node.shared.settings.policy() == claude_policy()
    });
    wait_for("the pushes after approval", 5, || {
        ctl.registry
            .get(&nid.node_id(), false)
            .is_ok_and(|d| d.node.status.is_some())
    });
    // The same connection, upgraded in place.
    assert_eq!(summary(&ctl, &nid).unwrap().since, since);
    assert_eq!(
        node.shared.link.status().unwrap().state,
        Some(crate::link::LinkState::Approved)
    );

    // A changed policy is pushed; the same set again changes nothing.
    let mut p2 = claude_policy();
    p2.awake_hold = true;
    let ok = approve(&ctl.registry, &nid, p2.clone());
    assert_eq!(ok.policy, vec![nid.node_id()]);
    wait_for("the new policy", 5, || node.shared.settings.policy() == p2);
    assert_eq!(
        approve(&ctl.registry, &nid, p2),
        SetDesiredOk {
            nodes: 1,
            ..Default::default()
        }
    );

    // Dropped from the set: pending again, still connected.
    let ok = ctl.registry.set_desired(vec![]);
    assert_eq!(ok.pending, vec![nid.node_id()]);
    wait_for("pending again", 5, || {
        node.shared
            .link
            .status()
            .is_some_and(|l| l.state == Some(crate::link::LinkState::Pending))
    });
    node.stop();
    // Standing moves are read with `nodes.list`, never pushed.
    assert_eq!(rx.try_iter().count(), 0);
}

#[test]
fn a_revoked_machine_is_disconnected_and_refused() {
    let ctl = controller(fast());
    let nid = id(3);
    approve(&ctl.registry, &nid, claude_policy());
    let t = target(&ctl, pin_of(&ctl.id));
    let node = spawn_node(t.clone(), nid.clone(), node_shared(), "revoked");
    wait_for("connected", 5, || {
        summary(&ctl, &nid).is_some_and(|s| s.connected)
    });
    let ok = ctl
        .registry
        .set_desired(vec![entry(&nid, DesiredState::Revoked, Default::default())]);
    assert_eq!(ok.revoked, vec![nid.node_id()]);
    assert_eq!(node.thread.join().unwrap(), Ended::Revoked);
    wait_for("disconnected", 5, || {
        summary(&ctl, &nid).is_some_and(|s| !s.connected && s.state == NodeState::Revoked)
    });
    // It comes back: refused at hello.
    let again = spawn_node(t, nid.clone(), node_shared(), "revoked-again");
    assert_eq!(again.thread.join().unwrap(), Ended::Revoked);
    assert!(!summary(&ctl, &nid).unwrap().connected);
}

#[test]
fn a_controller_with_another_key_is_refused() {
    let ctl = controller(fast());
    let nid = id(4);
    // Pinned to another key: refused, and the key that came is named.
    let wrong = pin_of(&id(99));
    let node = spawn_node(target(&ctl, wrong), nid.clone(), node_shared(), "wrong-pin");
    match node.thread.join().unwrap() {
        Ended::KeyChanged {
            presented_unproven,
            pinned,
        } => {
            assert_eq!(presented_unproven, *ctl.id.public_key().as_bytes());
            assert_eq!(pinned, wrong);
        }
        other => panic!("{other:?}"),
    }
    assert!(
        summary(&ctl, &nid).is_none(),
        "the computer never reached hello"
    );
}

#[test]
fn lost_command_ack_does_not_repeat_a_restart_on_reconnect() {
    let ctl = controller(fast());
    let nid = id(73);
    approve(&ctl.registry, &nid, claude_policy());
    let (mut t, _) = raw(&ctl, &nid).unwrap();
    let registry = Arc::clone(&ctl.registry);
    let machine = nid.node_id();
    let result = std::thread::spawn(move || registry.command(&machine, Command::ClaudeRestart));
    let mut received = false;
    for _ in 0..30 {
        if let ltls::Recv::Line(line) = t.recv().unwrap() {
            if String::from_utf8_lossy(&line).contains("claude_restart") {
                received = true;
                break;
            }
        }
    }
    assert!(received);
    drop(t);
    let err = result.join().unwrap().unwrap_err();
    assert_eq!(err.code, ErrorCode::Unavailable);
    assert!(err.msg.contains("disconnected"), "{err:?}");
    let shared = node_shared();
    let node = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        nid.clone(),
        Arc::clone(&shared),
        "lost-ack",
    );
    wait_for("reconnected", 5, || {
        summary(&ctl, &nid).is_some_and(|s| s.connected)
    });
    // A later acknowledged request is a barrier on the same ordered link.
    assert!(
        ctl.registry
            .command(&nid.node_id(), Command::CheckUpdate)
            .unwrap()
            .delivered
    );
    assert!(!shared.claude.instruction_waiting());
    node.stop();
}

#[test]
fn losing_command_capability_cancels_offline_work_even_if_restored() {
    let ctl = controller(fast());
    let nid = id(74);
    approve(&ctl.registry, &nid, claude_policy());
    assert!(
        ctl.registry
            .command(&nid.node_id(), Command::ClaudeRestart)
            .unwrap()
            .queued
    );
    let mut reduced = entry(&nid, DesiredState::Approved, claude_policy());
    reduced.kind = wire::NodeKind::Light;
    ctl.registry.set_desired(vec![reduced]);
    assert!(ctl
        .registry
        .command(&nid.node_id(), Command::ClaudeRestart)
        .is_err());
    approve(&ctl.registry, &nid, claude_policy());
    let shared = node_shared();
    let node = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        nid.clone(),
        Arc::clone(&shared),
        "role-change",
    );
    wait_for("reconnected", 5, || {
        summary(&ctl, &nid).is_some_and(|s| s.connected)
    });
    assert!(
        ctl.registry
            .command(&nid.node_id(), Command::CheckUpdate)
            .unwrap()
            .delivered
    );
    assert!(!shared.claude.instruction_waiting());
    node.stop();
}

#[test]
fn commands_are_delivered_with_an_ack_or_queued() {
    let ctl = controller(fast());
    let nid = id(5);
    // A machine never heard of takes no command.
    assert_eq!(
        ctl.registry
            .command(&nid.node_id(), Command::CheckUpdate)
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    approve(&ctl.registry, &nid, claude_policy());
    // Approved but away: queued, once per kind.
    for _ in 0..2 {
        assert_eq!(
            ctl.registry
                .command(&nid.node_id(), Command::CheckUpdate)
                .unwrap(),
            CommandOk {
                delivered: false,
                queued: true
            }
        );
    }
    let shared = node_shared();
    let node = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        nid.clone(),
        Arc::clone(&shared),
        "commands",
    );
    wait_for("the queued check", 5, || shared.update.take_check_request());
    // Connected: delivered and acknowledged at once.
    let t = Instant::now();
    assert_eq!(
        ctl.registry
            .command(&nid.node_id(), Command::ClaudeRestart)
            .unwrap(),
        CommandOk {
            delivered: true,
            queued: false
        }
    );
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    assert!(shared.claude.instruction_waiting());
    let answer = shared
        .claude
        .take_report(Report::default(), &shared.settings.policy());
    assert!(answer.restart);
    node.stop();

    // A pending machine is not approved: nothing to deliver to.
    let other = id(6);
    let pending = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        other.clone(),
        node_shared(),
        "commands-pending",
    );
    wait_for("pending", 5, || {
        summary(&ctl, &other).is_some_and(|s| s.connected)
    });
    assert_eq!(
        ctl.registry
            .command(&other.node_id(), Command::CheckUpdate)
            .unwrap_err()
            .code,
        ErrorCode::Unavailable
    );
    pending.stop();
}

/// A model server on loopback that answers every POST with `body` and
/// records what it was asked: the request line and the body.
fn fake_provider(body: &'static str) -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            let _ = r.read_line(&mut line);
            let mut len = 0usize;
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut b = vec![0; len];
            let _ = r.read_exact(&mut b);
            log.lock().unwrap().push(format!(
                "{} {}",
                line.split_whitespace().nth(1).unwrap_or(""),
                String::from_utf8_lossy(&b)
            ));
            let mut s = s;
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (port, seen)
}

#[test]
fn residency_verbs_travel_the_link_and_run_on_the_machine() {
    use crate::node::providers::{ModelAction, ProviderModelParams};
    let (port, seen) = fake_provider(r#"{"status":"success","message":"Loaded Gemma-4"}"#);
    let ctl = controller(fast());
    let nid = id(41);
    let params = |request: &str| ProviderModelParams {
        kind: crate::node::providers::ProviderKind::Lemonade,
        action: ModelAction::Load,
        model: "Gemma-4".into(),
        pinned: true,
        replacing: Some("Qwen3".into()),
        request: request.into(),
    };
    let mut policy = claude_policy();
    policy.providers.lemonade = Some(crate::link::wire::ProviderPolicy {
        port: Some(port),
        ..Default::default()
    });
    approve(&ctl.registry, &nid, policy.clone());
    // Approved and away: never kept for later.
    let away = ctl
        .registry
        .provider_model(&nid.node_id(), params("00112233445566aa"))
        .unwrap_err();
    assert_eq!(away.code, ErrorCode::Unavailable);
    assert!(away.msg.contains("not connected"), "{}", away.msg);

    let shared = node_shared();
    let node = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        nid.clone(),
        Arc::clone(&shared),
        "residency",
    );
    wait_for("the policy", 5, || shared.settings.policy() == policy);
    let sent = ctl
        .registry
        .provider_model(&nid.node_id(), params("00112233445566bb"))
        .unwrap();
    assert!(sent.delivered);
    wait_for("the outcome", 10, || !shared.providers.actions().is_empty());
    let a = &shared.providers.actions()[0];
    assert_eq!(
        (a.request.as_str(), a.ok, a.message.as_str()),
        ("00112233445566bb", true, "Loaded Gemma-4")
    );
    // The incumbent went down first, then the load, on the policy's port.
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            r#"/api/v1/unload {"model_name":"Qwen3"}"#.to_string(),
            r#"/api/v1/load {"model_name":"Gemma-4","pinned":true}"#.to_string(),
        ]
    );
    assert!(
        shared.providers.take_read(),
        "the reader is asked to read again"
    );
    node.stop();
}
#[test]
fn claude_sessions_travel_the_link() {
    use crate::claude::{Roster, SessionAction};
    const ID: &str = "abdda3a9-0cb2-43f1-b13e-37f25a755fce";
    let ctl = controller(fast());
    let nid = id(7);
    assert_eq!(
        ctl.registry
            .claude_session(&nid.node_id(), SessionAction::Resume, ID)
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    approve(&ctl.registry, &nid, claude_policy());
    // Approved and away: a session verb is never kept for later.
    let away = ctl
        .registry
        .claude_session(&nid.node_id(), SessionAction::Resume, ID)
        .unwrap_err();
    assert_eq!(away.code, ErrorCode::Unavailable);
    assert!(away.msg.contains("not connected"), "{}", away.msg);

    let shared = node_shared();
    shared.claude.take_report(
        Report {
            state: crate::claude::ClaudeState::Running,
            restarts: 2,
            ..Default::default()
        },
        &shared.settings.policy(),
    );
    let roster = Roster {
        reported_at: "t".into(),
        transcript_total: 3,
        ..Default::default()
    };
    shared.claude.set_roster(roster.clone());
    let node = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        nid.clone(),
        Arc::clone(&shared),
        "sessions",
    );
    wait_for("the roster", 5, || {
        ctl.registry
            .claude_roster(&nid.node_id())
            .is_ok_and(|r| r.roster.is_some() && r.received_at.is_some())
    });
    assert_eq!(
        ctl.registry.claude_roster(&nid.node_id()).unwrap().roster,
        Some(roster)
    );

    // Delivered, acknowledged, and handed to the session with its next
    // report, under the controller's request id.
    let sent = ctl
        .registry
        .claude_session(&nid.node_id(), SessionAction::Stop, "0a1b2c3d")
        .unwrap();
    assert!(sent.delivered && sent.request.len() == 16);
    let answer = shared.claude.take_report(
        Report {
            state: crate::claude::ClaudeState::Running,
            ..Default::default()
        },
        &shared.settings.policy(),
    );
    assert_eq!(answer.sessions.len(), 1);
    assert_eq!(answer.sessions[0].request, sent.request);
    assert_eq!(
        (answer.sessions[0].action, answer.sessions[0].id.as_str()),
        (SessionAction::Stop, "0a1b2c3d")
    );
    assert!(
        shared
            .claude
            .take_report(Report::default(), &shared.settings.policy())
            .sessions
            .is_empty(),
        "once"
    );

    // The machine's own check: its policy turns Claude off, and it refuses.
    let off = crate::link::wire::Policy {
        claude_remote_control: false,
        ..claude_policy()
    };
    approve(&ctl.registry, &nid, off.clone());
    wait_for("the policy", 5, || shared.settings.policy() == off);
    let refused = ctl
        .registry
        .claude_session(&nid.node_id(), SessionAction::Resume, ID)
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unavailable);
    assert!(refused.msg.contains("off"), "{}", refused.msg);

    // The machine's Claude in /nodes/metrics, with the four labels.
    let m = ctl.registry.metrics();
    let os = ctl
        .registry
        .get(&nid.node_id(), false)
        .unwrap()
        .hello
        .unwrap()
        .os;
    let host = crate::telemetry::escape_label(&crate::core::facts::hostname());
    let labels = format!(
        "host=\"{host}\",machine=\"{host}\",node=\"{}\",os=\"{os}\"",
        nid.node_id()
    );
    wait_for("the report", 5, || {
        ctl.registry.metrics().contains("daedalus_agent_claude_up")
    });
    let m = format!("{m}{}", ctl.registry.metrics());
    assert!(
        m.contains(&format!("daedalus_agent_claude_up{{{labels},state=")),
        "{m}"
    );
    node.stop();
    wait_for("the disconnect", 5, || {
        summary(&ctl, &nid).is_some_and(|s| !s.connected)
    });
    assert!(!ctl.registry.metrics().contains("daedalus_agent_claude_up"));
}

/// A raw machine: TLS with its key, `hello`, and the first line back.
fn raw(ctl: &Ctl, nid: &Identity) -> std::io::Result<(ltls::Tls, String)> {
    raw_hello(ctl, nid, |_| {})
}

fn raw_hello(
    ctl: &Ctl,
    nid: &Identity,
    edit: impl FnOnce(&mut Hello),
) -> std::io::Result<(ltls::Tls, String)> {
    let client = ltls::Client::new(nid).unwrap();
    let sock = TcpStream::connect(ctl.listener.local_addr)?;
    let mut t = client
        .connect(sock, pin_of(&ctl.id), Duration::from_secs(5))
        .map_err(|e| std::io::Error::other(format!("{e:?}")))?;
    let mut hello = hello_of(&Config::default(), nid, &facts());
    edit(&mut hello);
    t.send(&wire::request(1, name::HELLO, &hello))?;
    for _ in 0..100 {
        match t.recv()? {
            ltls::Recv::Line(l) => return Ok((t, String::from_utf8_lossy(&l).into_owned())),
            ltls::Recv::Idle => {}
            ltls::Recv::Closed => return Err(std::io::ErrorKind::ConnectionReset.into()),
        }
    }
    Err(std::io::ErrorKind::TimedOut.into())
}

#[test]
fn a_silent_machine_is_dropped_and_a_silent_controller_too() {
    let ctl = controller(Limits {
        dead_after: Duration::from_secs(1),
        heartbeat: Duration::from_secs(60),
        ..fast()
    });
    let nid = id(7);
    let (_t, first) = raw(&ctl, &nid).unwrap();
    assert!(first.contains(r#""state":"pending""#), "{first}");
    wait_for("connected", 5, || {
        summary(&ctl, &nid).is_some_and(|s| s.connected)
    });
    // It says nothing more: gone past the dead line.
    wait_for("dropped", 5, || {
        summary(&ctl, &nid).is_some_and(|s| !s.connected)
    });

    // The machine's side: a controller that goes quiet is dropped too.
    let quiet = controller(Limits {
        heartbeat: Duration::from_secs(60),
        ..fast()
    });
    let node = spawn_node(
        target(&quiet, pin_of(&quiet.id)),
        id(8),
        node_shared(),
        "quiet",
    );
    let ended = node.thread.join().unwrap();
    assert!(
        matches!(&ended, Ended::Dropped(why) if why.contains("no word")),
        "{ended:?}"
    );
}

#[test]
fn a_machine_reconnects_after_the_controller_comes_back() {
    let ctl = controller(fast());
    let nid = id(9);
    approve(&ctl.registry, &nid, claude_policy());
    let addr = ctl.listener.local_addr;
    let cfg = Config {
        settings_address: Some(addr.to_string()),
        settings_key: Some(ctl.id.fingerprint()),
        ..Config::default()
    };
    // Paired, or on a Mac logged in (its tunnel config there): its own
    // files, never the machine's.
    let dir = scratch("reconnects");
    std::fs::write(dir.join("tunnel.toml"), "").unwrap();
    let files = dir.join("config.toml");
    let shared = node_shared();
    let stop = Shutdown::new();
    let thread = {
        let (shared, stop, nid) = (Arc::clone(&shared), stop.clone(), nid.clone());
        std::thread::spawn(move || {
            crate::node::link::run_loop_at(cfg, nid, facts(), shared, stop, &files)
        })
    };
    wait_for("connected", 5, || {
        summary(&ctl, &nid).is_some_and(|s| s.connected)
    });

    // The controller goes away and comes back on the same address.
    let Ctl {
        id: cid,
        registry,
        listener,
        ..
    } = ctl;
    drop(listener);
    wait_for("the computer sees it go", 5, || {
        shared.link.status().is_some_and(|l| !l.connected)
    });
    let registry2 = Arc::new(Registry::new(events(), fast()));
    approve(&registry2, &nid, claude_policy());
    let _listener2 = listen(addr, &cid, Arc::clone(&registry2)).unwrap();
    wait_for("reconnected", 10, || {
        registry2
            .list()
            .iter()
            .any(|n| n.id == nid.node_id() && n.connected)
    });
    wait_for("the computer sees it back", 5, || {
        shared.link.status().is_some_and(|l| l.connected)
    });
    drop(registry);
    stop.stop();
    thread.join().unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn connections_and_pending_keys_are_capped() {
    let ctl = controller(Limits {
        max_connections: 2,
        max_pending: 1,
        ..fast()
    });
    // One unknown key waits; the next is told the list is full.
    let (_a, first) = raw(&ctl, &id(10)).unwrap();
    assert!(first.contains(r#""state":"pending""#), "{first}");
    let (_b, second) = raw(&ctl, &id(11)).unwrap();
    assert!(second.contains(r#""code":"busy""#), "{second}");
    assert_eq!(ctl.registry.open_connections(), 1);
    // An approved key gets in, up to the limit…
    approve(&ctl.registry, &id(12), claude_policy());
    let (_c, third) = raw(&ctl, &id(12)).unwrap();
    assert!(third.contains(r#""state":"approved""#), "{third}");
    assert_eq!(ctl.registry.open_connections(), 2);
    // …past which an unknown one is refused after its handshake…
    let (_d, fourth) = raw(&ctl, &id(13)).unwrap();
    assert!(fourth.contains(r#""code":"busy""#), "{fourth}");
    // …and an approved one takes the pending one's place.
    ctl.registry.set_desired(vec![
        entry(&id(12), DesiredState::Approved, claude_policy()),
        entry(&id(14), DesiredState::Approved, claude_policy()),
    ]);
    let (_e, fifth) = raw(&ctl, &id(14)).unwrap();
    assert!(fifth.contains(r#""state":"approved""#), "{fifth}");
    wait_for("the pending one to go", 5, || {
        summary(&ctl, &id(10)).is_some_and(|s| !s.connected)
    });
    assert_eq!(ctl.registry.open_connections(), 2);
    // Gone, an unknown key keeps its id, fingerprint and hostname only.
    let d = ctl.registry.get(&id(10).node_id(), false).unwrap();
    assert!(d.hello.is_none() && d.node.status.is_none());
    assert_eq!(d.node.hostname, Some(crate::core::facts::hostname()));
    assert_eq!(d.node.fingerprint, id(10).fingerprint());
    assert_eq!(ctl.registry.preauth_connections(), 0);
}

#[test]
fn pending_keys_are_capped_per_address_and_expire() {
    let ctl = controller(Limits {
        pending_ttl: Duration::from_secs(1),
        ..fast()
    });
    let (_a, a) = raw(&ctl, &id(15)).unwrap();
    let (_b, b) = raw(&ctl, &id(16)).unwrap();
    assert!(a.contains("pending") && b.contains("pending"), "{a} {b}");
    let (_c, c) = raw(&ctl, &id(17)).unwrap();
    assert!(
        c.contains(r#""code":"busy""#) && c.contains("this address"),
        "{c}"
    );
    // Past the TTL a pending connection is closed.
    wait_for("the pending ones to expire", 5, || {
        ctl.registry.open_connections() == 0
    });
}

#[test]
fn unknown_keys_are_rate_limited_after_the_handshake_and_approved_ones_never() {
    let ctl = controller(Limits {
        unknown_per_minute: 2,
        ..fast()
    });
    for n in [20, 21] {
        let (t, first) = raw(&ctl, &id(n)).unwrap();
        assert!(first.contains("pending"), "{first}");
        drop(t);
    }
    // Past the limit, a third unknown key from this address is refused…
    let (_t, third) = raw(&ctl, &id(22)).unwrap();
    assert!(third.contains("no more unknown computers"), "{third}");
    // …but an approved key from the same address gets in.
    approve(&ctl.registry, &id(23), claude_policy());
    let (_t, ok) = raw(&ctl, &id(23)).unwrap();
    assert!(ok.contains(r#""state":"approved""#), "{ok}");
    // Another address has its own count.
    assert!(ctl.registry.allow_unknown("127.0.0.2".parse().unwrap()));
}

#[test]
fn the_unknown_address_table_is_bounded_and_ipv6_counts_by_64() {
    let ctl = controller(fast());
    for i in 0..(UNKNOWN_ADDRESSES as u32 + 100) {
        let ip = std::net::Ipv4Addr::from(0x0a00_0000 + i);
        assert!(ctl.registry.allow_unknown(IpAddr::V4(ip)));
    }
    assert!(ctl.registry.lock().unknown_by_ip.len() <= UNKNOWN_ADDRESSES);
    let a: IpAddr = "2001:db8:1:2:aaaa::1".parse().unwrap();
    let b: IpAddr = "2001:db8:1:2:bbbb::9".parse().unwrap();
    let c: IpAddr = "2001:db8:1:3::1".parse().unwrap();
    assert_eq!(ip_bucket(a), ip_bucket(b));
    assert_ne!(ip_bucket(a), ip_bucket(c));
    assert_eq!(
        ip_bucket("::ffff:192.168.0.9".parse().unwrap()),
        "192.168.0.9".parse::<IpAddr>().unwrap()
    );
}

#[test]
fn pre_auth_connections_are_capped_per_address_and_timed() {
    let ctl = controller(Limits {
        preauth_budget: Duration::from_secs(1),
        ..fast()
    });
    // Three silent TCP connections hold this address's pre-auth share…
    let held: Vec<TcpStream> = (0..PREAUTH_PER_IP)
        .map(|_| TcpStream::connect(ctl.listener.local_addr).unwrap())
        .collect();
    wait_for("the slots to be taken", 5, || {
        ctl.registry.preauth_connections() == PREAUTH_PER_IP
    });
    // …so a fourth is closed before any handshake…
    assert!(raw(&ctl, &id(24)).is_err());
    // …until the budget ends theirs.
    wait_for("the budget to pass", 5, || {
        ctl.registry.preauth_connections() == 0
    });
    drop(held);
    assert!(raw(&ctl, &id(24)).is_ok());
}

/// A peer that trickles its handshake a byte at a time — each byte inside
/// any per-read timeout — still loses its pre-auth slot when the budget
/// ends (audit D4).
#[test]
fn a_trickled_handshake_is_cut_off_at_the_budget() {
    use std::io::Write as _;
    let ctl = controller(Limits {
        preauth_budget: Duration::from_secs(1),
        ..fast()
    });
    let mut sock = TcpStream::connect(ctl.listener.local_addr).unwrap();
    // A handshake record's header announcing 16 KiB, then its body a byte
    // at a time.
    sock.write_all(&[0x16, 0x03, 0x01, 0x40, 0x00]).unwrap();
    let t = Instant::now();
    let trickler = std::thread::spawn(move || {
        while t.elapsed() < Duration::from_secs(6) {
            if sock.write_all(&[0]).is_err() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    });
    wait_for("the slot to be taken", 5, || {
        ctl.registry.preauth_connections() == 1
    });
    wait_for("the budget to end the trickle", 4, || {
        ctl.registry.preauth_connections() == 0
    });
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    assert!(trickler.join().unwrap(), "the connection was closed");
}

/// The same past the handshake: a `hello` that never ends, a byte per
/// record, is cut off at the budget too.
#[test]
fn a_trickled_hello_is_cut_off_at_the_budget() {
    let ctl = controller(Limits {
        preauth_budget: Duration::from_secs(1),
        ..fast()
    });
    let nid = id(29);
    let client = ltls::Client::new(&nid).unwrap();
    let sock = TcpStream::connect(ctl.listener.local_addr).unwrap();
    let mut t = client
        .connect(sock, pin_of(&ctl.id), Duration::from_secs(5))
        .unwrap();
    let start = Instant::now();
    let mut cut = false;
    while start.elapsed() < Duration::from_secs(6) {
        if t.send_bytes(b"{").is_err() {
            cut = true;
            break;
        }
        if ctl.registry.preauth_connections() == 0 {
            cut = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(cut, "still held after {:?}", start.elapsed());
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn an_oversized_or_out_of_bounds_hello_is_refused() {
    let ctl = controller(fast());
    // A hostname that is text, but too long for the bounds.
    let (_t, line) = raw_hello(&ctl, &id(25), |h| h.hostname = "h".repeat(300)).unwrap();
    assert!(
        line.contains("bad_request") && line.contains("hostname"),
        "{line}"
    );
    // A hello past the pre-admission line limit: closed without an answer.
    let big = raw_hello(&ctl, &id(26), |h| {
        h.facts.cpu = "c".repeat(24_000);
    });
    assert!(big.is_err(), "{:?}", big.map(|(_, l)| l));
    assert!(ctl.registry.list().is_empty());
}

#[test]
fn a_decision_is_for_a_key_not_an_id() {
    let ctl = controller(fast());
    // The app decided this id for another key (a forged or colliding id).
    let nid = id(27);
    ctl.registry.set_desired(vec![DesiredEntry {
        id: nid.node_id(),
        public_key: *id(28).public_key().as_bytes(),
        state: DesiredState::Approved,
        policy: claude_policy(),
        kind: crate::link::wire::NodeKind::Agent,
        name: None,
        offer_lemonade: false,
        alert_link: true,
    }]);
    let (_t, line) = raw(&ctl, &nid).unwrap();
    assert!(
        line.contains(r#""code":"forbidden""#) && line.contains("another key"),
        "{line}"
    );
    // Refused, not revoked: the machine keeps its log-in and tries again.
    let t = target(&ctl, pin_of(&ctl.id));
    let node = spawn_node(t, nid, node_shared(), "another-key");
    assert!(
        matches!(node.thread.join().unwrap(), Ended::Failed(ref e) if e.contains("another key")),
        "a refusal for another key is not a revocation"
    );
}

#[test]
fn another_protocol_or_another_keys_id_is_refused() {
    let ctl = controller(fast());
    let nid = id(30);
    let (_t, line) = raw_hello(&ctl, &nid, |h| h.proto = 2).unwrap();
    assert!(
        line.contains(r#""code":"version""#) && line.contains(r#""supported":1"#),
        "{line}"
    );
    let (_t, line) = raw_hello(&ctl, &nid, |h| h.node_id = id(31).node_id()).unwrap();
    assert!(
        line.contains("bad_request") && line.contains("proved"),
        "{line}"
    );
    assert!(ctl.registry.list().is_empty());
}

/// The API's `nodes.*`, against a live registry.
#[cfg(unix)]
#[test]
fn the_api_steers_the_machines() {
    let cfg: Config =
        toml::from_str("mode = \"controller\"\n[controller]\nlisten = \"127.0.0.1:0\"\n").unwrap();
    let cshared = Shared::new(
        cfg.role(),
        crate::core::facts::Facts::default(),
        State::default(),
        cfg.initial_policy(),
        crate::util::Shutdown::new(),
    );
    let cid = id(210);
    let registry = Arc::new(Registry::new(Arc::clone(&cshared.events), fast()));
    let cshared = Arc::new(
        cshared.with_controller(crate::core::shared::ControllerParts {
            keys: Arc::new(Keys::fixed(&cid).unwrap()),
            who: Arc::new(crate::controller::who::Home::open(
                &scratch("api-who"),
                Arc::new(Keys::fixed(&cid).unwrap()),
            )),
            listen: Some("127.0.0.1:0".into()),
            advertise: vec![],
            nodes: Some(Arc::clone(&registry)),
            session_host: None,
        }),
    );
    let listener = listen("127.0.0.1:0".parse().unwrap(), &cid, Arc::clone(&registry)).unwrap();
    let api = crate::controller::api::Api::new(Arc::clone(&cshared), &cfg);
    let call = |line: String| -> serde_json::Value {
        let request = crate::ipc::rpc::Incoming::request(line.as_bytes()).unwrap();
        match request.typed().and_then(|r| api.call(r)) {
            Ok(raw) => {
                serde_json::json!({ "ok": serde_json::from_str::<serde_json::Value>(raw.get()).unwrap() })
            }
            Err(e) => serde_json::json!({ "err": e }),
        }
    };
    let info = call(r#"{"id":2,"m":"system.info"}"#.into());
    assert_eq!(
        info["ok"]["capabilities"],
        serde_json::json!([
            "telemetry.full",
            "nodes",
            "controller",
            "site.draft",
            "apply.runner"
        ])
    );
    assert_eq!(info["ok"]["controller"]["fingerprint"], cid.fingerprint());
    assert_eq!(info["ok"]["role"]["node_listener"], true);
    assert_eq!(
        info["ok"]["controller"]["rotation"],
        serde_json::Value::Null
    );
    // A grace period out of bounds, and a key handed in fixed: refused.
    let rot = call(r#"{"id":90,"m":"controller.rotate","p":{"grace_secs":5}}"#.into());
    assert_eq!(rot["err"]["code"], "bad_request", "{rot}");
    let rot = call(r#"{"id":91,"m":"controller.rotate","p":{"grace":60}}"#.into());
    assert_eq!(rot["err"]["code"], "bad_request", "{rot}");
    let rot = call(r#"{"id":92,"m":"controller.rotate","p":{}}"#.into());
    assert_eq!(rot["err"]["code"], "unavailable", "{rot}");

    // A machine connects and waits.
    let nid = id(40);
    let shared = node_shared();
    let node = spawn_node(
        Target {
            address: listener.local_addr.to_string(),
            found_via: crate::link::FoundVia::Config,
            pin: pin_of(&cid),
        },
        nid.clone(),
        Arc::clone(&shared),
        "api-node",
    );
    let n = nid.node_id();
    wait_for("pending", 5, || registry.list().iter().any(|s| s.id == n));
    let list = call(r#"{"id":3,"m":"nodes.list"}"#.into());
    assert_eq!(list["ok"]["nodes"][0]["state"], "pending");
    assert_eq!(list["ok"]["nodes"][0]["fingerprint"], nid.fingerprint());

    // Bad selectors never reach the registry.
    let bad = call(r#"{"id":4,"m":"nodes.get","p":{"id":"../etc"}}"#.into());
    assert_eq!(bad["err"]["code"], "bad_request");
    let bad = call(r#"{"id":5,"m":"nodes.get","p":{"id":"0123456789abcdef"}}"#.into());
    assert_eq!(bad["err"]["code"], "not_found");
    let forged = serde_json::json!({"id":6,"m":"nodes.set_desired","p":{"nodes":[
        {"id": id(41).node_id(), "public_key": nid.public_key_hex(), "state":"approved"}]}});
    assert_eq!(call(forged.to_string())["err"]["code"], "bad_request");
    let bad = call(r#"{"id":13,"m":"nodes.reboot","p":{}}"#.into());
    assert_eq!(bad["err"]["code"], "unknown_method");

    // A name that would not make a clean label is refused, whole set and all.
    for name in [" ".to_string(), "a".repeat(65), "PC\n".to_string()] {
        let set = serde_json::json!({"id":14,"m":"nodes.set_desired","p":{"nodes":[
            {"id": n, "public_key": nid.public_key_hex(), "state":"approved", "name": name}]}});
        assert_eq!(
            call(set.to_string())["err"]["code"],
            "bad_request",
            "{name:?}"
        );
    }
    assert_eq!(registry.list()[0].state, NodeState::Pending);

    // Approved: the policy reaches the machine without a reconnect.
    let set = serde_json::json!({"id":7,"m":"nodes.set_desired","p":{"nodes":[
        {"id": n, "public_key": nid.public_key_hex(), "state":"approved", "name":"Gaming PC",
         "policy":{"policy":{"awake_hold":false,"claude_remote_control":true,"claude_workdir":"/work","santree":false}}}]}});
    let ok = call(set.to_string());
    assert_eq!(ok["ok"]["approved"], serde_json::json!([n]));
    wait_for("the policy", 5, || {
        shared.settings.policy() == claude_policy()
    });

    shared.telemetry.set(
        Telemetry {
            sampled_at: "t9".into(),
            ..Default::default()
        },
        true,
    );
    wait_for("telemetry", 5, || {
        registry
            .get(&n, true)
            .is_ok_and(|t| t.telemetry.is_some_and(|t| t.sampled_at == "t9"))
    });
    let t = call(format!(
        r#"{{"id":8,"m":"nodes.get","p":{{"id":"{n}","full":true}}}}"#
    ));
    assert_eq!(t["ok"]["telemetry"]["sampled_at"], "t9");
    // /nodes/metrics names the machine as the app does.
    let m = registry.metrics();
    assert!(
        m.contains(&format!(
            "daedalus_agent_link_up{{host=\"{}\",machine=\"Gaming PC\",node=\"{n}\",os=\"{}\"}} 1\n",
            crate::telemetry::escape_label(&crate::core::facts::hostname()),
            registry.get(&n, false).unwrap().hello.unwrap().os
        )),
        "{m}"
    );
    let d = call(format!(r#"{{"id":9,"m":"nodes.get","p":{{"id":"{n}"}}}}"#));
    assert_eq!(d["ok"]["state"], "approved");
    assert_eq!(d["ok"]["connected"], true);
    let c = call(format!(
        r#"{{"id":10,"m":"nodes.command","p":{{"id":"{n}","command":"claude_restart"}}}}"#
    ));
    assert_eq!(
        c["ok"],
        serde_json::json!({"delivered":true,"queued":false})
    );
    assert!(shared.claude.instruction_waiting());
    let c = call(format!(
        r#"{{"id":11,"m":"nodes.command","p":{{"id":"{n}","command":"reboot"}}}}"#
    ));
    assert_eq!(c["err"]["code"], "bad_request");
    let cl = call(format!(
        r#"{{"id":12,"m":"nodes.claude","p":{{"id":"{n}"}}}}"#
    ));
    assert!(cl["ok"].get("report").is_some(), "{cl}");

    // The machine's Claude sessions: its roster, and one verb delivered.
    shared.claude.take_report(
        Report {
            state: crate::claude::ClaudeState::Running,
            ..Default::default()
        },
        &shared.settings.policy(),
    );
    shared.claude.set_roster(crate::claude::Roster {
        reported_at: "r".into(),
        empty_count: 5,
        ..Default::default()
    });
    wait_for("the roster", 5, || {
        registry.claude_roster(&n).is_ok_and(|r| r.roster.is_some())
    });
    let r = call(format!(
        r#"{{"id":15,"m":"nodes.claude_roster","p":{{"id":"{n}"}}}}"#
    ));
    assert_eq!(r["ok"]["roster"]["empty_count"], 5, "{r}");
    let s = call(format!(
        r#"{{"id":16,"m":"nodes.claude_session","p":{{"id":"{n}","action":"remove","session":"0a1b2c3d"}}}}"#
    ));
    assert_eq!(s["ok"]["delivered"], true, "{s}");
    let answer = shared
        .claude
        .take_report(Report::default(), &shared.settings.policy());
    assert_eq!(answer.sessions.len(), 1);
    assert_eq!(
        answer.sessions[0].request,
        s["ok"]["request"].as_str().unwrap()
    );
    for bad in [
        format!(r#"{{"id":17,"m":"nodes.claude_session","p":{{"id":"{n}","action":"remove","session":"abdda3a9-0cb2-43f1-b13e-37f25a755fce"}}}}"#),
        format!(r#"{{"id":17,"m":"nodes.claude_session","p":{{"id":"{n}","action":"resume","session":"0a1b2c3d","flags":"x"}}}}"#),
        r#"{"id":17,"m":"nodes.claude_session","p":{"id":"../x","action":"stop","session":"0a1b2c3d"}}"#.to_string(),
    ] {
        assert_eq!(call(bad.clone())["err"]["code"], "bad_request", "{bad}");
    }
    // The controller's own Claude beside the machine's, labelled as a
    // machine of its own: the controller's node id and hostname.
    let own = crate::controller::metrics_page::own_claude_metrics(&cshared);
    let chost = crate::telemetry::escape_label(&crate::core::facts::hostname());
    assert!(
        own.starts_with(&format!(
            "daedalus_agent_claude_up{{host=\"{chost}\",machine=\"{chost}\",node=\"{}\",os=\"\",state=\"none\"}} 0\n",
            cid.node_id()
        )),
        "{own}"
    );

    node.stop();
    drop(listener);
}

/// What a machine says of itself, as `facts::read` would on Linux.
fn facts() -> crate::core::facts::Facts {
    crate::core::facts::Facts {
        os: "linux".into(),
        arch: "x86_64".into(),
        os_name: "Test OS".into(),
        ..Default::default()
    }
}

/// A machine's attempt with its trust in `dir` (its `config.toml`), on a
/// thread; the dir is left as it is.
fn attempt_in(
    t: Target,
    nid: &Identity,
    dir: &std::path::Path,
) -> (Arc<Shared>, Shutdown, std::thread::JoinHandle<Ended>) {
    let (shared, stop) = (node_shared(), Shutdown::new());
    let (s, st, nid, dir) = (
        Arc::clone(&shared),
        stop.clone(),
        nid.clone(),
        dir.to_path_buf(),
    );
    let thread = std::thread::spawn(move || {
        let hello = hello_of(&Config::default(), &nid, &facts());
        let client = ltls::Client::new(&nid).unwrap();
        let config = dir.join("config.toml");
        connect_once(&t, &client, hello, &s, &st, &config, &cadence())
    });
    (shared, stop, thread)
}

/// Where a machine with its trust in `dir` connects now: what its
/// config.toml says.
fn target_in(addr: &str, dir: &std::path::Path) -> Target {
    let cfg: Config = std::fs::read_to_string(dir.join("config.toml"))
        .ok()
        .map(|t| toml::from_str(&t).unwrap())
        .unwrap_or_default();
    crate::node::link::resolve_target(Some(addr), cfg.settings_key.as_deref(), || None)
        .unwrap()
        .unwrap()
}

#[test]
fn a_signed_rotation_re_pins_every_machine_in_its_config() {
    let cdir = scratch("rot-ctl");
    let keys = Arc::new(Keys::load(&cdir).unwrap());
    let old = keys.forward();
    let registry = Arc::new(Registry::new(
        events(),
        Limits {
            pending_per_ip: 8,
            ..fast()
        },
    ));
    let listener = listen_with(
        "127.0.0.1:0".parse().unwrap(),
        Arc::clone(&keys),
        Arc::clone(&registry),
    )
    .unwrap();
    let addr = listener.local_addr.to_string();

    // Two machines pinned in config.toml (comments and other keys kept, and
    // the other with nothing but the pin).
    let (pinned_dir, bare_dir) = (scratch("rot-pinned"), scratch("rot-bare"));
    std::fs::write(
        pinned_dir.join("config.toml"),
        format!(
            "# written by install\nport = 7787\ncontroller_pin = \"{}\"\n",
            old.fingerprint()
        ),
    )
    .unwrap();
    std::fs::write(
        bare_dir.join("config.toml"),
        format!("controller_pin = \"{}\"\n", old.fingerprint()),
    )
    .unwrap();
    let (pinned_id, bare_id) = (id(60), id(61));
    let t = target_in(&addr, &pinned_dir);
    let (_, _, pinned) = attempt_in(t, &pinned_id, &pinned_dir);
    let (_, _, bare) = attempt_in(target_in(&addr, &bare_dir), &bare_id, &bare_dir);
    wait_for("both connected", 5, || {
        [&pinned_id, &bare_id].iter().all(|n| {
            registry
                .list()
                .iter()
                .any(|s| s.id == n.node_id() && s.connected)
        })
    });
    assert_eq!(keys.info(), None);

    // The rotation: both are told, both re-pin where their pin was.
    let info = keys
        .start(Duration::from_secs(3600), |_, _| Ok(()))
        .unwrap();
    assert_eq!(info.from_fingerprint, old.fingerprint());
    let new = keys.forward();
    let new_pin = pin_of(&new);
    assert_eq!(
        pinned.join().unwrap(),
        Ended::Rotated {
            from: pin_of(&old),
            new: new_pin
        }
    );
    assert_eq!(
        bare.join().unwrap(),
        Ended::Rotated {
            from: pin_of(&old),
            new: new_pin
        }
    );
    let config = std::fs::read_to_string(pinned_dir.join("config.toml")).unwrap();
    assert_eq!(
        config,
        format!(
            "# written by install\nport = 7787\ncontroller_pin = \"{}\"\nsettings_key = \"{}\"\n",
            new.fingerprint(),
            new.fingerprint()
        )
    );
    let bare_config = std::fs::read_to_string(bare_dir.join("config.toml")).unwrap();
    assert_eq!(
        bare_config,
        format!(
            "controller_pin = \"{0}\"\nsettings_key = \"{0}\"\n",
            new.fingerprint()
        )
    );

    // They come back under the new key, asked for by name, and are not
    // told again.
    let t = target_in(&addr, &pinned_dir);
    assert_eq!(t.pin, new_pin);
    let (pshared, pstop, pinned) = attempt_in(t, &pinned_id, &pinned_dir);
    let (tshared, tstop, bare) = attempt_in(target_in(&addr, &bare_dir), &bare_id, &bare_dir);
    wait_for("both back under the new key", 5, || {
        [&pshared, &tshared].iter().all(|s| {
            s.link.status().is_some_and(|l| {
                l.connected && l.controller_fingerprint.as_deref() == Some(&new.fingerprint())
            })
        })
    });
    assert_eq!(keys.info().unwrap().old_key_connections, 0);
    // A machine that was away still pins the old key: it meets it, and is
    // told in turn.
    let late_dir = scratch("rot-late");
    let (_, _, late) = attempt_in(
        Target {
            address: addr.clone(),
            found_via: crate::link::FoundVia::Dns,
            pin: pin_of(&old),
        },
        &id(62),
        &late_dir,
    );
    assert_eq!(
        late.join().unwrap(),
        Ended::Rotated {
            from: pin_of(&old),
            new: new_pin
        }
    );

    // Retired: the old key is gone; a machine that still pins it is refused.
    assert!(keys.retire_now());
    let stale = attempt_in(
        Target {
            address: addr.clone(),
            found_via: crate::link::FoundVia::Config,
            pin: pin_of(&old),
        },
        &id(63),
        &scratch("rot-stale"),
    );
    assert!(
        matches!(stale.2.join().unwrap(), Ended::KeyChanged { presented_unproven, .. } if presented_unproven == *new.public_key().as_bytes())
    );
    for stop in [pstop, tstop] {
        stop.stop();
    }
    assert_eq!(pinned.join().unwrap(), Ended::Stopped);
    assert_eq!(bare.join().unwrap(), Ended::Stopped);
    drop(listener);
    for d in [cdir, pinned_dir, bare_dir, late_dir] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn a_rotation_the_trusted_key_did_not_sign_is_refused() {
    use std::net::TcpListener;
    let ctl = id(70);
    let (other, successor) = (id(71), id(72));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let config = ltls::server_config(&ctl).unwrap();
    // A controller that holds the pinned key, sending statements: one
    // signed by another key, one by the successor itself, one for a
    // key it vouches for over nothing it holds — and each answer read.
    let fake = std::thread::spawn(move || {
        let (sock, _) = listener.accept().unwrap();
        let mut t = ltls::Tls::server(sock, config, Duration::from_secs(5)).unwrap();
        let line = |t: &mut ltls::Tls| loop {
            if let ltls::Recv::Line(l) = t.recv().unwrap() {
                let l = String::from_utf8(l).unwrap();
                if !l.contains(r#""e":"hb""#) {
                    return l;
                }
            }
        };
        let _hello = line(&mut t);
        let welcome = Welcome {
            proto: PROTO,
            node_id: id(73).node_id(),
            state: NodeState::Pending,
            controller: ControllerId::default(),
            policy: None,
            pairing: None,
            app_url: None,
            jobs: vec![],
        };
        t.send(&serde_json::to_string(&Response::ok(1, &welcome)).unwrap())
            .unwrap();
        let new = *successor.public_key().as_bytes();
        let forged = [
            other.sign_rotation(&new),
            successor.sign_rotation(&new),
            [0u8; 64],
        ];
        let mut answers = Vec::new();
        for (i, sig) in forged.iter().enumerate() {
            let p = wire::RotateParams {
                new_public_key: hex::encode(new),
                signature: hex::encode(sig),
            };
            t.send(&wire::request(100 + i as u64, name::ROTATE, &p))
                .unwrap();
            answers.push(line(&mut t));
        }
        t.close();
        answers
    });
    let dir = scratch("rot-forged");
    let pin = pin_of(&ctl);
    let (_, _, node) = attempt_in(
        Target {
            address: addr,
            found_via: crate::link::FoundVia::Config,
            pin,
        },
        &id(73),
        &dir,
    );
    let answers = fake.join().unwrap();
    for a in &answers {
        assert!(a.contains(r#""code":"forbidden""#), "{a}");
    }
    assert!(matches!(node.join().unwrap(), Ended::Dropped(_)));
    // Nothing re-pinned.
    assert!(!dir.join("config.toml").exists());

    // An impostor that rotates its own key never gets as far as a
    // statement: the handshake with the pinned key fails first.
    let idir = scratch("rot-impostor-ctl");
    let ikeys = Arc::new(Keys::load(&idir).unwrap());
    ikeys
        .start(Duration::from_secs(3600), |_, _| Ok(()))
        .unwrap();
    let impostor = listen_with(
        "127.0.0.1:0".parse().unwrap(),
        ikeys,
        Arc::new(Registry::new(events(), fast())),
    )
    .unwrap();
    let (_, _, node) = attempt_in(
        Target {
            address: impostor.local_addr.to_string(),
            found_via: crate::link::FoundVia::Config,
            pin,
        },
        &id(73),
        &dir,
    );
    assert!(matches!(node.join().unwrap(), Ended::KeyChanged { .. }));
    assert!(!dir.join("config.toml").exists());
    drop(impostor);
    for d in [dir, idir] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn an_unpaired_machine_dials_nobody_until_it_is_paired() {
    // An address it could dial, in config.toml, but no pin.
    let bait = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    bait.set_nonblocking(true).unwrap();
    let dialled = |bait: &std::net::TcpListener| !matches!(bait.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock);
    let dir = scratch("unpaired");
    let path = dir.join("config.toml");
    let cfg = Config {
        settings_address: Some(bait.local_addr().unwrap().to_string()),
        ..Config::default()
    };
    std::fs::write(&path, toml::to_string(&cfg).unwrap()).unwrap();
    let (shared, nid) = (node_shared(), id(90));
    let stop = shared.stop.clone();
    let thread = {
        let (shared, stop, nid, path) =
            (Arc::clone(&shared), stop.clone(), nid.clone(), path.clone());
        std::thread::spawn(move || {
            crate::node::link::run_loop_at(cfg, nid, facts(), shared, stop, &path)
        })
    };
    wait_for("unpaired", 5, || {
        shared
            .link
            .status()
            .is_some_and(|l| l.state == Some(crate::link::LinkState::Unpaired))
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!dialled(&bait), "an unpaired machine dialled its address");
    let l = shared.link.status().unwrap();
    assert!(!l.connected && l.controller_fingerprint.is_none() && l.error.is_none());

    // Paired while it runs (`pair`: the file, then `link.reload`): it dials
    // the controller named at once, under that key, and waits for approval.
    let ctl = controller(fast());
    let p = crate::node::pair::Pairing::new(
        &crate::identity::format_fingerprint(&pin_of(&ctl.id)),
        Some(&ctl.listener.local_addr.to_string()),
    )
    .unwrap();
    p.write_at(&path).unwrap();
    crate::node::pair::reload(&shared, &path).unwrap();
    wait_for("seen by your home", 5, || summary(&ctl, &nid).is_some());
    wait_for("pending", 5, || {
        shared
            .link
            .status()
            .is_some_and(|l| l.state == Some(crate::link::LinkState::Pending))
    });
    assert!(!dialled(&bait), "the old address was dialled");
    stop.stop();
    thread.join().unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

/// santree: the session host rides the policy of approved machines with
/// santree on, and only theirs; the allow-list is written from the app's
/// set — never before its first — ahead of the policy events, and follows
/// every change of it.
#[test]
fn santree_machines_are_told_the_session_host_and_the_allow_list_leads() {
    use crate::link::wire::{Policy, SessionHost};
    let dir = scratch("santree-allow");
    let allow = dir.join("session-host-allow.json");
    let cid = id(200);
    let events = events();
    let registry =
        Arc::new(Registry::new(Arc::clone(&events), fast()).with_allow_list(allow.clone()));
    let listener = listen("127.0.0.1:0".parse().unwrap(), &cid, Arc::clone(&registry)).unwrap();
    let ctl = Ctl {
        id: cid,
        registry,
        listener,
        events,
    };
    let (on, off) = (id(41), id(42));
    let (s_on, s_off) = (node_shared(), node_shared());
    let t = target(&ctl, pin_of(&ctl.id));
    let n_on = spawn_node(t.clone(), on.clone(), Arc::clone(&s_on), "santree-on");
    let n_off = spawn_node(t, off.clone(), Arc::clone(&s_off), "santree-off");
    wait_for("both pending", 5, || {
        [&on, &off]
            .iter()
            .all(|n| summary(&ctl, n).is_some_and(|s| s.connected && s.state == NodeState::Pending))
    });
    assert!(
        !allow.exists(),
        "nothing is written before the app's first set"
    );

    let host = SessionHost {
        address: "box.example.org:7789".into(),
        public_key: "ab".repeat(32),
    };
    ctl.registry.set_session_host(host.clone());
    let santree = Policy {
        santree: true,
        ..Policy::default()
    };
    let listed = |ids: &[&Identity]| {
        let doc: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&allow).unwrap()).unwrap();
        let have: Vec<String> = doc["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["id"].as_str().unwrap().to_string())
            .collect();
        let mut want: Vec<String> = ids.iter().map(|i| i.node_id()).collect();
        want.sort();
        have == want
    };
    ctl.registry.set_desired(vec![
        entry(&on, DesiredState::Approved, santree.clone()),
        entry(&off, DesiredState::Approved, Policy::default()),
    ]);
    // The moment the machine holds santree on, the file already lists it.
    wait_for("santree on", 5, || s_on.settings.policy().santree);
    assert!(listed(&[&on]));
    assert_eq!(s_on.settings.policy().session_host, Some(host.clone()));
    wait_for("the other approved", 5, || {
        summary(&ctl, &off).is_some_and(|s| s.state == NodeState::Approved)
    });
    assert_eq!(
        s_off.settings.policy().session_host,
        None,
        "only santree machines"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&allow).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    // A new host key reaches the santree machine at once.
    let moved = SessionHost {
        public_key: "cd".repeat(32),
        ..host
    };
    ctl.registry.set_session_host(moved.clone());
    wait_for("the new key", 5, || {
        s_on.settings.policy().session_host.as_ref() == Some(&moved)
    });
    assert_eq!(s_off.settings.policy().session_host, None);

    // santree off: out of the file, and the machine told.
    ctl.registry.set_desired(vec![
        entry(&on, DesiredState::Approved, Policy::default()),
        entry(&off, DesiredState::Approved, Policy::default()),
    ]);
    assert!(listed(&[]));
    wait_for("santree off", 5, || !s_on.settings.policy().santree);
    assert_eq!(s_on.settings.policy().session_host, None);
    n_on.stop();
    n_off.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_leave_nobody_heard_is_not_acknowledged() {
    let ctl = controller(fast());
    let refused = ctl.registry.left("n1").unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unavailable);
    let app = ctl.events.subscribe();
    ctl.registry.left("n1").unwrap();
    assert!(app.try_iter().any(|l| l.contains("\"nodes.left\"")));
}

#[test]
fn a_machine_whose_leave_nobody_heard_stays_linked_and_can_try_again() {
    let ctl = controller(fast());
    let nid = id(53);
    let s = node_shared();
    let n = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        nid.clone(),
        Arc::clone(&s),
        "unheard",
    );
    approve(&ctl.registry, &nid, Default::default());
    wait_for("approved and linked", 5, || s.link.linked());
    // The app is down: the machine is told so, and keeps its link.
    let refused = s
        .link
        .request_leave()
        .recv_timeout(Duration::from_secs(5))
        .expect("your home answered the leave");
    assert!(refused.unwrap_err().contains("not listening"));
    std::thread::sleep(Duration::from_millis(300));
    assert!(summary(&ctl, &nid).unwrap().connected);
    // The app is back: the next try is heard, and the machine goes.
    let _app = ctl.events.subscribe();
    s.link
        .request_leave()
        .recv_timeout(Duration::from_secs(5))
        .expect("your home answered the leave")
        .unwrap();
    assert!(matches!(n.thread.join().unwrap(), Ended::Dropped(_)));
}

#[test]
fn a_machine_that_logs_out_is_heard_and_a_revoked_one_hears_it_first() {
    let ctl = controller(fast());
    let subscribed = ctl.events.subscribe();
    let (leaver, revoked) = (id(51), id(52));
    let (s_leaver, s_revoked) = (node_shared(), node_shared());
    let t = target(&ctl, pin_of(&ctl.id));
    let n_leaver = spawn_node(t.clone(), leaver.clone(), Arc::clone(&s_leaver), "leaver");
    let n_revoked = spawn_node(t, revoked.clone(), Arc::clone(&s_revoked), "revoked-first");
    ctl.registry.set_desired(vec![
        entry(&leaver, DesiredState::Approved, Default::default()),
        entry(&revoked, DesiredState::Approved, Default::default()),
    ]);
    wait_for("both approved", 5, || {
        [&leaver, &revoked].iter().all(|n| {
            summary(&ctl, n).is_some_and(|s| s.connected && s.state == NodeState::Approved)
        })
    });

    // Logging out: the machine says so, the controller acknowledges, the
    // machine closes, and the app hears `nodes.left` — the controller
    // forgets nothing itself.
    let told = s_leaver.link.request_leave();
    told.recv_timeout(Duration::from_secs(5))
        .expect("your home answered the leave")
        .expect("your home acknowledged the leave");
    wait_for("nodes.left", 5, || {
        subscribed
            .try_iter()
            .any(|l| l.contains("\"nodes.left\"") && l.contains(&leaver.node_id()))
    });
    assert!(matches!(n_leaver.thread.join().unwrap(), Ended::Dropped(_)));
    assert_eq!(summary(&ctl, &leaver).unwrap().state, NodeState::Approved);

    // Revoked: however busy the machine is pushing, it reads why before
    // its connection goes (the controller closes gracefully).
    for _ in 0..5 {
        s_revoked
            .link
            .set_status(|l| l.error = Some("x".repeat(64 * 1024)));
    }
    ctl.registry.set_desired(vec![entry(
        &revoked,
        DesiredState::Revoked,
        Default::default(),
    )]);
    assert_eq!(n_revoked.thread.join().unwrap(), Ended::Revoked);
}

/// The next answer to request `rid` on a raw connection, as a line.
fn answer_to(t: &mut ltls::Tls, rid: u64) -> String {
    let want = format!("\"id\":{rid},");
    for _ in 0..100 {
        if let ltls::Recv::Line(l) = t.recv().unwrap() {
            let l = String::from_utf8_lossy(&l).into_owned();
            if l.contains(&want) {
                return l;
            }
        }
    }
    panic!("no answer to request {rid}");
}

#[test]
fn a_machine_asks_for_its_settings_and_only_the_app_s_set_changes_them() {
    use crate::node::settings::{Asked, Key};
    let ctl = controller(Limits {
        policy_requests_per_minute: 4,
        ..fast()
    });
    let nid = id(61);
    let s = node_shared();
    let n = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        nid.clone(),
        Arc::clone(&s),
        "asker",
    );
    let on = crate::link::wire::Policy {
        awake_hold: true,
        claude_remote_control: true,
        ..Default::default()
    };
    approve(&ctl.registry, &nid, on.clone());
    wait_for("approved and linked", 5, || {
        s.link.linked() && s.settings.policy().awake_hold
    });
    let failed_with = |s: &Shared, needle: &str| {
        crate::core::status::settings_view(s, None)
            .failed
            .iter()
            .any(|f| f.key == Key::AwakeHold && f.why.contains(needle))
    };

    // The app is down (nobody subscribed): refused, shown, nothing changed.
    assert_eq!(
        s.settings
            .ask(Key::AwakeHold, false, s.link.linked())
            .unwrap(),
        Asked::Sent
    );
    wait_for("refused: the app is not listening", 5, || {
        failed_with(&s, "not listening")
    });
    assert!(s.settings.policy().awake_hold);

    // The app listens: it hears the request; the machine's policy moves only
    // when the app's set carries it.
    let app = ctl.events.subscribe();
    let app = &app;
    assert_eq!(
        s.settings
            .ask(Key::AwakeHold, false, s.link.linked())
            .unwrap(),
        Asked::Sent
    );
    let heard = |want: &str| {
        let want = want.to_string();
        let id = nid.node_id();
        move || {
            app.try_iter().any(|l| {
                l.contains("\"nodes.policy_request\"") && l.contains(&id) && l.contains(&want)
            })
        }
    };
    wait_for(
        "the app hears OFF",
        5,
        heard(r#""changes":{"awake_hold":false}"#),
    );
    assert!(
        crate::core::status::settings_view(&s, None)
            .failed
            .is_empty(),
        "the failure is replaced"
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        s.settings.policy().awake_hold,
        "your home changes nothing itself"
    );
    assert_eq!(
        crate::core::status::settings_view(&s, None).pending.len(),
        1
    );
    let off = crate::link::wire::Policy {
        awake_hold: false,
        ..on.clone()
    };
    approve(&ctl.registry, &nid, off.clone());
    wait_for("OFF applied, pending cleared", 5, || {
        !s.settings.policy().awake_hold
            && crate::core::status::settings_view(&s, None)
                .pending
                .is_empty()
    });

    // And back ON the same way.
    assert_eq!(
        s.settings
            .ask(Key::AwakeHold, true, s.link.linked())
            .unwrap(),
        Asked::Sent
    );
    wait_for(
        "the app hears ON",
        5,
        heard(r#""changes":{"awake_hold":true}"#),
    );
    approve(&ctl.registry, &nid, on.clone());
    wait_for("ON applied", 5, || {
        s.settings.policy().awake_hold
            && crate::core::status::settings_view(&s, None)
                .pending
                .is_empty()
    });

    // Its share of a minute is 4 here, and three are spent (the refused one
    // counts): the fourth goes, the fifth is refused.
    s.settings
        .ask(Key::ClaudeRemoteControl, false, s.link.linked())
        .unwrap();
    wait_for(
        "the app hears the fourth",
        5,
        heard(r#""changes":{"claude_remote_control":false}"#),
    );
    s.settings
        .ask(Key::AwakeHold, false, s.link.linked())
        .unwrap();
    wait_for("refused: too many", 5, || failed_with(&s, "a minute"));
    n.stop();

    // santree ON never travels the link: the controller refuses it from a
    // machine that tries anyway, as it refuses an unknown setting, and the
    // app hears nothing of either.
    let app = ctl.events.subscribe();
    let other = id(62);
    approve(&ctl.registry, &other, on.clone());
    let (mut t, first) = raw(&ctl, &other).unwrap();
    assert!(first.contains(r#""state":"approved""#), "{first}");
    t.send(&wire::request(
        1001,
        name::POLICY_REQUEST,
        &serde_json::json!({"santree": true}),
    ))
    .unwrap();
    let a = answer_to(&mut t, 1001);
    assert!(
        a.contains("bad_request") && a.contains("from Daedalus"),
        "{a}"
    );
    t.send(&wire::request(
        1002,
        name::POLICY_REQUEST,
        &serde_json::json!({"providers": {}}),
    ))
    .unwrap();
    assert!(answer_to(&mut t, 1002).contains("bad_request"));
    t.send(&wire::request(
        1003,
        name::POLICY_REQUEST,
        &serde_json::json!({}),
    ))
    .unwrap();
    assert!(answer_to(&mut t, 1003).contains("at least one"));
    // santree OFF is the machine's to ask.
    t.send(&wire::request(
        1004,
        name::POLICY_REQUEST,
        &serde_json::json!({"santree": false}),
    ))
    .unwrap();
    assert!(answer_to(&mut t, 1004).contains(r#""ok":{"accepted":true}"#));
    let lines: Vec<String> = app.try_iter().map(|l| l.to_string()).collect();
    let asked: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains("nodes.policy_request"))
        .collect();
    assert_eq!(asked.len(), 1, "{lines:?}");
    assert!(asked[0].contains(r#""changes":{"santree":false}"#));

    // A machine the app has not approved asks nothing.
    let stranger = id(63);
    let (mut t, first) = raw(&ctl, &stranger).unwrap();
    assert!(first.contains(r#""state":"pending""#), "{first}");
    t.send(&wire::request(
        1001,
        name::POLICY_REQUEST,
        &serde_json::json!({"awake_hold": false}),
    ))
    .unwrap();
    assert!(answer_to(&mut t, 1001).contains("not approved"));
}

/// A phone's telemetry as the iOS app sends it (ios/core's `daedalus_report`):
/// what it can know, and nothing else.
fn phone_telemetry() -> serde_json::Value {
    serde_json::json!({
        "sampled_at": "2026-11-12T10:00:00Z",
        "machine": {"manufacturer": "Apple", "model": "iPhone17,1", "form": "phone"},
        "os": {"build": "24A335"},
        "memory": {"total_bytes": 8_000_000_000u64, "used_bytes": 5_000_000_000u64},
        "disks": [{"mount": "/", "total_bytes": 256_000_000_000u64, "free_bytes": 100_000_000_000u64}],
        "battery": {"percent": 82.0, "charging": true, "low_power": false},
        "accessories": [{
            "kind": "watch",
            "name": "Santiago’s Apple Watch",
            "model": "Watch7,5",
            "os_name": "watchOS",
            "os_version": "26.1",
            "os_build": "23S37",
            "battery": {"percent": 64.0, "charging": false, "low_power": false},
            "storage_total_bytes": 64_000_000_000u64,
            "storage_free_bytes": 41_000_000_000u64,
            "sampled_at": "2026-11-12T09:58:30Z"
        }]
    })
}

fn phone_hello() -> Hello {
    Hello {
        agent_version: "1.0.0".into(),
        os: "ios".into(),
        arch: "aarch64".into(),
        hostname: "Santiago’s iPhone".into(),
        facts: wire::HelloFacts {
            os_name: "iOS".into(),
            os_version: "27.0".into(),
            model: Some("iPhone17,1".into()),
            ..Default::default()
        },
        capabilities: vec![crate::api::wire::Capability::TelemetryMinimal],
        telemetry: crate::core::config::TelemetryLevel::Minimal,
        ..Default::default()
    }
}

/// A light node on its own thread: the shared crate's client, the one the
/// iOS library runs (core/src/link/client.rs).
fn spawn_light(
    ctl: &Ctl,
    nid: &Identity,
) -> (
    Arc<daedalus_core::link::client::Light>,
    Shutdown,
    std::thread::JoinHandle<()>,
) {
    use daedalus_core::link::client::{Cadence as LightCadence, Light};
    let link = Light::new(
        nid,
        crate::net::Dialer::Direct,
        ctl.listener.local_addr.to_string(),
        pin_of(&ctl.id),
        phone_hello(),
    )
    .unwrap()
    .with_cadence(LightCadence {
        heartbeat: Duration::from_millis(300),
        dead_after: Duration::from_secs(3),
        push_every: Duration::from_secs(60),
        backoff_min: Duration::from_millis(100),
        backoff_max: Duration::from_millis(400),
    });
    let stop = Shutdown::new();
    let thread = {
        let (link, stop) = (Arc::clone(&link), stop.clone());
        std::thread::spawn(move || link.run(&stop))
    };
    (link, stop, thread)
}

fn light_entry(nid: &Identity) -> DesiredEntry {
    DesiredEntry {
        kind: wire::NodeKind::Light,
        name: Some("iPhone".into()),
        // What a careless set would carry for it: a santree grant, a
        // lemonade offer, a link alert. None of them holds for a light node.
        policy: crate::link::wire::Policy {
            santree: true,
            ..claude_policy()
        },
        offer_lemonade: true,
        alert_link: true,
        ..entry(nid, DesiredState::Approved, claude_policy())
    }
}

#[test]
fn a_light_node_reports_its_telemetry_and_is_asked_nothing() {
    use crate::link::LinkState;
    let dir = scratch("light-allow");
    let allow = dir.join("session-host-allow.json");
    let cid = id(200);
    let events = events();
    let registry =
        Arc::new(Registry::new(Arc::clone(&events), fast()).with_allow_list(allow.clone()));
    let listener = listen("127.0.0.1:0".parse().unwrap(), &cid, Arc::clone(&registry)).unwrap();
    let ctl = Ctl {
        id: cid,
        registry,
        listener,
        events,
    };
    ctl.registry
        .set_session_host(crate::link::wire::SessionHost {
            address: "box.example.org:7789".into(),
            public_key: "ab".repeat(32),
        });
    let phone = id(70);
    let pid = phone.node_id();

    // Unknown to the app: pending, and already told apart by its hello.
    let (link, stop, thread) = spawn_light(&ctl, &phone);
    link.report(&phone_telemetry()).unwrap();
    wait_for("the phone pending", 5, || {
        link.status().state == Some(LinkState::Pending)
    });
    let s = summary(&ctl, &phone).unwrap();
    assert_eq!(
        (s.state, s.kind, s.connected),
        (NodeState::Pending, wire::NodeKind::Light, true)
    );
    assert_eq!(s.os.as_deref(), Some("ios"));
    assert_eq!(s.hostname.as_deref(), Some("Santiago’s iPhone"));
    assert_eq!(s.agent_version.as_deref(), Some("1.0.0"));
    // No telemetry is kept of a pending key: the model is its hello's.
    assert_eq!(s.model.as_deref(), Some("iPhone17,1"));
    assert_eq!((s.lan_ip, s.mac, s.form), (None, None, None));

    // Approved in place, as light: it hears where it stands, and pushes.
    let ok = ctl.registry.set_desired(vec![light_entry(&phone)]);
    assert_eq!(ok.approved, vec![pid.clone()]);
    assert!(ok.policy.is_empty());
    wait_for("the phone's telemetry", 5, || {
        ctl.registry
            .get(&pid, true)
            .is_ok_and(|d| d.telemetry.is_some())
    });
    assert_eq!(link.status().state, Some(LinkState::Approved));
    let d = ctl.registry.get(&pid, true).unwrap();
    let t = d.telemetry.unwrap();
    assert_eq!(t.machine.model.as_deref(), Some("iPhone17,1"));
    assert_eq!(t.machine.form.as_deref(), Some("phone"));
    assert_eq!(t.os.build.as_deref(), Some("24A335"));
    assert_eq!(t.memory.total_bytes, Some(8_000_000_000));
    assert_eq!(t.disks[0].free_bytes, Some(100_000_000_000));
    let b = t.battery.unwrap();
    assert_eq!(
        (b.percent, b.charging, b.low_power),
        (Some(82.0), Some(true), Some(false))
    );
    // What a phone cannot know stays unsaid.
    assert_eq!(
        (t.cpu.usage_pct, t.process_count, t.updates),
        (None, None, None)
    );
    assert_eq!((b.health_pct, b.cycles), (None, None));
    // Its watch, as it reported it: kept with the document, never a node.
    assert_eq!(t.accessories.len(), 1);
    let w = &t.accessories[0];
    assert_eq!(w.kind, crate::telemetry::AccessoryKind::Watch);
    assert_eq!(
        (
            w.name.as_deref(),
            w.model.as_deref(),
            w.os_version.as_deref()
        ),
        (
            Some("Santiago’s Apple Watch"),
            Some("Watch7,5"),
            Some("26.1")
        )
    );
    assert_eq!(w.battery.as_ref().and_then(|b| b.percent), Some(64.0));
    assert_eq!(w.storage_free_bytes, Some(41_000_000_000));
    assert_eq!(ctl.registry.list().len(), 1);
    let s = d.node;
    assert_eq!(s.kind, wire::NodeKind::Light);
    assert_eq!(s.form.as_deref(), Some("phone"));
    // Its status says what its hello did — the OS version the app reads
    // there — and holds nothing awake; no Claude, no providers.
    wait_for("the phone's status", 5, || {
        summary(&ctl, &phone).is_some_and(|s| s.status.is_some())
    });
    let st = summary(&ctl, &phone).unwrap().status.unwrap();
    assert_eq!(
        (
            st.facts.os.as_str(),
            st.facts.os_version.as_str(),
            st.version.as_str()
        ),
        ("ios", "27.0", "1.0.0")
    );
    assert!(!st.awake_hold && !st.policy.awake_hold && !st.policy.claude_remote_control);
    assert!(st.claude.is_none() && st.controller.is_none());
    assert!(s.claude.is_none());
    assert!(d.providers.is_none());
    assert_eq!(d.hello.unwrap().kind, Some(wire::NodeKind::Light));

    // No santree grant reached the session host's allow-list, whatever the
    // set carried.
    let listed = std::fs::read_to_string(&allow).unwrap();
    assert!(!listed.contains(&pid), "{listed}");

    // No command, no session verb, no provider verb: refused, never queued.
    for e in [
        ctl.registry
            .command(&pid, Command::CheckUpdate)
            .unwrap_err(),
        ctl.registry
            .claude_session(&pid, crate::claude::SessionAction::Stop, "abc")
            .unwrap_err(),
    ] {
        assert_eq!(e.code, ErrorCode::Unsupported, "{}", e.msg);
        assert!(e.msg.contains("light node"), "{}", e.msg);
    }

    // The page: its battery, memory and volume, the link — and no alert, no
    // Claude, no providers, no counts it cannot read.
    let page = ctl.registry.metrics();
    let mine: Vec<&str> = page.lines().filter(|l| l.contains(&pid)).collect();
    let has = |needle: &str| mine.iter().any(|l| l.starts_with(needle));
    let value = |needle: &str| {
        mine.iter()
            .find(|l| l.starts_with(needle))
            .and_then(|l| l.rsplit(' ').next())
            .map(str::to_string)
    };
    assert_eq!(value("daedalus_agent_link_alert{").as_deref(), Some("0"));
    assert_eq!(value("daedalus_agent_link_up{").as_deref(), Some("1"));
    assert_eq!(
        value("daedalus_agent_battery_percent{").as_deref(),
        Some("82")
    );
    assert_eq!(
        value("daedalus_agent_battery_charging{").as_deref(),
        Some("1")
    );
    assert_eq!(
        value("daedalus_agent_battery_low_power{").as_deref(),
        Some("0")
    );
    assert_eq!(
        value("daedalus_agent_accessory_battery_percent{").as_deref(),
        Some("64")
    );
    assert!(mine
        .iter()
        .any(|l| l.starts_with("daedalus_agent_accessory_info{")
            && l.contains(r#"machine="iPhone""#)
            && l.contains(r#"accessory="Santiago’s Apple Watch",kind="watch",model="Watch7,5",os_version="26.1""#)
            && l.ends_with(" 1")));
    assert!(has("daedalus_agent_memory_total_bytes{"));
    assert!(has("daedalus_agent_disk_free_bytes{"));
    assert!(mine.iter().any(|l| l.starts_with("daedalus_agent_info{")
        && l.contains(r#"os="ios""#)
        && l.contains(r#"machine="iPhone""#)
        && l.contains(r#"version="1.0.0""#)
        && l.contains(r#"model="iPhone17,1""#)));
    for absent in [
        "daedalus_agent_claude_up{",
        "daedalus_agent_services_down{",
        "daedalus_agent_apps{",
        "daedalus_agent_provider_up{",
    ] {
        assert!(!has(absent), "{absent} in {mine:?}");
    }

    // Unpaired from the device: the app hears `nodes.left`, as for a Mac
    // that logs out, and the link dials nobody again.
    let app = ctl.events.subscribe();
    link.leave(Duration::from_secs(5)).unwrap();
    assert!(app
        .try_iter()
        .any(|l| l.contains("nodes.left") && l.contains(&pid)));
    thread.join().unwrap();
    drop(stop);
    wait_for("the phone gone", 5, || {
        summary(&ctl, &phone).is_some_and(|s| !s.connected)
    });
    let s = summary(&ctl, &phone).unwrap();
    assert_eq!(
        (s.state, s.kind),
        (NodeState::Approved, wire::NodeKind::Light)
    );
    let page = ctl.registry.metrics();
    assert!(page.contains(&format!("daedalus_agent_link_alert{{node=\"{pid}\"}} 0")));
    assert!(page
        .lines()
        .any(|l| l.starts_with("daedalus_agent_link_up{")
            && l.contains(&pid)
            && l.ends_with(" 0")));
    // Still nothing kept for it to do when it comes back.
    assert_eq!(
        ctl.registry
            .command(&pid, Command::CheckUpdate)
            .unwrap_err()
            .code,
        ErrorCode::Unsupported
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_light_node_is_sent_no_policy_and_only_its_telemetry_is_kept() {
    let ctl = controller(fast());
    // The app's set calls the key an agent's; the hello says light, and
    // that is enough.
    let phone = id(71);
    let pid = phone.node_id();
    approve(&ctl.registry, &phone, claude_policy());
    let light = |h: &mut Hello| {
        let node_id = h.node_id.clone();
        *h = Hello {
            proto: PROTO,
            node_id,
            kind: Some(wire::NodeKind::Light),
            ..phone_hello()
        };
    };
    let (mut t, first) = raw_hello(&ctl, &phone, light).unwrap();
    assert!(first.contains(r#""state":"approved""#), "{first}");
    assert!(first.contains(r#""policy":null"#), "{first}");
    // A Claude report, a providers list: neither is a light node's to
    // push, and neither is kept. Its telemetry is.
    t.send(&wire::event(
        name::CLAUDE,
        &serde_json::json!({"state": "running"}),
    ))
    .unwrap();
    t.send(&wire::event(name::PROVIDERS, &serde_json::json!([])))
        .unwrap();
    t.send(&wire::event(name::TELEMETRY, &phone_telemetry()))
        .unwrap();
    wait_for("the telemetry kept", 5, || {
        ctl.registry
            .get(&pid, true)
            .is_ok_and(|d| d.telemetry.is_some())
    });
    let d = ctl.registry.get(&pid, true).unwrap();
    assert_eq!(d.node.kind, wire::NodeKind::Light);
    assert!(d.node.claude.is_none() && d.providers.is_none());
    assert!(ctl.registry.claude(&pid).unwrap().report.is_none());
    // A changed policy is not sent to it, and it may ask for none.
    let ok = approve(
        &ctl.registry,
        &phone,
        crate::link::wire::Policy {
            awake_hold: false,
            ..claude_policy()
        },
    );
    assert!(ok.policy.is_empty(), "{ok:?}");
    t.send(&wire::request(
        1001,
        name::POLICY_REQUEST,
        &serde_json::json!({"awake_hold": false}),
    ))
    .unwrap();
    assert!(answer_to(&mut t, 1001).contains(r#""code":"unsupported""#));
    assert!(ctl
        .registry
        .metrics()
        .contains(&format!("daedalus_agent_link_alert{{node=\"{pid}\"}} 0")));

    // An agent's hello is unchanged by any of this: no `kind` on the wire.
    let line = wire::request(
        1,
        name::HELLO,
        &hello_of(&Config::default(), &id(72), &facts()),
    );
    assert!(
        !line.contains("kind") && !line.contains("\"model\""),
        "{line}"
    );
}

/// A machine whose config.toml has `allow`: what the box's policy asks of it
/// beyond the list reads as off on the machine, a command it needs is
/// answered `refused` (and the controller keeps that code for the app),
/// and both reach the box in the machine's status document. What `allow`
/// names (here the update check) still goes through.
#[test]
fn a_machine_refuses_what_its_allow_does_not_name_and_says_so() {
    use crate::core::allow::{Allow, Entry};
    let ctl = controller(fast());
    let nid = id(41);
    let policy = crate::link::wire::Policy {
        runners: crate::link::wire::RunnersPolicy {
            enabled: true,
            ..Default::default()
        },
        ..claude_policy()
    };
    approve(&ctl.registry, &nid, policy.clone());
    let shared = node_shared();
    // Everything but remote control, the runners and Claude's sessions.
    let list: Vec<String> = Entry::all()
        .filter(|e| {
            !matches!(
                e,
                Entry::RemoteControl | Entry::Runners | Entry::ClaudeSessions
            )
        })
        .map(|e| e.name().to_string())
        .collect();
    shared.settings.set_allow(Allow::of(Some(&list)));
    let node = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        nid.clone(),
        Arc::clone(&shared),
        "allow",
    );
    wait_for("the policy", 5, || shared.settings.raw_policy() == policy);
    let taken = shared.settings.policy();
    assert!(!taken.claude_remote_control && !taken.runners.enabled);
    assert_eq!(taken.claude_workdir.as_deref(), Some("/work"));

    // Refused: the code survives the controller.
    let e = ctl
        .registry
        .command(&nid.node_id(), Command::ClaudeRestart)
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Refused, "{}", e.msg);
    assert!(e.msg.contains("remote_control"), "{}", e.msg);
    assert!(!shared.claude.instruction_waiting());
    let e = ctl
        .registry
        .claude_session(
            &nid.node_id(),
            crate::claude::SessionAction::Resume,
            "abdda3a9-0cb2-43f1-b13e-37f25a755fce",
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Refused, "{}", e.msg);
    // Named: through.
    assert!(ctl
        .registry
        .command(&nid.node_id(), Command::CheckUpdate)
        .is_ok());

    // The box's copy of the status page says what was refused.
    wait_for("the refusals on your home", 5, || {
        summary(&ctl, &nid)
            .and_then(|s| s.status)
            .is_some_and(|d| d.allow.commands_refused.len() == 2)
    });
    let doc = summary(&ctl, &nid).unwrap().status.unwrap();
    assert_eq!(doc.allow.policy_refused, ["remote_control", "runners"]);
    assert_eq!(doc.allow.entries.as_ref().map(Vec::len), Some(list.len()));
    let what: Vec<&str> = doc
        .allow
        .commands_refused
        .iter()
        .map(|r| r.what.as_str())
        .collect();
    assert_eq!(what, ["claude_restart", "claude_session"]);
    assert!(!doc.policy.claude_remote_control);
    node.stop();
}

/// Every request the server can send, each with parameters that name
/// something the agent has: from the list itself (link/asked.rs), so a new
/// one is asked too.
fn every_request() -> Vec<(Asked, serde_json::Value)> {
    // A new command does not compile here until it follows another.
    let after = |c: Option<Command>| match c {
        None => Some(Command::CheckUpdate),
        Some(Command::CheckUpdate) => Some(Command::ClaudeRestart),
        Some(Command::ClaudeRestart) => None,
    };
    let mut out = vec![];
    for a in Asked::ALL {
        match a {
            Asked::Command => {
                let mut c = after(None);
                while let Some(command) = c {
                    out.push((a, serde_json::json!({ "command": command })));
                    c = after(c);
                }
            }
            Asked::Integration => out.extend(crate::integrations::ALL.iter().map(|i| {
                (
                    a,
                    serde_json::json!({"integration": i.id, "version": 1, "body": {}}),
                )
            })),
            _ => out.push((a, serde_json::json!({}))),
        }
    }
    out
}

/// The card's proof (9.8): a machine that has just joined refuses every
/// action, whatever the server asks, and says no more of itself than joining
/// needs. Only the server's key may hand over to the next, signed by itself.
#[test]
fn a_freshly_joined_machine_refuses_every_action() {
    use crate::core::allow::{Allow, Entry};
    let ctl = controller(fast());
    let nid = id(42);
    let policy = crate::link::wire::Policy {
        runners: crate::link::wire::RunnersPolicy {
            enabled: true,
            ..Default::default()
        },
        awake_hold: true,
        santree: true,
        integrations: crate::integrations::ALL
            .iter()
            .map(|i| i.id.to_string())
            .collect(),
        agent_pin: Some("9.9.9".into()),
        ..claude_policy()
    };
    approve(&ctl.registry, &nid, policy.clone());
    let shared = node_shared();
    shared.settings.set_allow(Allow::of(Some(&[])));
    let node = spawn_node(
        target(&ctl, pin_of(&ctl.id)),
        nid.clone(),
        Arc::clone(&shared),
        "fresh",
    );
    wait_for("the policy", 5, || shared.settings.raw_policy().santree);
    let taken = shared.settings.policy();
    assert!(!taken.awake_hold && !taken.santree && !taken.runners.enabled);
    assert!(!taken.claude_remote_control && taken.agent_pin.is_none());
    assert!(taken.integrations.is_empty() && taken.providers.is_empty());

    let asked = every_request();
    assert!(asked.len() > Asked::ALL.len());
    for (a, p) in &asked {
        let want = match a {
            Asked::Rotate => ErrorCode::BadRequest,
            _ => ErrorCode::Refused,
        };
        assert_eq!(
            ctl.registry.ask_anyway(&nid.node_id(), *a, p),
            Err(want),
            "{a:?} {p}"
        );
    }
    assert!(!shared.claude.instruction_waiting() && !shared.update.take_check_request());

    wait_for("the refusals on the server", 5, || {
        summary(&ctl, &nid)
            .and_then(|s| s.status)
            .is_some_and(|d| d.allow.commands_refused.len() == asked.len() - 1)
    });
    let d = ctl.registry.get(&nid.node_id(), true).unwrap();
    assert!(d.telemetry.is_none() && d.providers.is_none());
    let h = d.hello.unwrap();
    assert!(h.facts.cpu.is_empty() && h.facts.memory_bytes.is_none());
    let doc = d.node.status.unwrap();
    assert!(doc.allow.complete);
    assert_eq!(doc.allow.entries, Some(vec![]));
    assert!(Entry::all().all(|e| !doc.allow.permits(e)));
    assert!(doc.facts.cpu.is_empty() && doc.uptime_secs == 0 && doc.booted_at.is_none());
    assert!(doc.containers.is_none() && doc.runners.is_none() && doc.claude.is_none());
    node.stop();
}

mod inventory;

#[cfg(target_os = "linux")]
mod load;

#[cfg(target_os = "linux")]
mod grants;
// The authority record must be Linux root's, as for grants.
#[cfg(target_os = "linux")]
#[cfg(not(windows))]
mod meeting;

#[test]
fn a_computer_that_slept_through_a_change_of_the_tools_gets_it_when_it_wakes() {
    use crate::controller::tools::tests::list;
    let ctl = controller(fast());
    let nid = id(77);
    let me = nid.node_id();
    approve(&ctl.registry, &nid, Default::default());
    let wake = || {
        spawn_node(
            target(&ctl, pin_of(&ctl.id)),
            nid.clone(),
            node_shared(),
            "tools",
        )
    };
    let versions = |n: &Node| {
        let lines = n.shared.settings.policy().tools?;
        Some(lines.into_iter().map(|w| w.version).collect::<Vec<_>>())
    };
    let node = wake();
    wait_for("the link", 5, || {
        summary(&ctl, &nid).is_some_and(|s| s.connected && s.status.is_some())
    });
    // A home without a list, or an older one, says nothing of them.
    assert_eq!(versions(&node), None);
    ctl.registry.set_tools(Some(list("1.0.0", &[&me])));
    wait_for("its lines", 5, || {
        versions(&node) == Some(vec!["1.0.0".into()])
    });
    node.stop();
    wait_for("the disconnect", 5, || {
        summary(&ctl, &nid).is_some_and(|s| !s.connected)
    });
    let reach = || ctl.registry.tools_reports()[0].state;
    assert_eq!(reach(), crate::api::wire::ToolsReach::Away);

    ctl.registry.set_tools(Some(list("2.0.0", &[&me])));
    let node = wake();
    wait_for("the change it slept through", 5, || {
        versions(&node) == Some(vec!["2.0.0".into()])
    });
    // Off the list, it is told so.
    ctl.registry.set_tools(Some(list("2.0.0", &["home"])));
    wait_for("an empty list", 5, || versions(&node) == Some(vec![]));
    node.stop();
}
