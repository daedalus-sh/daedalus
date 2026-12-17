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
//! click would do and returns its binding, a digest of the target and the
//! policy as the host states them now. `modules.action_run` takes the
//! binding back and recomputes it from the export it reads at that moment: a
//! module switched off, an action renamed, a verb pointed at another unit or
//! a changed confirmation is refused, never run. The check is here, on the
//! controller, so a direct request without the page meets it as well; the
//! verb is the root helper's own, and nothing in the request names it.
use super::machines::call;
use super::operations::{input, output, Context, Reply};
use super::tabs::{parse, read_faces, Action, Data};
use crate::api::wire::{ApiRequest, RootRun};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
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
    Box::pin(async move { output(&preview(&parse(&read_faces(ctx).await?)?, input(v)?)) })
}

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
    let data = parse(&read_faces(ctx).await?)?;
    let Some(verb) = admitted(&data, &q) else {
        return output(&Answer {
            outcome: "refused",
            detail: CHANGED.into(),
        });
    };
    let answer = call(ApiRequest::RootRun(RootRun {
        verb,
        selectors: Default::default(),
        payload: None,
        detach: None,
    }))
    .await?;
    output(&match answer {
        Ok(raw) => from_root(&raw),
        Err(e) => Answer {
            outcome: "failed",
            detail: e.msg,
        },
    })
}

/// The verb to start, when the binding still matches the declaration.
fn admitted(data: &Data, q: &RunIn) -> Option<String> {
    let a = declared(data, &q.module, &q.action)?;
    (binding(&q.module, &q.action, a) == q.binding).then(|| a.verb.clone())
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

    #[test]
    fn the_click_runs_only_what_was_shown() {
        let d = data(true, "Ends it.", "t3code-restart.service");
        let p = preview(&d, ask("t3code", "restart")).unwrap();
        assert_eq!(p.label, "Restart");
        assert_eq!(admitted(&d, &click(&p)).as_deref(), Some("t3code-restart"));
        // Another action or module, or none.
        assert!(preview(&d, ask("t3code", "stop")).is_none());
        assert!(preview(&d, ask("other", "restart")).is_none());
    }

    #[test]
    fn a_changed_target_or_policy_is_refused_even_on_a_direct_request() {
        let d = data(true, "Ends it.", "t3code-restart.service");
        let p = preview(&d, ask("t3code", "restart")).unwrap();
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
