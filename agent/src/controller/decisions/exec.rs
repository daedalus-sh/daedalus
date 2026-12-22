//! 6.3.4: one decision run for real, Rust owning the family `machines`
//! (on every host since 6.3.6).
//!
//! The registry is the store's (daedalus_store::ownership::machines): the
//! only copy, every write journalled. Everything else
//! is an effect, behind `Effects`, run in the plan's order outside any
//! transaction: the controller's own API, the root verbs, the AoE names in
//! the store, the settings row through the machines role, and the token and
//! tunnel the enrollment cleanup owns (skipped here where it holds them).
//!
//! A run is admitted under the caller's request key and begun before its
//! first write or effect. An effect that fails without an answer leaves the
//! run uncertain, the step it was on written ahead (`mark`); `reconcile`
//! settles it from evidence (`Inspect`), never by sending it again, and a
//! retry with the same key is refused while it waits.
use super::{Plan, Reply, Step};
use crate::controller::{machines, providers};
use anyhow::{bail, ensure, Context, Result};
use daedalus_store::{
    ownership::{
        machines::{Doubt, Image, Settled, FAMILY},
        Admission, Executor, Fence, Request,
    },
    Store,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    sync::{Mutex, MutexGuard},
};

/// What the executor does outside the store.
pub trait Effects {
    /// The key the controller holds pending under `id` (`nodes.get`), as
    /// the columns of a new row: `public_key`, `hostname`, `os`, `arch`,
    /// `agent_version`, `mac`, `lan_ip`.
    fn pending(&mut self, id: &str) -> Result<Option<Image>>;
    /// The desired set from the registry, sent and answered now.
    fn sync_desired(&mut self) -> Result<()>;
    /// A decision's tail: the DHCP lines, then a desired sync and a gateway
    /// sync asked for, neither awaited.
    fn after_decision(&mut self);
    /// One gateway sync asked for, debounced.
    fn request_gateway_sync(&mut self);
    /// A machine just given runners holds no runner release yet.
    fn refresh_runner_pins(&mut self);
    /// A request to the controller's own API; its answer.
    fn forward(&mut self, method: &str, params: &Value) -> Result<Value>;
    /// The root helper's `session-host-restart`, or the gateway sync: its
    /// answer.
    fn answer(&mut self, step: &Step) -> Result<Value>;
    /// A step outside the registry: a setting, a token, a tunnel, a name.
    fn delegate(&mut self, step: &Step) -> Result<()>;
}

/// What is run: a decision of this module, a forwarded machine verb, or a
/// provider's change with the row's `policy.providers`.
pub enum Work {
    Decision(Plan),
    Machine(crate::api::wire::ApiRequest),
    Provider {
        machine: String,
        effect: providers::Effect,
        stored: Option<Value>,
    },
}

/// Who asks, and when: `by` is recorded with a write, `now` is the
/// controller's clock as Postgres reads a timestamp.
pub struct Turn<'a> {
    pub fence: Fence<'a>,
    pub request: Request<'a>,
    pub by: &'a str,
    pub now: &'a str,
}

fn text(image: &Image, k: &str) -> Option<String> {
    image.get(k).and_then(Value::as_str).map(str::to_owned)
}

/// A registry write's new image on `current`: None when it changes no row
/// (the row is gone, or the condition the SQL holds fails). The outer
/// Option of the image is the deletion.
fn image_of(
    step: &Step,
    current: Option<&Image>,
    all: &[Image],
    t: &Turn<'_>,
    effects: &mut dyn Effects,
) -> Result<Option<Option<Image>>> {
    let stamp = |i: &mut Image| {
        i.insert("policy_changed_by".into(), json!(t.by));
        i.insert("policy_changed_at".into(), json!(t.now));
    };
    Ok(match step {
        Step::SetApproved { .. } => current.cloned().map(|mut i| {
            i.insert("state".into(), json!("approved"));
            i.insert("approved_at".into(), json!(t.now));
            i.insert("approved_by".into(), json!(t.by));
            i.insert("revoked_at".into(), Value::Null);
            Some(i)
        }),
        Step::SetRevoked { .. } => current.cloned().map(|mut i| {
            i.insert("state".into(), json!("revoked"));
            i.insert("revoked_at".into(), json!(t.now));
            Some(i)
        }),
        Step::DeleteNode { .. } => current.map(|_| None),
        Step::Enroll { id } => {
            if current.is_some() {
                return Ok(None);
            }
            let Some(mut i) = effects.pending(id)? else {
                return Ok(None);
            };
            let key = text(&i, "public_key").context("a pending key without its key")?;
            // `onConflictDoNothing`: the key is unique too.
            if all
                .iter()
                .any(|r| text(r, "public_key").as_deref() == Some(&key))
            {
                return Ok(None);
            }
            i.insert("id".into(), json!(id));
            i.insert("state".into(), json!("approved"));
            for k in ["first_seen_at", "last_seen_at", "approved_at"] {
                i.insert(k.into(), json!(t.now));
            }
            i.insert("approved_by".into(), json!(t.by));
            i.insert("revoked_at".into(), Value::Null);
            i.insert("policy".into(), json!({}));
            for k in ["policy_changed_by", "policy_changed_at", "device"] {
                i.insert(k.into(), Value::Null);
            }
            Some(Some(i))
        }
        Step::WritePolicy { set, unset, .. } => current.cloned().map(|mut i| {
            // `(policy - unset…) || set`: a shallow merge.
            let mut p = i
                .get("policy")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            for k in unset {
                p.remove(k);
            }
            p.extend(set.clone());
            i.insert("policy".into(), Value::Object(p));
            stamp(&mut i);
            Some(i)
        }),
        Step::SantreeOn { public_key, .. } => current
            .filter(|i| {
                text(i, "state").as_deref() == Some("approved")
                    && text(i, "public_key").as_deref() == Some(public_key)
            })
            .cloned()
            .map(|mut i| {
                let mut p = i
                    .get("policy")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                p.insert("santree".into(), json!(true));
                i.insert("policy".into(), Value::Object(p));
                stamp(&mut i);
                Some(i)
            }),
        _ => bail!("{step:?} is not a registry write"),
    })
}

fn target(step: &Step) -> Option<&str> {
    match step {
        Step::SetApproved { id }
        | Step::SetRevoked { id }
        | Step::DeleteNode { id }
        | Step::Enroll { id }
        | Step::WritePolicy { id, .. }
        | Step::SantreeOn { id, .. } => Some(id),
        _ => None,
    }
}

/// Runs `work` and answers what Node answers.
pub fn run(
    store: &mut Store,
    t: &Turn<'_>,
    work: Work,
    effects: &mut dyn Effects,
) -> Result<Value> {
    ensure!(
        t.fence.family == FAMILY && t.fence.executor == Executor::Rust,
        "Rust does not own the machines"
    );
    let (steps, reply, if_gone) = match &work {
        Work::Decision(p) => (p.steps.clone(), Some(&p.reply), p.if_gone.clone()),
        Work::Machine(req) => (vec![machines::step(req)], None, None),
        Work::Provider {
            machine,
            effect,
            stored,
        } => (effect.steps(machine, stored.as_ref()), None, None),
    };
    // The release callback writes through the machine door on a second
    // connection. Settle the policy first so that writer can claim the
    // same target. Keep the desired-state notification after the pin.
    let refresh = matches!(
        steps.as_slice(),
        [
            Step::WritePolicy { .. },
            Step::RefreshRunnerPins,
            Step::AfterDecision
        ]
    );
    if !refresh && steps.iter().any(|s| matches!(s, Step::RefreshRunnerPins)) {
        bail!("unexpected runner release plan");
    }
    let run = match store.admit(t.fence, t.request, true)? {
        Admission::New(run) => run,
        Admission::Existing(_) => bail!("this request ran already; it is reconciled, not repeated"),
    };
    let _running = Running::start(store, run);
    store.begin_effect(t.fence, run, t.request, true)?;
    // Whether each write changed a row, and each effect's answer, by step.
    let mut changed = vec![false; steps.len()];
    let mut answers = vec![Value::Null; steps.len()];
    // Whether anything of the run has landed so far.
    let mut landed = false;
    let pending = if refresh { &steps[..1] } else { &steps[..] };
    for (i, step) in pending.iter().enumerate() {
        // Rust removes tokens in the registry transaction. The witnessed
        // cleanup worker owns the provider retry, including after a crash.
        #[cfg(target_os = "linux")]
        if matches!(step, Step::DropToken { .. } | Step::ReleaseTunnel { .. })
            && store.has_enrollment_witness()?
        {
            continue;
        }
        // Written ahead: a lost answer, or a crash, leaves the run naming
        // the step `reconcile` must find evidence for.
        let ahead = in_flight(step, t.by).or_else(|| forwarded(step));
        if let Some(body) = &ahead {
            store.mark(t.fence, run, Some(body), t.now, landed)?;
        }
        match one_step(store, t, run, step, effects) {
            Ok((c, answer)) => {
                changed[i] = c;
                answers[i] = answer;
                landed |= c || ahead.is_some();
                if ahead.is_some() {
                    store.mark(t.fence, run, None, t.now, landed)?;
                }
            }
            Err(e) if ahead.is_none() => {
                // Answered: a registry write is one transaction, a call to
                // the controller's own API returns. The step did not land.
                let known = if landed {
                    Settled::Applied
                } else {
                    Settled::Cancelled
                };
                store.settle(t.fence, run, known)?;
                return Err(e);
            }
            // No answer: the run stays in doubt, the step marked. A forward
            // the machine did not acknowledge has nothing to inspect:
            // `reconcile` settles it `unknown`, and it is never sent again.
            Err(e) => return Err(e),
        }
    }
    store.settle(t.fence, run, Settled::Applied)?;
    if refresh {
        effects.refresh_runner_pins();
        effects.after_decision();
    }
    #[cfg(target_os = "linux")]
    if steps
        .iter()
        .any(|step| matches!(step, Step::DeleteNode { .. } | Step::SetRevoked { .. }))
        && store.has_enrollment_witness()?
    {
        crate::controller::enrollment::cleanup::after_withdrawal()?;
    }
    let writes = steps
        .iter()
        .enumerate()
        .filter(|(_, s)| target(s).is_some());
    if let Some(gone) = if_gone {
        if writes.clone().any(|(i, _)| !changed[i]) {
            return Ok(gone);
        }
    }
    Ok(match (&work, reply) {
        (_, Some(Reply::Is(v))) => v.clone(),
        (_, Some(Reply::OkOf(i))) => json!({"ok": changed[*i]}),
        (_, Some(Reply::AnswerOf(i))) => answers[*i].clone(),
        (Work::Machine(req), None) => machines::answer(req, answers[0].clone()),
        (Work::Provider { effect, .. }, None) => match answers.last() {
            Some(a) if !a.is_null() => json!({"ok": true, "value": a["request"]}),
            _ => effect.reply(),
        },
        (Work::Decision(_), None) => unreachable!(),
    })
}

/// One step: whether it changed a registry row, and its answer.
fn one_step(
    store: &mut Store,
    t: &Turn<'_>,
    run: i64,
    step: &Step,
    effects: &mut dyn Effects,
) -> Result<(bool, Value)> {
    Ok(match step {
        Step::SetApproved { .. }
        | Step::SetRevoked { .. }
        | Step::DeleteNode { .. }
        | Step::Enroll { .. }
        | Step::WritePolicy { .. }
        | Step::SantreeOn { .. } => {
            let id = target(step).expect("a write names its machine");
            let all = store.machines()?;
            let current = all.iter().find(|r| text(r, "id").as_deref() == Some(id));
            match image_of(step, current, &all, t, effects)? {
                Some(image) => {
                    crate::controller::link::write_machines(
                        store,
                        t.fence,
                        run,
                        &[(id.to_owned(), image)],
                    )?;
                    (true, Value::Null)
                }
                None => (false, Value::Null),
            }
        }
        // Node logs a desired set the controller did not take and goes on:
        // the registry holds the policy, and the next set carries it.
        Step::SyncNow => {
            let _ = effects.sync_desired();
            (false, Value::Null)
        }
        Step::AfterDecision => {
            effects.after_decision();
            (false, Value::Null)
        }
        Step::RequestGatewaySync => {
            effects.request_gateway_sync();
            (false, Value::Null)
        }
        Step::RefreshRunnerPins => bail!("runner release before policy settlement"),
        Step::RestartSessionHost | Step::GatewaySync => (false, effects.answer(step)?),
        Step::Forward { method, params } => (false, effects.forward(method, params)?),
        Step::DropToken { .. }
        | Step::ReleaseTunnel { .. }
        | Step::WriteSetting { .. }
        | Step::TeachAoeName { .. } => {
            effects.delegate(step)?;
            (false, Value::Null)
        }
    })
}

/// The body of a step done outside the store, marked ahead of it: what a
/// lost answer is inspected by (service/web/machine_writes.rs `Evidence`). None for a registry write, a call into the controller's
/// own API (either answers), and the steps only asked for, never awaited.
pub fn in_flight(step: &Step, actor: &str) -> Option<Value> {
    Some(match step {
        Step::DropToken { id } => json!({"step": "drop-token", "id": id}),
        Step::ReleaseTunnel { id } => json!({"step": "release-tunnel", "id": id}),
        Step::WriteSetting { key, value } => {
            json!({"step": "write-setting", "key": key, "value": value})
        }
        Step::TeachAoeName { kind, id, name } => {
            json!({"step": "teach-aoe-name", "kind": kind, "id": id, "name": name})
        }
        Step::RestartSessionHost => json!({"step": "restart-session-host", "actor": actor}),
        Step::GatewaySync => json!({"step": "gateway-sync"}),
        _ => return None,
    })
}

/// The mark of a forward: what was asked of the machine, for the
/// operator, never inspected.
fn forwarded(step: &Step) -> Option<Value> {
    match step {
        Step::Forward { method, .. } => Some(json!({"step": "forward", "method": method})),
        _ => None,
    }
}

/// Where the evidence for a lost answer comes from.
pub trait Inspect {
    /// Whether the step `body` (`in_flight`'s), sent at `since`, took
    /// effect: Some(true) or Some(false) on evidence, None while there is
    /// none yet. Reads only; it never sends the step again.
    fn inspect(&mut self, body: &Value, since: &str) -> Result<Option<bool>>;
}

/// The runs this process is in the middle of, by store and run. Each is
/// `uncertain` in the store until it settles, exactly like one a crash left,
/// and only this tells the two apart.
static RUNNING: Mutex<BTreeSet<(String, i64)>> = Mutex::new(BTreeSet::new());

fn running() -> MutexGuard<'static, BTreeSet<(String, i64)>> {
    RUNNING.lock().unwrap_or_else(|p| p.into_inner())
}

/// One run in progress, from before its first effect until it returns: with
/// an answer lost, it is `reconcile`'s from then on.
struct Running((String, i64));

impl Running {
    fn start(store: &Store, run: i64) -> Self {
        let key = (store.path().unwrap_or_default().to_owned(), run);
        running().insert(key.clone());
        Self(key)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        running().remove(&self.0);
    }
}

/// The runs in doubt that nobody is running. The set stays locked over the
/// read, so a run that settles or begins meanwhile is never taken for one.
fn abandoned(store: &Store, f: Fence<'_>) -> Result<Vec<Doubt>> {
    let running = running();
    let path = store.path().unwrap_or_default();
    let mut doubts = store.doubts(f)?;
    doubts.retain(|d| !running.contains(&(path.to_owned(), d.run)));
    Ok(doubts)
}

/// One pass over the runs in doubt, settling each one evidence allows:
/// applied when something of it landed (the lost step, or one before it),
/// cancelled when nothing did. One with nothing to inspect (a forward the
/// machine never acknowledged, a crash between steps) is settled `unknown`
/// at once: it may or may not have run, the operator is shown it to
/// re-issue if needed (Settings › Machines), and the handoff is free. The
/// rest wait for the next pass; none is ever run again. Settled while
/// paused too: a handoff waits on this.
pub fn reconcile(store: &mut Store, f: Fence<'_>, inspect: &mut dyn Inspect) -> Result<usize> {
    let doubts = abandoned(store, f)?;
    let (found, mut settled) = (doubts.len(), 0);
    for d in doubts {
        let outcome = if d.step.is_null() || d.step["step"] == "forward" {
            Settled::Unknown
        } else {
            match inspect.inspect(&d.step, &d.since) {
                Ok(Some(took)) if d.landed || took => Settled::Applied,
                Ok(Some(_)) => Settled::Cancelled,
                Ok(None) => continue,
                Err(e) => {
                    tracing::warn!(run = d.run, error = %e, "a run in doubt could not be inspected");
                    continue;
                }
            }
        };
        store.settle(f, d.run, outcome)?;
        if outcome == Settled::Unknown {
            crate::service::faults::run_unknown();
            tracing::warn!(run = d.run, step = %d.step, "a run in doubt may or may not have run: shown to the operator, never sent again");
        } else {
            tracing::info!(run = d.run, ?outcome, "a run in doubt settled on evidence");
        }
        settled += 1;
    }
    crate::service::faults::runs_waiting(found - settled);
    Ok(settled)
}

pub mod door;
pub mod gateway;
pub mod mirror;
pub mod routes;
#[cfg(test)]
mod tests;
