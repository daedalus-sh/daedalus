//! 6.3.4, dormant: one decision run for real once Rust owns the family
//! `machines`. Nothing calls it while `fleet.daedalus.machinesOwner` is
//! `node` (the default).
//!
//! The registry is the store's (daedalus_store::ownership::machines): the
//! authority, its writes journalled for the Postgres copy. Everything else
//! is an effect, behind `Effects`, run in the plan's order outside any
//! transaction: the controller's own API, the root verbs, and the steps on
//! tables Node keeps until their own wave (`node_tokens` and `node_tunnels`
//! until 6.4.3, the settings row, the AoE names), which it asks Node to do.
//!
//! A run is admitted under the caller's request key and begun before its
//! first write or effect. An effect that fails without an answer leaves the
//! run uncertain: it is reconciled from what the machine reports, never sent
//! again (a retry with the same key is refused while it is).
use super::{Plan, Reply, Step};
use crate::controller::{machines, providers};
use anyhow::{bail, ensure, Context, Result};
use daedalus_store::{
    ownership::{
        machines::{Image, FAMILY},
        Admission, Executor, Fence, Observation, Request,
    },
    Store,
};
use serde_json::{json, Value};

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
    /// A step on a table Node keeps, done by Node.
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
    let run = match store.admit(t.fence, t.request, true)? {
        Admission::New(run) => run,
        Admission::Existing(_) => bail!("this request ran already; it is reconciled, not repeated"),
    };
    store.begin_effect(t.fence, run, t.request, true)?;
    // Whether each write changed a row, and each effect's answer, by step.
    let mut changed = vec![false; steps.len()];
    let mut answers = vec![Value::Null; steps.len()];
    for (i, step) in steps.iter().enumerate() {
        match step {
            Step::SetApproved { .. }
            | Step::SetRevoked { .. }
            | Step::DeleteNode { .. }
            | Step::Enroll { .. }
            | Step::WritePolicy { .. }
            | Step::SantreeOn { .. } => {
                let id = target(step).expect("a write names its machine");
                let all = store.machines()?;
                let current = all.iter().find(|r| text(r, "id").as_deref() == Some(id));
                if let Some(image) = image_of(step, current, &all, t, effects)? {
                    store.write_machines(t.fence, run, &[(id.to_owned(), image)])?;
                    changed[i] = true;
                }
            }
            // Node logs a desired set the controller did not take and goes on:
            // the registry holds the policy, and the next set carries it.
            Step::SyncNow => {
                let _ = effects.sync_desired();
            }
            Step::AfterDecision => effects.after_decision(),
            Step::RequestGatewaySync => effects.request_gateway_sync(),
            Step::RefreshRunnerPins => effects.refresh_runner_pins(),
            Step::RestartSessionHost | Step::GatewaySync => answers[i] = effects.answer(step)?,
            Step::Forward { method, params } => answers[i] = effects.forward(method, params)?,
            Step::DropToken { .. }
            | Step::ReleaseTunnel { .. }
            | Step::WriteSetting { .. }
            | Step::TeachAoeName { .. } => effects.delegate(step)?,
        }
    }
    store.observe(t.fence, run, Observation::Applied)?;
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

pub mod mirror;
pub mod routes;
#[cfg(test)]
mod tests;
