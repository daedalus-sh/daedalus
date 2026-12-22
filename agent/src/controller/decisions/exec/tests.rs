//! The card's checks on the executor, with every effect simulated: the old
//! worker fenced off, a sleeping controller, a lost acknowledgement, a
//! policy write and the way back.
use super::*;
use crate::controller::decisions::{decode, plan, Row, View};
use daedalus_store::ownership::machines::digest;
use serde_json::Map;

const A: &str = "0123456789abcdef";
const B: &str = "fedcba9876543210";
const LEGACY: Fence = Fence {
    family: FAMILY,
    epoch: "external-1",
    executor: Executor::Legacy,
    generation: 1,
};

#[derive(Default)]
struct Fake {
    log: Vec<String>,
    on_refresh: Option<Box<dyn FnMut()>>,
    on_forward: Option<Box<dyn FnMut()>>,
    asleep: bool,
    lost: bool,
    pending: Option<Image>,
}
impl Effects for Fake {
    fn pending(&mut self, id: &str) -> Result<Option<Image>> {
        self.log.push(format!("pending {id}"));
        Ok(self.pending.clone())
    }
    fn sync_desired(&mut self) -> Result<()> {
        self.log.push("sync".into());
        if self.asleep {
            bail!("the controller did not answer")
        }
        Ok(())
    }
    fn after_decision(&mut self) {
        self.log.push("after".into());
    }
    fn request_gateway_sync(&mut self) {
        self.log.push("gateway".into());
    }
    fn refresh_runner_pins(&mut self) {
        self.log.push("pins".into());
        if let Some(refresh) = &mut self.on_refresh {
            refresh();
        }
    }
    fn forward(&mut self, method: &str, _: &Value) -> Result<Value> {
        self.log.push(format!("forward {method}"));
        if let Some(meanwhile) = &mut self.on_forward {
            meanwhile();
        }
        if self.lost {
            bail!("no acknowledgement")
        }
        Ok(json!({"delivered": true, "request": "feedfacefeedface"}))
    }
    fn answer(&mut self, step: &Step) -> Result<Value> {
        self.log.push(format!("answer {step:?}"));
        Ok(json!({"ok": true}))
    }
    fn delegate(&mut self, step: &Step) -> Result<()> {
        self.log.push(format!("node {step:?}"));
        Ok(())
    }
}

fn image(id: &str, state: &str) -> Image {
    json!({"id": id, "public_key": format!("key-{id}"), "state": state, "hostname": "pc",
           "os": "windows", "policy": {}})
    .as_object()
    .unwrap()
    .clone()
}

struct Dir(std::path::PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
/// A store whose machines are Rust's, imported from `rows`.
fn owned(name: &str, rows: &[Image]) -> (Dir, Store, Fence<'static>) {
    let dir = std::env::temp_dir().join(format!("exec-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::open(&dir.join("core.sqlite")).unwrap();
    store.enroll_family(LEGACY).unwrap();
    store.pause(LEGACY).unwrap();
    let sum = store.import_machines(LEGACY, rows).unwrap();
    let rust = store.transfer(LEGACY, Executor::Rust, &sum, &sum).unwrap();
    store.resume(rust, &sum).unwrap();
    (Dir(dir), store, rust)
}
fn turn<'a>(fence: Fence<'a>, op: &'a str, target: &'a str, key: &'a str) -> Turn<'a> {
    Turn {
        fence,
        request: Request {
            principal: "admin",
            operation: op,
            target,
            key,
            intent: &[3; 32],
        },
        by: "admin",
        now: "2026-12-18T10:00:00Z",
    }
}
fn view(store: &Store, id: &str) -> View {
    View {
        row: store.machine(id).unwrap().map(|i| Row {
            approved: i["state"] == "approved",
            light: false,
            fingerprint: String::new(),
            public_key: i["public_key"].as_str().unwrap().into(),
            santree: false,
            providers: None,
            watch: false,
            agent_version: i
                .get("agent_version")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
        }),
        tunnel: true,
        ..View::default()
    }
}
fn decided(store: &Store, op: &str, input: Value, id: &str) -> Work {
    Work::Decision(plan(decode(op, &input).unwrap(), &view(store, id)).unwrap())
}

#[test]
fn a_revoke_asks_node_for_the_token_first_and_answers_while_the_controller_sleeps() -> Result<()> {
    let (_d, mut store, rust) = owned("revoke", &[image(A, "approved")]);
    let mut fx = Fake {
        asleep: true,
        ..Fake::default()
    };
    let work = decided(&store, "nodes.revoke_node", json!({"id": A}), A);
    let reply = run(
        &mut store,
        &turn(rust, "nodes.revoke_node", A, "k1"),
        work,
        &mut fx,
    )?;
    assert_eq!(reply, json!({"ok": true}));
    assert_eq!(
        fx.log,
        [
            format!("node DropToken {{ id: \"{A}\" }}"),
            "after".into(),
            "sync".into(),
            format!("node ReleaseTunnel {{ id: \"{A}\" }}"),
        ]
    );
    assert_eq!(store.machine(A)?.unwrap()["state"], "revoked");
    assert_eq!(store.machine_journal(0, 8)?.len(), 1);
    Ok(())
}

#[test]
fn the_old_worker_is_fenced_off_before_any_effect() -> Result<()> {
    let (_d, mut store, rust) = owned("fence", &[image(A, "approved")]);
    let mut fx = Fake::default();
    let work = decided(&store, "nodes.revoke_node", json!({"id": A}), A);
    assert!(run(
        &mut store,
        &turn(LEGACY, "nodes.revoke_node", A, "k1"),
        work,
        &mut fx
    )
    .is_err());
    // Handed back to Node: the Rust generation that owned it writes nothing.
    store.pause(rust)?;
    let sum = store.machines_handback(rust)?;
    let back = store.transfer(rust, Executor::Legacy, &sum, &sum)?;
    store.resume(back, &sum)?;
    let work = decided(&store, "nodes.revoke_node", json!({"id": A}), A);
    assert!(run(
        &mut store,
        &turn(rust, "nodes.revoke_node", A, "k2"),
        work,
        &mut fx
    )
    .is_err());
    assert!(fx.log.is_empty());
    assert_eq!(store.machine(A)?.unwrap()["state"], "approved");
    Ok(())
}

#[test]
fn a_lost_acknowledgement_is_never_sent_again() -> Result<()> {
    let (_d, mut store, rust) = owned("lost", &[image(A, "approved")]);
    let mut fx = Fake {
        lost: true,
        ..Fake::default()
    };
    let req = || {
        machines::Operation::decode(
            "machine.command",
            &json!({"id": A, "command": "claude_restart"}),
        )
        .unwrap()
        .plan(Some(&machines::Target {
            id: A,
            light: false,
        }))
        .unwrap()
    };
    let t = turn(rust, "machine.command", A, "k1");
    assert!(run(&mut store, &t, Work::Machine(req()), &mut fx).is_err());
    assert_eq!(store.uncertain(rust, 0)?.len(), 1);
    fx.lost = false;
    assert!(run(&mut store, &t, Work::Machine(req()), &mut fx).is_err());
    assert_eq!(fx.log, ["forward nodes.command"]);
    // The way back waits for it to be reconciled.
    store.pause(rust)?;
    let sum = store.machines_handback(rust)?;
    assert!(store.transfer(rust, Executor::Legacy, &sum, &sum).is_err());
    Ok(())
}

#[test]
fn one_policy_write_then_back_to_node_at_the_checkpoint() -> Result<()> {
    let postgres = vec![image(A, "approved"), image(B, "pending")];
    let (_d, mut store, rust) = owned("policy", &postgres);
    let mut fx = Fake::default();
    let input = json!({"id": A, "set": {"awakeHold": true}});
    let work = decided(&store, "machine.policy", input, A);
    let reply = run(
        &mut store,
        &turn(rust, "machine.policy", A, "k1"),
        work,
        &mut fx,
    )?;
    assert_eq!(reply, json!({"ok": true}));
    let a = store.machine(A)?.unwrap();
    assert_eq!(a["policy"], json!({"awakeHold": true}));
    assert_eq!(a["policy_changed_at"], "2026-12-18T10:00:00Z");
    // A machine the registry does not hold: Node's `{ ok: false }`.
    let work = Work::Decision(
        plan(
            decode(
                "machine.policy",
                &json!({"id": "1111111111111111", "set": {"awakeHold": true}}),
            )
            .map_err(anyhow::Error::msg)?,
            &View {
                row: view(&store, A).row,
                ..View::default()
            },
        )
        .map_err(anyhow::Error::msg)?,
    );
    let gone = run(
        &mut store,
        &turn(rust, "machine.policy", "1111111111111111", "k2"),
        work,
        &mut fx,
    )?;
    assert_eq!(gone, json!({"ok": false}));
    // The mirror applies the journal; then Node takes back at the checkpoint.
    let journal = store.machine_journal(0, 64)?;
    let mut copy = postgres.clone();
    for (_, id, i) in &journal {
        copy.retain(|r| r["id"] != json!(id));
        copy.extend(i.clone());
    }
    store.ack_mirror(1, journal.last().unwrap().0)?;
    store.pause(rust)?;
    let source = store.machines_handback(rust)?;
    assert_eq!(source, digest(&copy)?);
    store.transfer(rust, Executor::Legacy, &source, &digest(&copy)?)?;
    Ok(())
}

#[test]
fn an_approval_enrolls_the_pending_key_once() -> Result<()> {
    let (_d, mut store, rust) = owned("enroll", &[image(A, "approved")]);
    let pending: Map<String, Value> =
        json!({"public_key": "key-new", "hostname": "new", "os": "linux",
        "arch": "x86_64", "agent_version": "1", "mac": null, "lan_ip": null})
        .as_object()
        .unwrap()
        .clone();
    let mut fx = Fake {
        pending: Some(pending.clone()),
        ..Fake::default()
    };
    let work = decided(&store, "nodes.approve_node", json!({"id": B}), B);
    let reply = run(
        &mut store,
        &turn(rust, "nodes.approve_node", B, "k1"),
        work,
        &mut fx,
    )?;
    assert_eq!(reply, json!({"ok": true}));
    assert_eq!(store.machine(B)?.unwrap()["approved_by"], "admin");
    // A key that has a row already enrolls nothing.
    let mut taken = pending;
    taken.insert("public_key".into(), json!(format!("key-{A}")));
    fx.pending = Some(taken);
    let c = "1111111111111111";
    let work = decided(&store, "nodes.approve_node", json!({"id": c}), c);
    let reply = run(
        &mut store,
        &turn(rust, "nodes.approve_node", c, "k2"),
        work,
        &mut fx,
    )?;
    assert_eq!(reply, json!({"ok": false}));
    assert_eq!(store.machines()?.len(), 2);
    Ok(())
}

/// Evidence as Node's step door gives it: what was asked, and the answer.
struct Seen {
    asked: Vec<Value>,
    answer: Option<bool>,
}
impl Inspect for Seen {
    fn inspect(&mut self, body: &Value, _since: &str) -> Result<Option<bool>> {
        self.asked.push(body.clone());
        Ok(self.answer)
    }
}

/// An effect whose answer is lost: Node never says whether it ran.
struct Silent(Fake);
impl Effects for Silent {
    fn pending(&mut self, id: &str) -> Result<Option<Image>> {
        self.0.pending(id)
    }
    fn sync_desired(&mut self) -> Result<()> {
        self.0.sync_desired()
    }
    fn after_decision(&mut self) {
        self.0.after_decision()
    }
    fn request_gateway_sync(&mut self) {
        self.0.request_gateway_sync()
    }
    fn refresh_runner_pins(&mut self) {
        self.0.refresh_runner_pins()
    }
    fn forward(&mut self, method: &str, params: &Value) -> Result<Value> {
        self.0.forward(method, params)
    }
    fn answer(&mut self, step: &Step) -> Result<Value> {
        self.0.answer(step)
    }
    fn delegate(&mut self, step: &Step) -> Result<()> {
        self.0.log.push(format!("node {step:?}"));
        bail!("Node did not answer")
    }
}

#[test]
fn a_lost_step_waits_for_evidence_then_frees_the_handoff() -> Result<()> {
    let (_d, mut store, rust) = owned("doubt", &[image(A, "approved")]);
    let mut fx = Silent(Fake::default());
    let work = decided(&store, "nodes.revoke_node", json!({"id": A}), A);
    let t = turn(rust, "nodes.revoke_node", A, "k1");
    assert!(run(&mut store, &t, work, &mut fx).is_err());
    // Stopped at the token, before the registry write.
    assert_eq!(fx.0.log, [format!("node DropToken {{ id: \"{A}\" }}")]);
    assert_eq!(store.machine(A)?.unwrap()["state"], "approved");
    // No evidence yet: it waits, asked by the step's own body.
    let mut seen = Seen {
        asked: vec![],
        answer: None,
    };
    assert_eq!(reconcile(&mut store, rust, &mut seen)?, 0);
    assert_eq!(seen.asked, [json!({"step": "drop-token", "id": A})]);
    store.pause(rust)?;
    let sum = store.machines_handback(rust)?;
    assert!(store.transfer(rust, Executor::Legacy, &sum, &sum).is_err());
    // The token is gone: it took. Settled while paused, never sent again.
    seen.answer = Some(true);
    assert_eq!(reconcile(&mut store, rust, &mut seen)?, 1);
    assert_eq!(fx.0.log.len(), 1);
    assert!(store.uncertain(rust, 0)?.is_empty());
    assert_eq!(reconcile(&mut store, rust, &mut seen)?, 0);
    store.transfer(rust, Executor::Legacy, &sum, &sum)?;
    Ok(())
}

#[test]
fn a_forward_without_acknowledgement_settles_unknown_and_frees_the_handoff() -> Result<()> {
    let (_d, mut store, rust) = owned("forward", &[image(A, "approved")]);
    let mut fx = Fake {
        lost: true,
        ..Fake::default()
    };
    let req = machines::Operation::decode(
        "machine.command",
        &json!({"id": A, "command": "claude_restart"}),
    )
    .unwrap()
    .plan(Some(&machines::Target {
        id: A,
        light: false,
    }))
    .unwrap();
    let t = turn(rust, "machine.command", A, "k1");
    assert!(run(&mut store, &t, Work::Machine(req), &mut fx).is_err());
    assert_eq!(store.uncertain(rust, 0)?.len(), 1);
    // Nothing to inspect: no Node step is asked about.
    let mut seen = Seen {
        asked: vec![],
        answer: None,
    };
    assert_eq!(reconcile(&mut store, rust, &mut seen)?, 1);
    assert!(seen.asked.is_empty());
    assert!(store.uncertain(rust, 0)?.is_empty());
    // Neither applied nor cancelled: shown to the operator with what was asked.
    let unknown = store.unknown_runs(8)?;
    assert_eq!(unknown.len(), 1);
    assert_eq!(unknown[0].target, A);
    assert_eq!(
        unknown[0].step,
        json!({"step": "forward", "method": "nodes.command"})
    );
    assert_eq!(fx.log, ["forward nodes.command"]);
    store.pause(rust)?;
    let sum = store.machines_handback(rust)?;
    store.transfer(rust, Executor::Legacy, &sum, &sum)?;
    Ok(())
}

/// The machines' owner looks for runs in doubt every 2 s, on a connection of
/// its own: a run still waiting for its machine is not one.
#[test]
fn a_run_in_progress_is_not_in_doubt() -> Result<()> {
    let (dir, mut store, rust) = owned("progress", &[image(A, "approved")]);
    let mut second = Store::open(&dir.0.join("core.sqlite"))?;
    let mut fx = Fake {
        on_forward: Some(Box::new(move || {
            let mut seen = Seen {
                asked: vec![],
                answer: None,
            };
            assert_eq!(reconcile(&mut second, rust, &mut seen).unwrap(), 0);
        })),
        ..Fake::default()
    };
    let req = machines::Operation::decode(
        "machine.command",
        &json!({"id": A, "command": "claude_restart"}),
    )
    .unwrap()
    .plan(Some(&machines::Target {
        id: A,
        light: false,
    }))
    .unwrap();
    let t = turn(rust, "machine.command", A, "k1");
    run(&mut store, &t, Work::Machine(req), &mut fx)?;
    assert_eq!(fx.log, ["forward nodes.command"]);
    assert!(store.unknown_runs(8)?.is_empty());
    Ok(())
}

#[test]
fn a_crash_between_steps_settles_unknown_never_by_guess() -> Result<()> {
    let (_d, mut store, rust) = owned("crash", &[image(A, "approved")]);
    // Begun, then the process died: no step marked, nothing written.
    let t = turn(rust, "nodes.revoke_node", A, "k1");
    let Admission::New(run) = store.admit(rust, t.request, true)? else {
        panic!()
    };
    store.begin_effect(rust, run, t.request, true)?;
    let mut seen = Seen {
        asked: vec![],
        answer: Some(true),
    };
    assert_eq!(reconcile(&mut store, rust, &mut seen)?, 1);
    assert!(seen.asked.is_empty());
    let unknown = store.unknown_runs(8)?;
    assert_eq!(
        (unknown[0].run, unknown[0].step.clone()),
        (run, Value::Null)
    );
    assert_eq!(unknown[0].operation, "nodes.revoke_node");
    Ok(())
}

#[test]
fn enabling_runners_releases_the_target_before_the_pin_writer() -> Result<()> {
    let mut mac = image(A, "approved");
    mac.insert("os".into(), json!("macos"));
    mac.insert("arch".into(), json!("aarch64"));
    let (dir, mut store, rust) = owned("runner-policy", &[mac]);
    let mut second = Store::open(&dir.0.join("core.sqlite"))?;
    let mut fx = Fake {
        on_refresh: Some(Box::new(move || {
            let input = json!({"id": A, "pin": {
                "version": "v2.338.2",
                "url": "https://github.com/actions/runner/releases/download/v2.338.2/actions-runner-osx-arm64-2.338.2.tar.gz",
                "size": 45000000, "sha256": "a".repeat(64)
            }});
            let caller = door::Call {
                fence: rust,
                principal: "node",
                key: "release",
                now: "2026-12-18T10:00:01Z",
            };
            assert_eq!(
                door::write(&mut second, &caller, "runner_pin", &input).unwrap(),
                json!(true)
            );
        })),
        ..Fake::default()
    };
    let work = decided(
        &store,
        "machine.policy",
        json!({"id": A, "set": {"runners":true}}),
        A,
    );
    let t = turn(rust, "machine.policy", A, "policy");
    assert_eq!(run(&mut store, &t, work, &mut fx)?, json!({"ok":true}));
    assert_eq!(fx.log, ["pins", "after"]);
    let row = store.machine(A)?.unwrap();
    assert_eq!(row["policy"]["runners"], true);
    assert_eq!(row["policy"]["runnersPin"]["version"], "v2.338.2");
    assert_eq!(store.machine_journal(0, 8)?.len(), 2);
    assert!(store.uncertain(rust, 0)?.is_empty());
    Ok(())
}
