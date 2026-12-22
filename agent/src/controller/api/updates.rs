//! `updates.*` (wave 6.7.3): the update queue, the update runs and the
//! update lists in the controller's store (store crate `ownership::updates`
//! has the protocol, the states and the tests of late workers and fresh
//! artifacts).
//!
//! The family starts with an empty queue on a store that has none. Every
//! update started through `root.run` (the four update verbs) is admitted and
//! begun here before the helper is asked, and settled from the verb's status
//! file when the helper answers: the store is the one scheduler. An
//! answer that never came leaves the run uncertain. The queue runs through
//! `updates.queue.run`, which claims the batch the store holds.
//!
//! The store keeps a batch claimed by its run and removes exactly those
//! items only when the run lands (`done`, phase `complete` or `no-change`); a
//! run that does not land
//! releases them, and a lost run is reconciled from its status file, so the
//! queue never forgets what was asked. Items added while the run is under
//! way stay queued.
//!
//! The store file is `DAEDALUS_CONTROLLER_STORE`,
//! opened for each call; nothing here logs a queue or a list.
use super::*;
use daedalus_store::ownership::updates::{self, Item, Kind, QueueWrite, State};
use daedalus_store::ownership::{Admission, Observation};
use daedalus_store::Store;
use serde_json::Value;
use sha2::{Digest, Sha256};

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
    if !path.is_file() {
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

/// The digest `read` reports for a queue, as hex.
pub(super) fn sha256_of(queue: &[Item]) -> String {
    let json = serde_json::to_vec(queue).expect("a queue serializes");
    hex::encode(Sha256::digest(json))
}

fn queue_text(queue: &[Item]) -> Result<String, ApiError> {
    serde_json::to_string(queue).map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

pub(super) fn read() -> Result<wire::UpdatesQueue, ApiError> {
    let (revision, queue) = open()?.update_queue().map_err(refused)?;
    Ok(wire::UpdatesQueue {
        revision,
        sha256: sha256_of(&queue),
        queue: queue_text(&queue)?,
    })
}

pub(super) fn write(p: wire::UpdatesQueueWrite) -> Result<wire::UpdatesQueueWritten, ApiError> {
    use wire::UpdatesQueueOutcome as O;
    let queue: Vec<Item> = serde_json::from_str(&p.queue)
        .map_err(|e| refused(anyhow::anyhow!("not an update queue: {e}")))?;
    let (outcome, revision) = match open()?
        .write_update_queue(p.expected, &queue, &p.actor)
        .map_err(refused)?
    {
        QueueWrite::Written { revision } => (O::Written, revision),
        QueueWrite::Conflict { revision } => (O::Conflict, revision),
    };
    Ok(wire::UpdatesQueueWritten { outcome, revision })
}

/// The last few runs: a tail, never the history, which only grows.
pub(super) fn runs() -> Result<wire::UpdatesRunList, ApiError> {
    let store = open()?;
    if !store.updates_installed().map_err(refused)? {
        return Ok(wire::UpdatesRunList { runs: Vec::new() });
    }
    let text = |v: &Value| v.to_string();
    let runs = store
        .last_update_runs(session(), 5)
        .map_err(refused)?
        .into_iter()
        .map(|r| wire::UpdatesRun {
            id: r.id,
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

pub(super) fn list_write(p: wire::UpdatesListWrite) -> Result<wire::UpdatesListWritten, ApiError> {
    let body: Value = serde_json::from_str(&p.body)
        .map_err(|_| ApiError::new(ErrorCode::BadRequest, "`updates.list.write`: not JSON"))?;
    open()?
        .write_update_list(&p.name, &body, p.checked_at)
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

/// A run admitted in the store before the helper is asked.
pub(super) struct Admitted {
    pub id: i64,
    pub claim: Option<Vec<Item>>,
}

/// Admit one update verb's run. `claims`: the run is the queue's batch.
/// Refused when its kind is held.
pub(super) fn admit(
    verb: &str,
    key: &str,
    payload: Option<&str>,
    claims: bool,
) -> Result<Admitted, ApiError> {
    let kind = kind_of(verb).ok_or_else(|| ApiError::new(ErrorCode::Internal, "not an update"))?;
    let mut store = open()?;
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
        .admit_update(&principal, key, verb, kind, &request, claims, true)
        .map_err(|e| ApiError::new(ErrorCode::Unavailable, format!("`{verb}`: {e}")))?;
    let id = match admission {
        Admission::New(id) | Admission::Existing(id) => id,
    };
    Ok(Admitted { id, claim })
}

/// The run reached its effect boundary: the helper is asked now, by run
/// `unit`, in this controller's life.
pub(super) fn begin(id: i64, unit: &str) -> Result<(), ApiError> {
    open()?
        .begin_update(id, session(), unit, true)
        .map_err(refused)
}

/// A claimed batch that may not run (a ceremony not typed): released
/// before any effect.
pub(super) fn cancel(id: i64) {
    let release = || -> anyhow::Result<()> {
        let mut store = open().map_err(|e| anyhow::anyhow!(e.msg))?;
        store.cancel_pending(updates::FAMILY, id, true)
    };
    if let Err(e) = release() {
        tracing::warn!(run = id, error = %e, "updates: a refused claim stays pending");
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
    {
        return None;
    }
    match field("state") {
        "done" if matches!(field("phase"), "complete" | "no-change" | "reboot-required") => Some((
            Observation::Applied,
            matches!(field("phase"), "complete" | "no-change"),
            s.clone(),
        )),
        "failed" if !field("error").trim().is_empty() => {
            Some((Observation::NotApplied, false, s.clone()))
        }
        _ => None,
    }
}

/// Settle a begun run when the helper's relay ended.
pub(super) fn settle(
    id: i64,
    run: &str,
    verb: &str,
    verbs_dir: &std::path::Path,
    answer: Option<wire::Outcome>,
) {
    let settle = || -> anyhow::Result<()> {
        let mut store = open().map_err(|e| anyhow::anyhow!(e.msg))?;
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
                store.finish_update(id, run, observed, &outcome, landed, "controller")
            }
            None => store.lose_update(id),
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
fn reconcile_once(verbs_dir: &std::path::Path) -> anyhow::Result<bool> {
    let mut store = open().map_err(|e| anyhow::anyhow!(e.msg))?;
    if !store.updates_installed()? {
        store.begin_updates()?;
    }
    // Inspect only outstanding attempts. Do not reread the entire update
    // history on each retry.
    let mut after = 0;
    let mut waiting = false;
    loop {
        let page = store.uncertain(updates::FAMILY, after)?;
        let Some(last) = page.last() else {
            return Ok(waiting);
        };
        after = last.0;
        for (id, operation, _) in page {
            let Some(r) = store.update_runs(session(), id - 1, 1)?.pop() else {
                continue;
            };
            // A relay in this process still owns its answer.
            if r.id != id
                || r.state != State::Uncertain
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
            store.reconcile_update(id, observed, &outcome, landed, "controller")?;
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
/// between attempts. Stop when drained or service stops.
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

    /// The store is this thread's alone (`TEST_STORE`).
    #[test]
    fn a_run_through_the_methods_and_a_lost_one_settled() {
        let dir = std::env::temp_dir().join(format!("api-updates-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        TEST_STORE.with(|s| *s.borrow_mut() = Some(dir.join("core.sqlite").into()));
        // No store, then one whose family has not started: nothing is
        // read as empty and nothing is admitted.
        assert!(read().is_err());
        Store::open(&dir.join("core.sqlite")).unwrap();
        assert!(read().is_err());
        assert!(admit("image-update", "k0", None, false).is_err());
        reconcile(&dir);
        assert_eq!(read().unwrap().queue, "[]");
        let q1 = r#"[{"container":"grafana","toTag":"12.1","tag":"12.0","lockstep":[],"ceremony":null,"typed":""}]"#;
        let w = write(wire::UpdatesQueueWrite {
            expected: read().unwrap().revision,
            queue: q1.into(),
            actor: "op".into(),
        })
        .unwrap();
        assert_eq!(w.outcome, wire::UpdatesQueueOutcome::Written);
        let now = read().unwrap();
        assert_eq!(now.queue, q1);
        // A write at a stale revision conflicts.
        let w = write(wire::UpdatesQueueWrite {
            expected: now.revision - 1,
            queue: "[]".into(),
            actor: "op".into(),
        })
        .unwrap();
        assert_eq!(w.outcome, wire::UpdatesQueueOutcome::Conflict);
        // The queue as one run: admitted with its batch, begun, its answer
        // lost: uncertain.
        let a = admit("image-update", "k1", None, true).unwrap();
        assert_eq!(a.claim.as_ref().map(Vec::len), Some(1));
        assert!(admit("image-update", "k2", None, false).is_err());
        begin(a.id, "00112233445566ff").unwrap();
        let runs = runs().unwrap().runs;
        assert_eq!(runs[0].state, wire::UpdatesRunState::Running);
        settle(a.id, "00112233445566ff", "image-update", &dir, None);
        let runs = super::runs().unwrap().runs;
        assert_eq!(runs[0].state, wire::UpdatesRunState::Uncertain);
        // A status that names another run settles nothing.
        std::fs::write(
            dir.join("image-update-status.json"),
            r#"{"id":"ffeeddccbbaa0099","state":"done","phase":"complete"}"#,
        )
        .unwrap();
        reconcile(&dir);
        assert_eq!(
            super::runs().unwrap().runs[0].state,
            wire::UpdatesRunState::Uncertain
        );
        // Reconciled from the box: the status file says this run landed,
        // and the landed batch leaves the queue.
        std::fs::write(
            dir.join("image-update-status.json"),
            r#"{"id":"00112233445566ff","state":"done","phase":"complete"}"#,
        )
        .unwrap();
        reconcile(&dir);
        let runs = super::runs().unwrap().runs;
        assert_eq!(runs[0].state, wire::UpdatesRunState::Applied);
        assert_eq!(read().unwrap().queue, "[]");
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
        // The reaper's word, or a driver whose last step gave no answer.
        let lost = s(r#"{"id":"r","state":"failed","error":"interrupted","uncertain":true}"#);
        assert!(verdict("r", true, Some(&lost)).is_none());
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
}
