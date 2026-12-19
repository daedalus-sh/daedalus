//! Core's half of the GitHub webhook (app/src/routes/api.github.webhook.ts,
//! from the verified delivery on). Edge has already bounded the request,
//! checked the signature and the headers, and typed the push
//! (edge/src/webhook.rs); what arrives here is `VerifiedDelivery`. Core
//! decides from reads, then records the delivery and the queue decision in
//! one transaction before it answers.
pub mod accept;
pub mod owned;
use crate::builds::Lane;
use crate::ledger::{DeliveryRecord, Ledger, NewBuild, PushEdge, Recorded};
use crate::push::{
    already_handled, event_kind, route_push, ActiveBuild, BuildIntent, EventKind, Ignore, PushApp,
    PushContext, PushEvent, PushRoute,
};
use crate::queue::EnqueueIntent;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// What edge hands core: a delivery whose signature verified, with its
/// headers checked and, for a push, its payload typed. Nothing else of the
/// body crosses. The shape is pinned by fixtures/delivery.json, which the
/// edge's encoder and this decoder both read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerifiedDelivery {
    pub version: u8,
    pub id: String,
    pub event: String,
    pub action: Option<String>,
    /// `repository.id` when the payload carries one (installation events).
    pub repository_id: Option<i64>,
    /// The typed push, for a `push` event; None for every other event.
    pub push: Option<PushEvent>,
}

/// What core needs to know beyond the queue, from the registry, the token
/// minter and GitHub. The controller implements it; tests fake it.
pub trait PushReads {
    /// The App owner's account id; None while no App is configured.
    fn owner_id(&mut self) -> Option<i64>;
    /// The installation the minter found, when it has.
    fn installation_id(&mut self) -> Option<i64>;
    /// The app pinned to this repository id, else the one named like it.
    fn app_for_repository(&mut self, id: i64, name: &str) -> Option<(String, PushApp)>;
    /// Link an unpinned app through the installed App's own listing; the
    /// repository id it pinned. Never from the push's payload.
    fn link_app_repo(&mut self, app: &str) -> Option<i64>;
}

/// The HTTP answer and what follows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub status: u16,
    pub body: Value,
    /// The delivery's recorded outcome (the first one, for a repeat).
    pub outcome: String,
    /// A build was queued: tick the scheduler now.
    pub wake: bool,
    /// An installation or repository event: refresh the token once recorded.
    pub installation_changed: bool,
}

enum Plan {
    Reply {
        outcome: String,
        body: Value,
        installation_changed: bool,
    },
    Queue {
        app: String,
        intent: BuildIntent,
    },
    Refuse(Answer),
}

fn ignored(reason: &str) -> Plan {
    Plan::Reply {
        outcome: format!("ignored:{reason}"),
        body: json!({ "status": "ignored", "reason": reason }),
        installation_changed: false,
    }
}

enum Admission {
    Replay,
    Live,
}

fn plan_push(
    push: &PushEvent,
    reads: &mut dyn PushReads,
    ledger: &Ledger,
    admission: Admission,
) -> Result<Plan, rusqlite::Error> {
    let Some(owner_id) = reads.owner_id() else {
        return Ok(ignored("no-app-identity"));
    };
    let installation_id = reads.installation_id();
    let found = reads.app_for_repository(push.repository.id, &push.repository.name);
    let mut ctx = PushContext {
        owner_id,
        installation_id,
        app: found.as_ref().map(|(_, a)| a.clone()),
    };
    let mut routed = route_push(push, &ctx);
    // Node's replay classifier skips installation checks when either id
    // is absent. Before a live repository link or enqueue, require both.
    if matches!(admission, Admission::Live)
        && matches!(
            routed,
            PushRoute::Queue { .. }
                | PushRoute::Ignore {
                    reason: Ignore::RepoNotPinned
                }
        )
    {
        if push.installation.as_ref().is_none_or(|i| i.id <= 0) {
            return Ok(ignored(&Ignore::InstallationMismatch.word()));
        }
        // Mismatched ids were already rejected by route_push. An unavailable
        // local identity is transient. Leave no receipt so this delivery can
        // be accepted once GitHub installation metadata has recovered.
        if installation_id.is_none() {
            return Ok(Plan::Refuse(Answer {
                status: 503,
                body: json!({"error":"installation unavailable"}),
                outcome: "installation-unavailable".into(),
                wake: false,
                installation_changed: false,
            }));
        }
    }
    if routed
        == (PushRoute::Ignore {
            reason: Ignore::RepoNotPinned,
        })
    {
        if let Some((name, app)) = &found {
            if let Some(repo_id) = reads.link_app_repo(name) {
                ctx.app = Some(PushApp {
                    github_repo_id: Some(repo_id),
                    ..app.clone()
                });
                routed = route_push(push, &ctx);
            }
        }
    }
    let intent = match routed {
        PushRoute::Ignore { reason } => return Ok(ignored(&reason.word())),
        PushRoute::Queue { intent } => intent,
    };
    let active: Vec<ActiveBuild> = ledger
        .active_builds()?
        .into_iter()
        .map(|b| ActiveBuild {
            app_id: b.app_id,
            lane: b.lane,
            sha: b.sha,
        })
        .collect();
    let last = ledger.latest_succeeded(&intent.app_id, intent.lane, intent.publish)?;
    if let Some(skip) = already_handled(&intent, &active, last.as_ref().map(|b| b.sha.as_str())) {
        return Ok(ignored(&skip.word()));
    }
    // An explained difference from Node, which lets any later delivery
    // supersede: a late one never replaces a newer build of the lane.
    if ledger.older_than_live(&intent.app_id, intent.lane, &edge(push))? {
        return Ok(ignored(&Ignore::OlderCommit.word()));
    }
    let app = found.map(|(name, _)| name).unwrap_or_default();
    Ok(Plan::Queue { app, intent })
}

fn edge(push: &PushEvent) -> PushEdge {
    PushEdge {
        repo_id: push.repository.id,
        git_ref: push.git_ref.clone(),
        before: push.before.clone(),
        after: push.after.clone(),
    }
}

fn plan(
    d: &VerifiedDelivery,
    reads: &mut dyn PushReads,
    ledger: &Ledger,
    admission: Admission,
) -> Result<Plan, rusqlite::Error> {
    Ok(match event_kind(&d.event) {
        EventKind::Ping => Plan::Reply {
            outcome: "pong".into(),
            body: json!({ "status": "pong" }),
            installation_changed: false,
        },
        EventKind::Installation => Plan::Reply {
            outcome: "noted".into(),
            body: json!({ "status": "noted" }),
            installation_changed: true,
        },
        EventKind::Push => match &d.push {
            Some(push) => plan_push(push, reads, ledger, admission)?,
            // Edge refuses an untyped push itself; reaching here is a bug in
            // the boundary, answered as Node answers a payload it cannot read.
            None => Plan::Refuse(Answer {
                status: 400,
                body: json!({ "error": "not a push payload" }),
                outcome: "bad-payload".into(),
                wake: false,
                installation_changed: false,
            }),
        },
        // Runner jobs are area 6.3's (core/runners/): not decided here.
        EventKind::Job => Plan::Refuse(Answer {
            status: 501,
            body: json!({ "error": "workflow_job is not handled by this owner" }),
            outcome: "unowned".into(),
            wake: false,
            installation_changed: false,
        }),
        EventKind::Other => ignored("event"),
    })
}

/// Decide a verified delivery and record it with what it caused. `mint`
/// makes the id of a build it queues.
pub fn handle(
    d: &VerifiedDelivery,
    reads: &mut dyn PushReads,
    ledger: &mut Ledger,
    mint: &mut dyn FnMut() -> String,
    now: i64,
) -> Result<Answer, rusqlite::Error> {
    commit(
        d,
        plan(d, reads, ledger, Admission::Replay)?,
        ledger,
        mint,
        now,
        None,
    )
}

fn commit(
    d: &VerifiedDelivery,
    plan: Plan,
    ledger: &mut Ledger,
    mint: &mut dyn FnMut() -> String,
    now: i64,
    intent: Option<([u8; 32], &mut dyn accept::Reads)>,
) -> Result<Answer, rusqlite::Error> {
    let (outcome, body, installation_changed, build) = match plan {
        Plan::Refuse(answer) => return Ok(answer),
        Plan::Reply {
            outcome,
            body,
            installation_changed,
        } => (outcome, Some(body), installation_changed, None),
        Plan::Queue { app, intent } => {
            let build = NewBuild {
                id: mint(),
                intent: EnqueueIntent {
                    app_id: intent.app_id,
                    app,
                    lane: Lane::Main,
                    pr_number: None,
                    sha: intent.sha,
                    strategy: intent.strategy,
                    publish: intent.publish,
                    requested_by: intent.requested_by,
                    actor: intent.actor,
                    delivery_id: Some(d.id.clone()),
                },
            };
            ("queueing".to_owned(), None, false, Some(build))
        }
    };
    let record = DeliveryRecord {
        id: d.id.clone(),
        event: d.event.clone(),
        action: d.action.clone(),
        outcome,
        edge: d.push.as_ref().map(edge),
    };
    ledger.record_delivery_then(&record, build.as_ref(), now, |db, recorded| {
        if let Some((digest, _)) = &intent {
            if matches!(recorded, Recorded::Duplicate { .. }) {
                return accept::receipt(db, d, digest)?.ok_or(rusqlite::Error::QueryReturnedNoRows);
            }
        }
        let answer = match recorded {
            Recorded::Duplicate { outcome } => Answer {
                status: 200,
                body: json!({ "status": "ignored", "reason": "duplicate" }),
                outcome,
                wake: false,
                installation_changed: false,
            },
            Recorded::Fresh {
                outcome,
                queued: None,
            } => Answer {
                status: 200,
                body: body.expect("a reply's body"),
                outcome,
                wake: false,
                installation_changed,
            },
            Recorded::Fresh {
                outcome,
                queued: Some(q),
            } => {
                let mut body = json!({
                    "status": "queued",
                    "build": q.row.id,
                    "superseded": q.superseded.len(),
                });
                if q.already_queued {
                    body["alreadyQueued"] = json!(true);
                }
                Answer {
                    status: 200,
                    body,
                    outcome,
                    wake: true,
                    installation_changed: false,
                }
            }
        };
        if let Some((intent, host)) = intent {
            host.finalize(db, d)?;
            accept::save(db, d, &intent, &answer)?;
        }
        Ok(answer)
    })
}
