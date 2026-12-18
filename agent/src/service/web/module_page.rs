//! The generic module page and its named actions (Daedalus 1.0, wave 6.6.2).
//!
//! A page whose manifest selects the `generic` view carries its subject in
//! the faces export: what the module runs, publishes and contributes, its
//! settings and setup steps (`nix/lib/manifest/faces.nix`). `modules.page`
//! hands that subject to the UI's reviewed generic view, which reads each
//! container's version, changelog and logs, and each probe's health, through
//! the operations that already serve them. No page code comes from a module.
//!
//! An action a module declares (`actions.<name>`) resolves to one fixed root
//! verb the same module contributes, and that takes no parameter: the host's
//! evaluation refuses anything else. `modules.action_preview` says what the
//! click would do and returns a random ID bound to the owner, the target
//! and the current policy for 30 seconds. `modules.action_run` checks
//! that ID against the fresh export before claiming a durable run. A
//! module switched off, an action renamed, a verb pointed at another unit or
//! a changed confirmation is refused, never run. The check is here, on the
//! controller, so a direct request without the page meets it as well; the
//! verb is the root helper's own, and nothing in the request names it.
use super::machine_writes::GRANT;
use super::machines::call;
use super::operations::{input, output, Context, OpError, Reply};
use super::tabs::{parse, read_faces, Action, Data};
use crate::api::wire::{ApiRequest, RootRun};
use daedalus_store::{module_actions::Claim, Store};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use std::{future::Future, pin::Pin};

type Entry<'a> = Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

/// The one view a declaration may select (`schema.json`'s `views`).
const GENERIC: &str = "generic";

/// `{ category, page }` → `{ module, enabled, subject }`, or null where no
/// module fronts that page with the generic view. A module switched off
/// keeps its page, greyed, as the rail draws it: the page then offers the
/// switch, and no action previews there.
pub(super) fn page_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move { output(&page(&parse(&read_faces(ctx).await?)?, input(v)?)) })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageIn {
    category: String,
    page: String,
}
#[derive(Serialize, Debug, PartialEq)]
struct PageOut {
    module: String,
    enabled: bool,
    subject: Value,
    /// The named actions, by name and label, on a module that is on.
    actions: Vec<Named>,
}
#[derive(Serialize, Debug, PartialEq)]
struct Named {
    name: String,
    label: String,
}

fn page(data: &Data, q: PageIn) -> Option<PageOut> {
    data.modules.iter().find_map(|(id, m)| {
        let p = m.pages.get(&q.page)?;
        let generic = p.view.as_deref() == Some(GENERIC);
        (generic && p.category == q.category).then(|| PageOut {
            module: id.clone(),
            enabled: m.enabled,
            subject: p.subject.clone().unwrap_or(Value::Null),
            actions: if m.enabled {
                m.actions
                    .iter()
                    .map(|(name, a)| Named {
                        name: name.clone(),
                        label: a.label.clone(),
                    })
                    .collect()
            } else {
                vec![]
            },
        })
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActionIn {
    module: String,
    action: String,
}

/// What the confirmation shows, and the binding the click must bring back.
#[derive(Serialize, Debug, PartialEq)]
struct Preview {
    module: String,
    action: String,
    label: String,
    confirm: String,
    binding: String,
}

pub(super) fn preview_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let actor = GRANT
            .try_with(|g| g.actor.clone())
            .ok()
            .flatten()
            .ok_or(OpError::Failed)?;
        let data = parse(&read_faces(ctx).await?)?;
        let q: ActionIn = input(v)?;
        let Some(action) = declared(&data, &q.module, &q.action) else {
            return output(&Value::Null);
        };
        let interrupted = if super::deploy::comparing() {
            None
        } else {
            let path = std::env::var_os("DAEDALUS_CONTROLLER_STORE")
                .map(std::path::PathBuf::from)
                .filter(|p| p.is_file())
                .ok_or(OpError::Failed)?;
            let unit = action.unit.clone();
            let pending = tokio::task::spawn_blocking(move || {
                Store::open(&path)?.pending_module_action(&unit)
            })
            .await
            .map_err(|_| OpError::Failed)?
            .map_err(|_| OpError::Failed)?;
            match pending {
                None => None,
                Some((id, age)) if age > action.timeout_sec as i64 + 30 && idle(action).await => {
                    Some(id)
                }
                Some(_) => return output(&Value::Null),
            }
        };
        output(&issue_for(&data, q, actor, interrupted)?)
    })
}

// Request the helper's fixed table, never a unit supplied by a browser.
// A lost reply, missing unit, or transitional state keeps the claim blocked.
async fn idle(action: &Action) -> bool {
    let Ok(Ok(raw)) = call(ApiRequest::RootRun(RootRun {
        verb: "status".into(),
        selectors: Default::default(),
        payload: None,
        detach: None,
    }))
    .await
    else {
        return false;
    };
    let Ok(status) = serde_json::from_str::<Value>(raw.get()) else {
        return false;
    };
    status["outcome"] == "done"
        && status["verbs"].as_array().is_some_and(|verbs| {
            verbs.iter().any(|v| {
                v["verb"] == action.verb
                    && v["unit"] == action.unit
                    && matches!(v["active_state"].as_str(), Some("inactive" | "failed"))
            })
        })
}

#[cfg(test)]
fn issue(data: &Data, q: ActionIn, actor: String) -> Result<Option<Preview>, OpError> {
    issue_for(data, q, actor, None)
}

fn issue_for(
    data: &Data,
    q: ActionIn,
    actor: String,
    interrupted: Option<i64>,
) -> Result<Option<Preview>, OpError> {
    let Some(mut p) = preview(data, q) else {
        return Ok(None);
    };
    if let Some(old) = interrupted {
        p.confirm = format!("Run {old} lost its result and may already have taken effect. The unit is idle. Confirm a new run only after checking its effect. {}",p.confirm);
    }
    let mut id = [0u8; 32];
    rand_core::RngCore::try_fill_bytes(&mut rand_core::OsRng, &mut id)
        .map_err(|_| OpError::Failed)?;
    let mut plans = PLANS.lock().map_err(|_| OpError::Failed)?;
    plans.retain(|_, p| p.expires > Instant::now());
    if plans.len() >= 1024 {
        return Err(OpError::Failed);
    }
    let intent = std::mem::replace(&mut p.binding, hex::encode(id));
    plans.insert(
        p.binding.clone(),
        Plan {
            actor,
            interrupted,
            intent,
            expires: Instant::now() + Duration::from_secs(30),
        },
    );
    Ok(Some(p))
}

// A declaration digest is predictable. Only an owner who received a
// live preview may exchange its opaque ID for that exact intent.
#[derive(Clone)]
struct Plan {
    interrupted: Option<i64>,
    actor: String,
    intent: String,
    expires: Instant,
}
static PLANS: LazyLock<Mutex<HashMap<String, Plan>>> = LazyLock::new(Default::default);

fn preview(data: &Data, q: ActionIn) -> Option<Preview> {
    let a = declared(data, &q.module, &q.action)?;
    Some(Preview {
        binding: binding(&q.module, &q.action, a),
        module: q.module,
        action: q.action,
        label: a.label.clone(),
        confirm: a.confirm.clone(),
    })
}

/// The action as the host declares it now, on a module that is on.
fn declared<'a>(data: &'a Data, module: &str, action: &str) -> Option<&'a Action> {
    let m = data.modules.get(module).filter(|m| m.enabled)?;
    m.actions.get(action)
}

/// The target (module, action, verb, unit) and the policy (what the
/// confirmation says, how long the helper waits), digested in one fixed
/// order: any change between the preview and the click changes it.
fn binding(module: &str, action: &str, a: &Action) -> String {
    let fields = [
        module,
        action,
        &a.verb,
        &a.unit,
        &a.timeout_sec.to_string(),
        &a.label,
        &a.confirm,
    ];
    let mut h = Sha256::new();
    for f in fields {
        // Length-prefixed, so no two field lists share a digest.
        h.update((f.len() as u64).to_be_bytes());
        h.update(f.as_bytes());
    }
    hex::encode(h.finalize())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunIn {
    module: String,
    action: String,
    binding: String,
}

/// The root helper's answer (`RootAnswer`, `app/src/host/root.ts`).
#[derive(Serialize, Debug, PartialEq)]
struct Answer {
    outcome: &'static str,
    detail: String,
}

/// Why a click is refused before anything runs: one sentence, the same for
/// every mismatch, so the reply says nothing of what the host holds.
const CHANGED: &str =
    "This action changed after it was shown, or no longer exists: look again before running it.";

pub(super) fn run_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(run(ctx, v))
}
async fn run(ctx: &Context, v: Value) -> Reply {
    let q: RunIn = input(v)?;
    if q.binding.len() != 64 || !q.binding.bytes().all(|c| c.is_ascii_hexdigit()) {
        return refused(CHANGED);
    }
    let data = parse(&read_faces(ctx).await?)?;
    execute(
        &data,
        q,
        std::env::var_os("DAEDALUS_CONTROLLER_STORE").map(std::path::PathBuf::from),
    )
    .await
}

async fn execute(data: &Data, q: RunIn, store_path: Option<std::path::PathBuf>) -> Reply {
    let Some(action) = declared(data, &q.module, &q.action) else {
        return refused(CHANGED);
    };
    let intent = binding(&q.module, &q.action, action);
    let current = current_plan(&q.binding, &intent)?;
    // Node's adapter refuses all named actions. Record a different decision
    // when Rust has a valid plan. Never reserve a run or contact root here.
    if super::deploy::comparing() {
        return refused(if current.is_some() {
            "A current preview would permit the named action."
        } else {
            CHANGED
        });
    }
    let grant = GRANT.try_with(Clone::clone).map_err(|_| OpError::Failed)?;
    let actor = grant.actor.ok_or(OpError::Failed)?;
    let interrupted = current
        .as_ref()
        .filter(|p| p.actor == actor)
        .and_then(|p| p.interrupted);
    if interrupted.is_some() && !idle(action).await {
        return refused("Cannot verify that the previous run has stopped.");
    }
    let unit = action.unit.clone();
    let digest: [u8; 32] = Sha256::digest(format!("{intent}:{}", q.binding)).into();
    let path = store_path.filter(|p| p.is_file()).ok_or(OpError::Failed)?;
    let (store, claim) = tokio::task::spawn_blocking(move || {
        let mut store = Store::open(&path)?;
        let valid = current.is_some_and(|p| p.actor == actor && p.expires > Instant::now());
        let claim = store.claim_after_recovery(
            &actor,
            &grant.request,
            &unit,
            &digest,
            valid,
            interrupted,
        )?;
        anyhow::Ok((store, claim))
    })
    .await
    .map_err(|_| OpError::Failed)?
    .map_err(|_| OpError::Failed)?;
    let id = match claim {
        Claim::Refused => {
            return refused(
                "Preview expired, changed or already used, or another run needs reconciliation.",
            )
        }
        Claim::Previous(id, outcome) => {
            return output(
                &serde_json::json!({"run":id.to_string(),"outcome":outcome.as_deref().unwrap_or("refused"),"detail":"Existing run. Check its status before trying again."}),
            )
        }
        Claim::Start(id) => id,
    };
    let verb = action.verb.clone();
    // Keep recording progress if the browser goes away. A lost answer leaves
    // the target blocked until its actual state can be reconciled.
    tokio::spawn(perform(store, id, verb))
        .await
        .map_err(|_| OpError::Failed)?
}

async fn perform(mut store: Store, id: i64, verb: String) -> Reply {
    let raw = call(ApiRequest::RootRun(RootRun {
        verb,
        selectors: Default::default(),
        payload: None,
        detach: None,
    }))
    .await?
    .map_err(|_| OpError::Failed)?;
    let answer = from_root(&raw);
    let outcome = answer.outcome;
    tokio::task::spawn_blocking(move || store.finish_module_action(id, outcome))
        .await
        .map_err(|_| OpError::Failed)?
        .map_err(|_| OpError::Failed)?;
    output(&serde_json::json!({
        "run":id.to_string(), "outcome":outcome, "detail":answer.detail
    }))
}

fn refused(detail: &str) -> Reply {
    output(&Answer {
        outcome: "refused",
        detail: detail.into(),
    })
}

fn current_plan(id: &str, intent: &str) -> Result<Option<Plan>, OpError> {
    Ok(PLANS
        .lock()
        .map_err(|_| OpError::Failed)?
        .get(id)
        .filter(|p| p.expires > Instant::now() && p.intent == intent)
        .cloned())
}

/// `runRoot`: the helper's outcome, `failed` where it gave none.
fn from_root(raw: &serde_json::value::RawValue) -> Answer {
    #[derive(Deserialize)]
    struct Ok {
        outcome: Option<String>,
        detail: String,
    }
    match serde_json::from_str::<Ok>(raw.get()) {
        Ok(r) => Answer {
            outcome: match r.outcome.as_deref() {
                Some("done") => "done",
                Some("refused") => "refused",
                _ => "failed",
            },
            detail: r.detail,
        },
        Err(_) => Answer {
            outcome: "failed",
            detail: "the root helper's answer could not be read".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn data(enabled: bool, confirm: &str, unit: &str) -> Data {
        let bytes = serde_json::to_vec(&json!({
            "daedalusExport": 1, "domain": "faces", "schemaVersion": 1, "source": "nix",
            "revision": null,
            "data": {"modules": {
                "t3code": {
                    "kind": "app", "enabled": enabled,
                    "pages": {"zot": {"category": "system", "order": 10, "view": "generic",
                        "probes": ["t3code"], "subject": {"runs": ["t3code"]}},
                        "t3code": {"category": "system", "order": 20}},
                    "actions": {"restart": {"label": "Restart", "verb": "t3code-restart",
                        "confirm": confirm, "unit": unit, "timeoutSec": 150}}
                }
            }}
        }))
        .unwrap();
        parse(&bytes).unwrap()
    }
    fn ask(module: &str, action: &str) -> ActionIn {
        ActionIn {
            module: module.into(),
            action: action.into(),
        }
    }
    fn admitted(data: &Data, q: &RunIn) -> Option<String> {
        let action = declared(data, &q.module, &q.action)?;
        let intent = binding(&q.module, &q.action, action);
        (current_plan(&q.binding, &intent)
            .unwrap()
            .as_ref()
            .map(|p| p.actor.as_str())
            == Some("ana"))
        .then(|| action.verb.clone())
    }
    fn click(p: &Preview) -> RunIn {
        RunIn {
            module: p.module.clone(),
            action: p.action.clone(),
            binding: p.binding.clone(),
        }
    }

    #[test]
    fn a_generic_page_hands_on_its_subject_and_nothing_else_is_one() {
        let d = data(true, "Ends it.", "t3code-restart.service");
        let q = |c: &str, p: &str| PageIn {
            category: c.into(),
            page: p.into(),
        };
        assert_eq!(
            page(&d, q("system", "zot")),
            Some(PageOut {
                module: "t3code".into(),
                enabled: true,
                subject: json!({"runs": ["t3code"]}),
                actions: vec![Named {
                    name: "restart".into(),
                    label: "Restart".into()
                }],
            })
        );
        // A page drawn by its own view, another category, an unknown page.
        assert_eq!(page(&d, q("system", "t3code")), None);
        assert_eq!(page(&d, q("media", "zot")), None);
        assert_eq!(page(&d, q("system", "x")), None);
        // A module switched off keeps its page, marked off.
        let off = data(false, "Ends it.", "t3code-restart.service");
        assert!(page(&off, q("system", "zot")).is_some_and(|p| !p.enabled && p.actions.is_empty()));
    }

    #[tokio::test]
    async fn recovery_requires_a_bound_warning_and_confirmed_idle_unit() {
        use super::super::machines::{Fake, FAKE};
        let d = data(true, "Ends it.", "example.service");
        let action = declared(&d, "t3code", "restart").unwrap();
        let p = issue_for(&d, ask("t3code", "restart"), "ana".into(), Some(42))
            .unwrap()
            .unwrap();
        assert!(p.confirm.contains("Run 42") && p.confirm.contains("Ends it."));
        let intent = binding("t3code", "restart", action);
        assert_eq!(
            current_plan(&p.binding, &intent)
                .unwrap()
                .unwrap()
                .interrupted,
            Some(42)
        );
        for (unit, state, allowed) in [
            ("example.service", "active", false),
            ("other.service", "inactive", false),
            ("example.service", "inactive", true),
        ] {
            let fake = Fake {
                store: Default::default(),
                vendor: Box::new(|_| panic!()),
                answer: Box::new(move |request| {
                    let ApiRequest::RootRun(run) = request else {
                        panic!()
                    };
                    assert_eq!(run.verb, "status");
                    Ok(serde_json::value::to_raw_value(&json!({"outcome":"done","verbs":[{"unit":unit,"verb":"t3code-restart","active_state":state}]})).unwrap())
                }),
            };
            assert_eq!(FAKE.scope(fake, idle(action)).await, allowed);
        }
    }

    #[test]
    fn the_click_runs_only_what_was_shown() {
        let d = data(true, "Ends it.", "t3code-restart.service");
        let p = issue(&d, ask("t3code", "restart"), "ana".into())
            .unwrap()
            .unwrap();
        assert_eq!(p.label, "Restart");
        assert_eq!(admitted(&d, &click(&p)).as_deref(), Some("t3code-restart"));
        let other = issue(&d, ask("t3code", "restart"), "ben".into())
            .unwrap()
            .unwrap();
        assert!(admitted(&d, &click(&other)).is_none());
        PLANS.lock().unwrap().get_mut(&p.binding).unwrap().expires = Instant::now();
        assert!(admitted(&d, &click(&p)).is_none());
        // Another action or module, or none.
        assert!(preview(&d, ask("t3code", "stop")).is_none());
        assert!(preview(&d, ask("other", "restart")).is_none());
    }

    #[test]
    fn a_changed_target_or_policy_is_refused_even_on_a_direct_request() {
        let d = data(true, "Ends it.", "t3code-restart.service");
        let p = issue(&d, ask("t3code", "restart"), "ana".into())
            .unwrap()
            .unwrap();
        // The policy changed: what the confirmation says.
        let policy = data(true, "Ends every thread.", "t3code-restart.service");
        assert_eq!(admitted(&policy, &click(&p)), None);
        // The target changed: the verb points at another unit.
        let target = data(true, "Ends it.", "t3code-stop.service");
        assert_eq!(admitted(&target, &click(&p)), None);
        // The module was switched off between the two.
        let off = data(false, "Ends it.", "t3code-restart.service");
        assert_eq!(admitted(&off, &click(&p)), None);
        // A request that never saw a preview, or forged one for another action.
        let mut forged = click(&p);
        forged.binding = "0".repeat(64);
        assert_eq!(admitted(&d, &forged), None);
        forged = click(&p);
        forged.action = "stop".into();
        assert_eq!(admitted(&d, &forged), None);
    }

    #[tokio::test]
    async fn comparing_a_valid_preview_never_needs_the_store_or_root() {
        let d = data(true, "Ends it.", "t3code-restart.service");
        let p = issue(&d, ask("t3code", "restart"), "ana".into())
            .unwrap()
            .unwrap();
        let answer = super::super::COMPARING
            .scope(std::cell::Cell::new(false), execute(&d, click(&p), None))
            .await
            .unwrap();
        assert!(answer.get().contains("would permit"));
    }

    #[tokio::test]
    async fn only_the_declared_verb_reaches_the_helper() {
        use super::super::machines::{Fake, FAKE};
        let path = std::env::temp_dir().join(format!("action-{}", crate::util::mint_id()));
        let mut store = Store::open(&path).unwrap();
        let Claim::Start(id) = store
            .claim_module_action("ana", "req", "unit", &[1; 32], true)
            .unwrap()
        else {
            panic!()
        };
        let fake = Fake {
            store: path.clone(),
            vendor: Box::new(|_| panic!()),
            answer: Box::new(|request| {
                let ApiRequest::RootRun(run) = request else {
                    panic!()
                };
                assert_eq!(run.verb, "t3code-restart");
                assert!(run.selectors.is_empty() && run.payload.is_none() && run.detach.is_none());
                Ok(
                    serde_json::value::to_raw_value(&json!({"outcome":"done","detail":""}))
                        .unwrap(),
                )
            }),
        };
        let reply = FAKE
            .scope(fake, perform(store, id, "t3code-restart".into()))
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(reply.get()).unwrap()["outcome"],
            "done"
        );
        assert_eq!(
            Store::open(&path)
                .unwrap()
                .claim_module_action("ana", "req", "unit", &[1; 32], false)
                .unwrap(),
            Claim::Previous(id, Some("done".into()))
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn named_operations_are_bound_to_owner_only_handlers() {
        use daedalus_controller_core::operations::{Access, Catalog, Endpoint};
        let catalog = Catalog::load().unwrap();
        for id in [
            "modules.tabs",
            "modules.page",
            "modules.action_preview",
            "modules.action_run",
        ] {
            assert!(catalog.lookup(&Endpoint::Browser, id).is_some());
            assert!(super::super::operations::handler(id).is_some());
            assert_eq!(catalog.access(id), Some(Access::Owner));
        }
    }

    #[test]
    fn the_root_answer_is_read_as_runroot_reads_it() {
        let raw = |s: &str| serde_json::value::RawValue::from_string(s.into()).unwrap();
        let done = raw(r#"{"run":"1","verb":"v","outcome":"done","detail":"ok"}"#);
        assert_eq!(from_root(&done).outcome, "done");
        let none = raw(r#"{"run":"1","verb":"v","outcome":null,"detail":""}"#);
        assert_eq!(from_root(&none).outcome, "failed");
        assert_eq!(from_root(&raw("[]")).outcome, "failed");
    }

    #[test]
    fn inputs_are_exactly_their_fields() {
        assert!(input::<RunIn>(json!({"module": "a", "action": "b"})).is_err());
        assert!(
            input::<RunIn>(json!({"module": "a", "action": "b", "binding": "c", "verb": "x"}))
                .is_err()
        );
        assert!(input::<ActionIn>(json!({"module": "a", "action": "b", "unit": "x"})).is_err());
        assert!(input::<PageIn>(json!({"category": "a"})).is_err());
    }
}

#[cfg(test)]
#[tokio::test]
async fn lost_helper_reply_survives_reopen_until_a_new_confirmation() {
    use super::machines::{Fake, FAKE};
    let path = std::env::temp_dir().join(format!("lost-action-{}", crate::util::mint_id()));
    let mut s = Store::open(&path).unwrap();
    let Claim::Start(id) = s
        .claim_module_action("owner", "first", "unit", &[1; 32], true)
        .unwrap()
    else {
        panic!()
    };
    let fake = Fake {
        store: path.clone(),
        vendor: Box::new(|_| panic!()),
        answer: Box::new(|_| {
            Err(crate::ipc::rpc::ApiError::new(
                crate::ipc::rpc::ErrorCode::Unavailable,
                "lost response",
            ))
        }),
    };
    assert!(FAKE
        .scope(fake, perform(s, id, "restart".into()))
        .await
        .is_err());
    let mut reopened = Store::open(&path).unwrap();
    assert_eq!(
        reopened.pending_module_action("unit").unwrap().unwrap().0,
        id
    );
    assert_eq!(
        reopened
            .claim_module_action("owner", "next", "unit", &[2; 32], true)
            .unwrap(),
        Claim::Refused
    );
    assert_eq!(
        reopened
            .claim_after_recovery("owner", "next", "unit", &[2; 32], true, Some(id))
            .unwrap(),
        Claim::Start(id + 1)
    );
    drop(reopened);
    std::fs::remove_file(path).unwrap();
}
