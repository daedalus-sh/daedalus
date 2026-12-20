//! `updates.*` (wave 6.7.3): the update queue, the update runs and the
//! update lists in the controller's store (store crate `ownership::updates`
//! has the protocol, the states and the tests of late workers and fresh
//! artifacts).
//!
//! The family moves with the shared handoff, step by step through
//! `updates.handoff`, each step safe to repeat. Once the controller owns
//! it, every update the app starts through `root.run` (the four update
//! verbs) is admitted and begun here before the helper is asked, and
//! settled from the verb's status file when the helper answers: the store
//! is the one scheduler, the app's verbs its executor until 6.7.4. An
//! answer that never came leaves the run uncertain. The queue runs through
//! `updates.queue.run`, which claims the batch the store holds.
//!
//! An explained difference from Node: Node empties the queue when the host
//! takes the run (the MCP door) or when it ends `done` (the panel), and so
//! loses the batch with a run that never reports. The store keeps the batch
//! claimed by its run and removes exactly those items only when the run
//! lands (`done`, phase `complete` or `no-change`); a run that does not land
//! releases them, and a lost run is reconciled from its status file, so the
//! queue never forgets what was asked. Items added while the run is under
//! way stay queued.
//!
//! Like `site.draft.*`, the store file is `DAEDALUS_CONTROLLER_STORE`,
//! opened for each call; nothing here logs a queue or a list.
use super::*;
use daedalus_store::ownership::updates::{self, Item, Kind, Owner, QueueWrite, State};
use daedalus_store::ownership::{Admission, Executor, Fence, Observation};
use daedalus_store::Store;
use serde_json::Value;

/// The recovery epoch a family is enrolled with on this box.
const EPOCH: &str = "updates-1";

/// This controller's life: a run begun under another one is uncertain.
fn session() -> &'static str {
    static SESSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SESSION.get_or_init(crate::util::mint_id)
}

#[cfg(test)]
thread_local! {
    /// The store a test names for its own thread: the process's env is
    /// draft.rs's test's.
    static TEST_STORE: std::cell::RefCell<Option<std::ffi::OsString>> = const { std::cell::RefCell::new(None) };
}

fn store_file() -> Option<std::ffi::OsString> {
    #[cfg(test)]
    if let Some(f) = TEST_STORE.with(|s| s.borrow().clone()) {
        return Some(f);
    }
    std::env::var_os("DAEDALUS_CONTROLLER_STORE")
}

fn open() -> Result<Store, ApiError> {
    let file = store_file().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "the controller is not told where its store is",
        )
    })?;
    let path = std::path::Path::new(&file);
    if store_required() && !path.is_file() {
        return Err(ApiError::new(
            ErrorCode::Unavailable,
            "missing controller store",
        ));
    }
    Store::open(path).map_err(|_| {
        ApiError::new(
            ErrorCode::Unavailable,
            "the controller's store cannot be opened; the queue is never taken for empty",
        )
    })
}

/// A store refusal as an answer; its text holds no queue or list.
fn refused(e: anyhow::Error) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, format!("`updates`: {e}"))
}

fn hex(d: &[u8; 32]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn owner_of(o: Option<&Owner>) -> wire::UpdatesOwner {
    match o.map(|o| o.executor) {
        None => wire::UpdatesOwner::None,
        Some(Executor::Legacy) => wire::UpdatesOwner::Legacy,
        Some(Executor::Rust) => wire::UpdatesOwner::Rust,
    }
}

/// The running Rust owner, or why there is none to act.
fn rust(store: &Store) -> Result<Option<Owner>, ApiError> {
    Ok(store
        .updates_owner()
        .map_err(refused)?
        .filter(|o| o.executor == Executor::Rust && !o.paused))
}

/// The digest `read` reports for a queue, as hex.
pub(super) fn sha256_of(queue: &[Item]) -> String {
    hex(&updates::digest(queue))
}

fn queue_text(queue: &[Item]) -> Result<String, ApiError> {
    serde_json::to_string(queue).map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

pub(super) fn read() -> Result<wire::UpdatesQueue, ApiError> {
    let store = open()?;
    let owner = store.updates_owner().map_err(refused)?;
    let held = if store.updates_installed().map_err(refused)? {
        Some(store.update_queue().map_err(refused)?)
    } else {
        None
    };
    Ok(wire::UpdatesQueue {
        owner: owner_of(owner.as_ref()),
        paused: owner.as_ref().is_some_and(|o| o.paused),
        generation: owner.as_ref().map_or(0, |o| o.generation),
        revision: held.as_ref().map(|(r, _)| *r),
        sha256: held.as_ref().map(|(_, q)| sha256_of(q)),
        queue: held.map(|(_, q)| queue_text(&q)).transpose()?,
    })
}

pub(super) fn write(p: wire::UpdatesQueueWrite) -> Result<wire::UpdatesQueueWritten, ApiError> {
    use wire::UpdatesQueueOutcome as O;
    let queue = updates::parse_queue(p.queue.as_bytes()).map_err(refused)?;
    let mut store = open()?;
    let Some(owner) = rust(&store)? else {
        let revision = if store.updates_installed().map_err(refused)? {
            Some(store.update_queue().map_err(refused)?.0)
        } else {
            None
        };
        return Ok(wire::UpdatesQueueWritten {
            outcome: O::NotOwner,
            revision,
        });
    };
    let (outcome, revision) = match store
        .write_update_queue(owner.fence(), p.expected, &queue, &p.actor)
        .map_err(refused)?
    {
        QueueWrite::Written { revision } => (O::Written, revision),
        QueueWrite::Conflict { revision } => (O::Conflict, revision),
    };
    Ok(wire::UpdatesQueueWritten {
        outcome,
        revision: Some(revision),
    })
}

pub(super) fn handoff(p: wire::UpdatesHandoff) -> Result<wire::UpdatesHandedOff, ApiError> {
    use wire::UpdatesStep as S;
    let bad = |m: &str| ApiError::new(ErrorCode::BadRequest, format!("`updates.handoff`: {m}"));
    let mut store = open()?;
    let owner = store.updates_owner().map_err(refused)?;
    // The paused owner a step acts under: the generation the caller named.
    let paused = |want: Executor| -> Result<Owner, ApiError> {
        let o = owner
            .clone()
            .filter(|o| o.executor == want && o.paused)
            .ok_or_else(|| bad("the family is not paused for this step"))?;
        if p.generation != Some(o.generation) {
            return Err(bad("stale generation"));
        }
        Ok(o)
    };
    let their_queue = || -> Result<Vec<Item>, ApiError> {
        let text = p
            .queue
            .as_deref()
            .ok_or_else(|| bad("this step takes the app's queue"))?;
        updates::parse_queue(text.as_bytes()).map_err(refused)
    };
    let mut handed: (Option<String>, Option<String>) = (None, None);
    match p.step {
        S::BeginStore => match &owner {
            None => {
                let f = Fence {
                    family: updates::FAMILY,
                    epoch: EPOCH,
                    executor: Executor::Legacy,
                    generation: 1,
                };
                store.enroll_family(f).map_err(refused)?;
                store.pause(f).map_err(refused)?;
            }
            Some(o) if o.executor == Executor::Legacy && !o.paused => {
                store.pause(o.fence()).map_err(refused)?;
            }
            Some(_) => (),
        },
        S::Import => {
            let o = paused(Executor::Legacy)?;
            let actor = p
                .actor
                .as_deref()
                .ok_or_else(|| bad("an import takes an actor"))?;
            let sum = store
                .import_updates(o.fence(), &their_queue()?, actor)
                .map_err(refused)?;
            handed.1 = Some(hex(&sum));
        }
        S::Transfer => match &owner {
            // A crash after the transfer, before the resume: finish it.
            Some(o) if o.executor == Executor::Rust && o.paused => {
                let sum = store.updates_checkpoint(o.fence()).map_err(refused)?;
                store.resume(o.fence(), &sum).map_err(refused)?;
            }
            Some(o) if o.executor == Executor::Rust => (),
            _ => {
                let o = paused(Executor::Legacy)?;
                let source = store.updates_checkpoint(o.fence()).map_err(refused)?;
                let replica = updates::digest(&their_queue()?);
                let next = store
                    .transfer(o.fence(), Executor::Rust, &source, &replica)
                    .map_err(refused)?;
                store.resume(next, &source).map_err(refused)?;
            }
        },
        S::BeginLegacy => {
            if let Some(o) = owner
                .as_ref()
                .filter(|o| o.executor == Executor::Rust && !o.paused)
            {
                store.pause(o.fence()).map_err(refused)?;
            }
        }
        S::Handback => {
            let o = paused(Executor::Rust)?;
            let queue = store.updates_handback(o.fence()).map_err(refused)?;
            handed = (
                Some(queue_text(&queue)?),
                Some(hex(&updates::digest(&queue))),
            );
        }
        S::Release => match &owner {
            Some(o) if o.executor == Executor::Legacy && o.paused => {
                let sum = store.updates_checkpoint(o.fence()).map_err(refused)?;
                store.resume(o.fence(), &sum).map_err(refused)?;
            }
            Some(o) if o.executor == Executor::Legacy => (),
            _ => {
                let o = paused(Executor::Rust)?;
                let source = store.updates_checkpoint(o.fence()).map_err(refused)?;
                let replica = updates::digest(&their_queue()?);
                let next = store
                    .transfer(o.fence(), Executor::Legacy, &source, &replica)
                    .map_err(refused)?;
                store.resume(next, &source).map_err(refused)?;
            }
        },
    }
    let now = store.updates_owner().map_err(refused)?;
    Ok(wire::UpdatesHandedOff {
        owner: owner_of(now.as_ref()),
        paused: now.as_ref().is_some_and(|o| o.paused),
        generation: now.as_ref().map_or(0, |o| o.generation),
        queue: handed.0,
        sha256: handed.1,
    })
}

pub(super) fn runs(p: wire::UpdatesRunsQuery) -> Result<wire::UpdatesRunList, ApiError> {
    let store = open()?;
    if !store.updates_installed().map_err(refused)? {
        return Ok(wire::UpdatesRunList { runs: Vec::new() });
    }
    let text = |v: &Value| v.to_string();
    let runs = store
        .update_runs(session(), p.after.unwrap_or(0), 64)
        .map_err(refused)?
        .into_iter()
        .map(|r| wire::UpdatesRun {
            id: r.id,
            generation: r.generation,
            kind: r.kind.name().into(),
            operation: r.operation,
            principal: r.principal,
            state: match r.state {
                State::Pending => wire::UpdatesRunState::Pending,
                State::Running => wire::UpdatesRunState::Running,
                State::Uncertain => wire::UpdatesRunState::Uncertain,
                State::Applied => wire::UpdatesRunState::Applied,
                State::Cancelled => wire::UpdatesRunState::Cancelled,
            },
            phase: r.phase,
            request: text(&r.request),
            claim: r
                .claim
                .map(|c| serde_json::to_string(&c).unwrap_or_default()),
            outcome: r.outcome.as_ref().map(text),
        })
        .collect();
    Ok(wire::UpdatesRunList { runs })
}

pub(super) fn list_read(p: wire::UpdatesListName) -> Result<wire::UpdatesList, ApiError> {
    let store = open()?;
    if !store.updates_installed().map_err(refused)? {
        return Ok(wire::UpdatesList {
            body: None,
            checked_at: None,
        });
    }
    let kept = store.update_list(&p.name).map_err(refused)?;
    Ok(wire::UpdatesList {
        body: kept.as_ref().map(|(b, _)| b.to_string()),
        checked_at: kept.map(|(_, t)| t),
    })
}

pub(super) fn list_write(p: wire::UpdatesListWrite) -> Result<wire::UpdatesListWritten, ApiError> {
    let body: Value = serde_json::from_str(&p.body)
        .map_err(|_| ApiError::new(ErrorCode::BadRequest, "`updates.list.write`: not JSON"))?;
    let mut store = open()?;
    let Some(owner) = rust(&store)? else {
        return Ok(wire::UpdatesListWritten { kept: false });
    };
    store
        .write_update_list(owner.fence(), &p.name, &body, p.checked_at)
        .map_err(refused)?;
    Ok(wire::UpdatesListWritten { kept: true })
}

/// The update verb a root run is, if it is one.
pub(super) fn kind_of(verb: &str) -> Option<Kind> {
    Some(match verb {
        "image-update" => Kind::Image,
        "version-update" => Kind::Version,
        "engine-update" => Kind::Engine,
        "claude-code-update" => Kind::ClaudeCode,
        _ => return None,
    })
}

/// A run admitted in the store before the helper is asked: its id, or
/// none while the app still owns the family (it schedules then).
pub(super) struct Admitted {
    pub id: i64,
    pub claim: Option<Vec<Item>>,
}

fn store_required() -> bool {
    std::env::var_os("DAEDALUS_UPDATES_REQUIRE_STORE").is_some()
}

// While switching in either direction, no caller may fall through to
// an untracked root verb. Before initial import only settings mode can run.
fn admission_owner(owner: Option<Owner>, required: bool) -> Result<Option<Owner>, ApiError> {
    match owner {
        Some(o) if o.paused => Err(ApiError::new(
            ErrorCode::Unavailable,
            "the update family is moving between the app and the controller; try again in a moment",
        )),
        Some(o) if o.executor == Executor::Rust => Ok(Some(o)),
        _ if required => Err(ApiError::new(
            ErrorCode::Unavailable,
            "waiting for update queue transfer",
        )),
        _ => Ok(None),
    }
}

/// Admit one update verb's run. `claims`: the run is the queue's batch.
/// Refused while the family is moving, or when its kind is held.
pub(super) fn admit(
    verb: &str,
    key: &str,
    payload: Option<&str>,
    claims: bool,
) -> Result<Option<Admitted>, ApiError> {
    let kind = kind_of(verb).ok_or_else(|| ApiError::new(ErrorCode::Internal, "not an update"))?;
    let mut store = open()?;
    let owner = store.updates_owner().map_err(refused)?;
    let Some(owner) = admission_owner(owner, store_required())? else {
        return Ok(None);
    };
    let request: Value = match payload {
        None => Value::Object(Default::default()),
        Some(p) => serde_json::from_str(p)
            .map_err(|_| ApiError::new(ErrorCode::BadRequest, "an update's payload is JSON"))?,
    };
    let principal = request
        .get("actor")
        .and_then(Value::as_str)
        .filter(|a| !a.is_empty())
        .unwrap_or("app")
        .to_owned();
    let (admission, claim) = store
        .admit_update(
            owner.fence(),
            &principal,
            key,
            verb,
            kind,
            &request,
            claims,
            true,
        )
        .map_err(|e| ApiError::new(ErrorCode::Unavailable, format!("`{verb}`: {e}")))?;
    let id = match admission {
        Admission::New(id) | Admission::Existing(id) => id,
    };
    Ok(Some(Admitted { id, claim }))
}

/// The run reached its effect boundary: the helper is asked now, by run
/// `unit`, in this controller's life.
pub(super) fn begin(id: i64, unit: &str) -> Result<(), ApiError> {
    let mut store = open()?;
    let owner = rust(&store)?.ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "the update family moved before the run began",
        )
    })?;
    store
        .begin_update(owner.fence(), id, session(), unit, true)
        .map_err(refused)
}

/// A claimed batch that may not run (a ceremony not typed): released
/// before any effect.
pub(super) fn cancel(id: i64) {
    let release = || -> anyhow::Result<()> {
        let mut store = open().map_err(|e| anyhow::anyhow!(e.msg))?;
        let o = store
            .updates_owner()?
            .ok_or_else(|| anyhow::anyhow!("no owner"))?;
        store.cancel_pending(o.fence(), id, true)
    };
    if let Err(e) = release() {
        tracing::warn!(run = id, error = %e, "updates: a refused claim stays pending until the next pause");
    }
}

/// The status file the verb left, read when the helper answered.
fn status(verbs_dir: &std::path::Path, verb: &str) -> Option<Value> {
    let text = std::fs::read_to_string(verbs_dir.join(format!("{verb}-status.json"))).ok()?;
    serde_json::from_str(&text).ok()
}

/// How the helper's answer and the verb's status file settle the run. A
/// run the status does not name as this run, a death the reaper recorded,
/// or no answer at all: uncertain, for a reconcile from the box.
fn verdict(
    run: &str,
    answered: bool,
    status: Option<&Value>,
) -> Option<(Observation, bool, Value)> {
    if !answered {
        return None;
    }
    let s = status?;
    if s.get("id").and_then(Value::as_str) != Some(run) {
        return None;
    }
    let field = |k: &str| s.get(k).and_then(Value::as_str).unwrap_or("");
    // A failed callback can describe an effect already applied. An
    // unresolved rollback or push must keep its claim across restart.
    if s.get("uncertain")
        .is_some_and(|v| v.as_bool() != Some(false))
        || field("error").starts_with("Update interrupted or recovery incomplete")
    {
        return None;
    }
    match field("state") {
        "done" if matches!(field("phase"), "complete" | "no-change" | "reboot-required") => Some((
            Observation::Applied,
            matches!(field("phase"), "complete" | "no-change"),
            s.clone(),
        )),
        "failed"
            if !field("error").trim().is_empty()
                && !field("error").starts_with("the host agent died") =>
        {
            Some((Observation::NotApplied, false, s.clone()))
        }
        _ => None,
    }
}

/// Settle a begun run when the helper's relay ended. Under the generation
/// it was begun with: a run whose family moved on is refused here (a late
/// worker), and the next owner reconciles it.
pub(super) fn settle(
    id: i64,
    run: &str,
    verb: &str,
    verbs_dir: &std::path::Path,
    answer: Option<wire::Outcome>,
) {
    let settle = || -> anyhow::Result<()> {
        let mut store = open().map_err(|e| anyhow::anyhow!(e.msg))?;
        let (generation, _) = store
            .update_run_of(id)?
            .ok_or_else(|| anyhow::anyhow!("no such run"))?;
        let owner = store
            .updates_owner()?
            .ok_or_else(|| anyhow::anyhow!("no owner"))?;
        let fence = Fence {
            family: updates::FAMILY,
            epoch: &owner.epoch,
            executor: Executor::Rust,
            generation,
        };
        // The helper declined before the unit ran: nothing touched the box.
        let verdict = if answer == Some(wire::Outcome::Refused) {
            Some((
                Observation::NotApplied,
                false,
                serde_json::json!({ "state": "refused" }),
            ))
        } else {
            verdict(run, answer.is_some(), status(verbs_dir, verb).as_ref())
        };
        match verdict {
            Some((observed, landed, outcome)) => {
                store.finish_update(fence, id, run, observed, &outcome, landed, "controller")
            }
            None => store.lose_update(fence, id),
        }
    };
    if let Err(e) = settle() {
        tracing::warn!(run = %run, id, error = %e, "updates: the run stays as it was");
    }
}

/// The runs nobody can vouch for (the controller that began them is gone,
/// or the helper's answer never came), settled from the status file their
/// verb left when it names that run and says how it ended. Never by running
/// anything again: a status that names another run, or none, leaves the run
/// uncertain and its kind held.
/// The family on a host where it is still the app's, or no one's: the
/// controller takes it with an empty queue. Since 6.7.7 the app holds no
/// queue and runs no handoff (`begin_store`, `import`, `transfer` were its
/// steps), so on a fresh host nothing else would. Refused while a run is
/// outstanding: the next pass tries again.
fn take_unowned(store: &mut Store) -> anyhow::Result<()> {
    let fence = match store.updates_owner()? {
        Some(o) if o.executor == Executor::Rust => return Ok(()),
        Some(o) => {
            if !o.paused {
                store.pause(o.fence())?;
            }
            return take(store, o.fence());
        }
        None => Fence {
            family: updates::FAMILY,
            epoch: EPOCH,
            executor: Executor::Legacy,
            generation: 1,
        },
    };
    store.enroll_family(fence)?;
    store.pause(fence)?;
    take(store, fence)
}
fn take(store: &mut Store, paused: Fence) -> anyhow::Result<()> {
    let sum = store.import_updates(paused, &[], "controller")?;
    let next = store.transfer(paused, Executor::Rust, &sum, &sum)?;
    store.resume(next, &sum)?;
    tracing::info!("updates: the controller took the update family");
    Ok(())
}

fn reconcile_once(verbs_dir: &std::path::Path) -> anyhow::Result<bool> {
    let mut store = open().map_err(|e| anyhow::anyhow!(e.msg))?;
    if store_required() {
        take_unowned(&mut store)?;
    }
    if !store.updates_installed()? {
        return Ok(false);
    }
    let Some(owner) = store
        .updates_owner()?
        .filter(|o| o.executor == Executor::Rust && o.epoch == EPOCH)
    else {
        return Ok(false);
    };
    // Inspect only outstanding attempts, including the paused owner's
    // drain. Do not reread the entire update history on each retry.
    let mut after = 0;
    let mut waiting = false;
    loop {
        let page = store.uncertain(owner.fence(), after)?;
        let Some(last) = page.last() else {
            return Ok(waiting);
        };
        after = last.0;
        for (id, operation, _) in page {
            let Some(r) = store.update_runs(session(), id - 1, 1)?.pop() else {
                continue;
            };
            // A relay in this process still owns its answer. Step-driven
            // runs have their own journal and never use a verb status.
            if r.id != id
                || r.generation != owner.generation
                || r.state != State::Uncertain
                || r.driven
                || r.operation != operation
                || kind_of(&operation) != Some(r.kind)
            {
                continue;
            }
            let Some(unit) = r.unit.as_deref() else {
                continue;
            };
            let Some((observed, landed, outcome)) =
                verdict(unit, true, status(verbs_dir, &operation).as_ref())
            else {
                waiting = true;
                continue;
            };
            store.reconcile_update(owner.fence(), id, observed, &outcome, landed, "controller")?;
            tracing::info!(run=%unit,id,"updates: a lost run settled from its status");
        }
    }
}

pub(super) fn reconcile(verbs_dir: &std::path::Path) {
    if let Err(e) = reconcile_once(verbs_dir) {
        tracing::warn!(error=%e,"updates: the lost runs stay uncertain");
    }
}

/// A replacement controller can start before the switching unit has
/// finished. Retry observation only, without holding the store open
/// between attempts. Stop when drained, ownership moves or service stops.
pub(crate) fn recover(verbs_dir: &std::path::Path, mut stopped: impl FnMut(Duration) -> bool) {
    let mut delay = Duration::from_secs(1);
    let mut warned = false;
    loop {
        match reconcile_once(verbs_dir) {
            Ok(false) => return,
            Ok(true) => warned = false,
            Err(_) => {
                if !warned {
                    tracing::warn!("updates: recovery unavailable, retrying");
                }
                warned = true;
            }
        }
        if stopped(delay) {
            return;
        }
        delay = (delay * 2).min(Duration::from_secs(15));
    }
}

/// The payload `image-update` takes for a claimed batch, and the
/// ceremony a member did not type, if one did not.
pub(super) fn batch_payload(claim: &[Item], actor: &str) -> Result<String, String> {
    for q in claim {
        if let Some(c) = &q.ceremony {
            if q.typed.trim() != q.container {
                return Err(format!(
                    "Updating {} {c}. Pass confirm: \"{}\" to proceed.",
                    q.container, q.container
                ));
            }
        }
    }
    let targets: Vec<Value> = claim
        .iter()
        .map(|q| {
            let mut t = serde_json::Map::new();
            t.insert("container".into(), Value::from(q.container.clone()));
            if let Some(to) = &q.to_tag {
                t.insert("toTag".into(), Value::from(to.clone()));
            }
            Value::Object(t)
        })
        .collect();
    Ok(serde_json::json!({ "targets": targets, "actor": actor }).to_string())
}

#[cfg(test)]
mod recovery_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn step(
        step: wire::UpdatesStep,
        generation: Option<i64>,
        queue: Option<&str>,
    ) -> Result<wire::UpdatesHandedOff, ApiError> {
        handoff(wire::UpdatesHandoff {
            step,
            generation,
            queue: queue.map(String::from),
            actor: Some("op".into()),
        })
    }

    /// The store is this thread's alone (`TEST_STORE`).
    #[test]
    fn the_handoff_a_run_and_the_way_back_through_the_methods() {
        use wire::UpdatesStep as S;
        let dir = std::env::temp_dir().join(format!("api-updates-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        TEST_STORE.with(|s| *s.borrow_mut() = Some(dir.join("core.sqlite").into()));
        assert_eq!(read().unwrap().owner, wire::UpdatesOwner::None);
        // The app owns it: the root door admits nothing, writes are refused.
        assert!(admit("image-update", "k0", None, false).unwrap().is_none());
        let q1 = r#"[{"container":"grafana","toTag":"12.1","tag":"12.0","lockstep":[],"ceremony":null,"typed":""}]"#;
        let begun = step(S::BeginStore, None, None).unwrap();
        assert_eq!(
            (begun.owner, begun.paused),
            (wire::UpdatesOwner::Legacy, true)
        );
        assert!(admission_owner(None, true).is_err());
        assert!(admit("image-update", "paused", None, false).is_err());
        // A repeated begin is the same pause.
        assert_eq!(step(S::BeginStore, None, None).unwrap(), begun);
        let g = Some(begun.generation);
        assert!(step(S::Import, Some(9), Some(q1)).is_err());
        step(S::Import, g, Some(q1)).unwrap();
        // The app's copy changed after the import: the transfer is refused.
        assert!(step(S::Transfer, g, Some("[]")).is_err());
        let moved = step(S::Transfer, g, Some(q1)).unwrap();
        assert_eq!(
            (moved.owner, moved.paused),
            (wire::UpdatesOwner::Rust, false)
        );
        assert_eq!(step(S::Transfer, g, Some(q1)).unwrap(), moved);
        let now = read().unwrap();
        assert_eq!(now.queue.as_deref(), Some(q1));
        // A write at a stale revision conflicts.
        let w = write(wire::UpdatesQueueWrite {
            expected: now.revision.unwrap() - 1,
            queue: "[]".into(),
            actor: "op".into(),
        })
        .unwrap();
        assert_eq!(w.outcome, wire::UpdatesQueueOutcome::Conflict);
        // The queue as one run: admitted with its batch, begun, its answer
        // lost: uncertain, and the way back waits for it.
        let a = admit("image-update", "k1", None, true).unwrap().unwrap();
        assert_eq!(a.claim.as_ref().map(Vec::len), Some(1));
        assert!(admit("image-update", "k2", None, false).is_err());
        begin(a.id, "00112233445566ff").unwrap();
        let runs = runs(wire::UpdatesRunsQuery { after: None }).unwrap().runs;
        assert_eq!(runs[0].state, wire::UpdatesRunState::Running);
        settle(a.id, "00112233445566ff", "image-update", &dir, None);
        let runs = super::runs(wire::UpdatesRunsQuery { after: None })
            .unwrap()
            .runs;
        assert_eq!(runs[0].state, wire::UpdatesRunState::Uncertain);
        let back = step(S::BeginLegacy, None, None).unwrap();
        assert!(back.paused);
        assert!(step(S::Handback, Some(back.generation), None).is_err());
        // A status that names another run settles nothing.
        std::fs::write(
            dir.join("image-update-status.json"),
            r#"{"id":"ffeeddccbbaa0099","state":"done","phase":"complete"}"#,
        )
        .unwrap();
        reconcile(&dir);
        assert!(step(S::Handback, Some(back.generation), None).is_err());
        // Reconciled from the box: the status file says this run landed,
        // and the landed batch leaves the queue.
        std::fs::write(
            dir.join("image-update-status.json"),
            r#"{"id":"00112233445566ff","state":"done","phase":"complete"}"#,
        )
        .unwrap();
        reconcile(&dir);
        let runs = super::runs(wire::UpdatesRunsQuery { after: None })
            .unwrap()
            .runs;
        assert_eq!(runs[0].state, wire::UpdatesRunState::Applied);
        let handed = step(S::Handback, Some(back.generation), None).unwrap();
        assert_eq!(handed.queue.as_deref(), Some("[]"));
        assert!(step(S::Release, Some(back.generation), Some(q1)).is_err());
        let released = step(S::Release, Some(back.generation), Some("[]")).unwrap();
        assert_eq!(
            (released.owner, released.paused),
            (wire::UpdatesOwner::Legacy, false)
        );
        assert!(admit("image-update", "k3", None, false).unwrap().is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_verdict_comes_from_this_runs_status_alone() {
        let s = |v: &str| serde_json::from_str::<Value>(v).unwrap();
        let done = s(r#"{"id":"r","state":"done","phase":"complete"}"#);
        assert!(matches!(
            verdict("r", true, Some(&done)),
            Some((Observation::Applied, true, _))
        ));
        let reboot = s(r#"{"id":"r","state":"done","phase":"reboot-required"}"#);
        assert!(matches!(
            verdict("r", true, Some(&reboot)),
            Some((Observation::Applied, false, _))
        ));
        let failed = s(r#"{"id":"r","state":"failed","error":"the build failed"}"#);
        assert!(matches!(
            verdict("r", true, Some(&failed)),
            Some((Observation::NotApplied, false, _))
        ));
        let died =
            s(r#"{"id":"r","state":"failed","error":"the host agent died during \"switch\""}"#);
        assert!(verdict("r", true, Some(&died)).is_none());
        for lost in [
            s(r#"{"id":"r","state":"failed","uncertain":true}"#),
            s(
                r#"{"id":"r","state":"failed","error":"Update interrupted or recovery incomplete. Inspect the run journal."}"#,
            ),
        ] {
            assert!(verdict("r", true, Some(&lost)).is_none());
        }
        assert!(verdict("other", true, Some(&done)).is_none());
        assert!(verdict("r", false, Some(&done)).is_none());
        assert!(verdict("r", true, None).is_none());
    }

    #[test]
    fn a_batch_without_its_typed_ceremony_does_not_run() {
        let item = |ceremony: Option<&str>, typed: &str| Item {
            container: "pg".into(),
            to_tag: Some("18".into()),
            tag: "17".into(),
            lockstep: Vec::new(),
            ceremony: ceremony.map(String::from),
            typed: typed.into(),
        };
        assert!(batch_payload(&[item(Some("restarts every app"), "")], "op").is_err());
        let p = batch_payload(&[item(Some("restarts every app"), "pg")], "op").unwrap();
        assert_eq!(
            p,
            r#"{"actor":"op","targets":[{"container":"pg","toTag":"18"}]}"#
        );
    }

    /// Since 6.7.7 the app runs no handoff: the controller takes the
    /// family itself, once, from no one or from a paused or running app.
    #[test]
    fn the_controller_takes_a_family_no_one_moved() {
        use wire::UpdatesStep as S;
        for begun in [false, true] {
            let dir = std::env::temp_dir()
                .join(format!("api-updates-take-{}-{begun}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir(&dir).unwrap();
            let dir = dir.canonicalize().unwrap();
            TEST_STORE.with(|s| *s.borrow_mut() = Some(dir.join("core.sqlite").into()));
            if begun {
                step(S::BeginStore, None, None).unwrap();
            }
            take_unowned(&mut open().unwrap()).unwrap();
            let held = read().unwrap();
            assert_eq!(
                (held.owner, held.paused, held.queue.as_deref()),
                (wire::UpdatesOwner::Rust, false, Some("[]"))
            );
            // Taken once: a second pass changes nothing.
            take_unowned(&mut open().unwrap()).unwrap();
            assert_eq!(read().unwrap().generation, held.generation);
            assert!(admit("image-update", "k1", None, false).unwrap().is_some());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
