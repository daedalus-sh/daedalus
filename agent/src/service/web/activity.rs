//! What happened here (7.7), newest first in one list: updates, deploys,
//! builds, settings applied, restarts and computers that joined, each with
//! who did it. Nothing is recorded for it: every row is one that its own part
//! already keeps. A part that did not answer is named in `unread`.
use super::operations::{input, output, Context, OpError, Reply};
use super::runs::{self, now, Owner, OwnerKind, Ownership, RunKind};
use super::{deploy, machines};
use crate::api::wire::ApiRequest;
use daedalus_deploy::builds::{BuildState, Requester};
use daedalus_deploy::{deployments::Deployment, ledger::Ledger, queue::BuildRow};
use daedalus_store::activity::{Did, Event as Stored};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{future::Future, pin::Pin};

const MOST: usize = 200;
/// Read past a page from each part, so that rows of one second stay together.
const SPARE: usize = 100;

#[derive(Deserialize, Default)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ActivityAsk {
    /// Only what began before this second: the last answer's `next`.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    before: Option<i64>,
    /// At most 200; 50 when absent.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    limit: Option<usize>,
}

#[derive(Serialize, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub checked_at: i64,
    pub events: Vec<Happened>,
    /// What `before` is for the page after this one, null at the end.
    pub next: Option<i64>,
    /// The kinds this answer could not read.
    pub unread: Vec<HappenedKind>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Happened {
    pub kind: HappenedKind,
    /// When it began, in seconds since 1970.
    pub at: i64,
    pub ended_at: Option<i64>,
    /// The server it happened on, null for a computer that joined.
    pub server: Option<String>,
    pub says: String,
    pub went: Went,
    /// Why it did not go well, in the words of what did it.
    pub why: Option<String>,
    /// Null when nobody asked: it happened by itself.
    pub who: Option<Who>,
    pub about: Vec<About>,
    /// The build's or the deploy's id, the settings' or update's commit, or
    /// the computer's id.
    pub id: Option<String>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum HappenedKind {
    Update,
    Deploy,
    Build,
    Settings,
    Restart,
    Computer,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Went {
    Going,
    Done,
    Failed,
    /// Called off before it did anything.
    Stopped,
    /// Nobody saw how it ended.
    Unknown,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Who {
    pub kind: WhoKind,
    pub name: String,
    /// The group of tools an assistant used: `server`, or an integration's
    /// name. Null for anybody else.
    pub through: Option<String>,
}
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum WhoKind {
    Person,
    /// Somebody's computer or phone.
    Device,
    /// An assistant or a script, by the name of its token.
    Token,
    /// A push, by its GitHub login.
    Github,
    /// Daedalus itself, on its own schedule.
    Daedalus,
}

/// One thing it was about, and what moved.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct About {
    pub name: String,
    pub owner: Option<Owner>,
    pub from: Option<String>,
    pub to: Option<String>,
}

fn itself() -> Who {
    Who {
        kind: WhoKind::Daedalus,
        name: "Daedalus".into(),
        through: None,
    }
}
/// The actor a write was recorded under (`mcp:<token>`, `mcp/<id>:<token>`,
/// `node:<device>`, or a person's name).
fn who(actor: &str) -> Who {
    if let Some((group, label)) = super::mcp::gate::token_of(actor) {
        let name = crate::integrations::find(group).map(|i| i.declared().name.clone());
        return Who {
            kind: WhoKind::Token,
            name: label.into(),
            through: Some(name.unwrap_or_else(|| group.into())),
        };
    }
    let (kind, name) = match actor.split_once(':') {
        Some(("node", device)) => (WhoKind::Device, device),
        _ if matches!(actor, "" | "app" | "controller" | "daedalus") => return itself(),
        _ => (WhoKind::Person, actor),
    };
    Who {
        kind,
        name: name.into(),
        through: None,
    }
}
fn builder(b: &BuildRow) -> Who {
    match (b.requested_by, b.actor.as_deref()) {
        (Requester::Operator, Some(actor)) => who(actor),
        (Requester::Webhook, Some(login)) => Who {
            kind: WhoKind::Github,
            name: login.into(),
            through: None,
        },
        _ => itself(),
    }
}

fn app(name: &str, from: Option<&str>, to: Option<&str>) -> About {
    About {
        name: name.into(),
        owner: Some(Owner {
            kind: OwnerKind::App,
            id: name.into(),
            name: name.into(),
        }),
        from: from.map(Into::into),
        to: to.map(Into::into),
    }
}

fn built(b: &BuildRow, server: &str) -> Happened {
    let name = &b.app;
    let (went, says) = match b.state {
        BuildState::Succeeded => (Went::Done, format!("Built {name}.")),
        BuildState::Failed => (Went::Failed, format!("{name} did not build.")),
        BuildState::Cancelled => (
            Went::Stopped,
            format!("The build of {name} was called off."),
        ),
        BuildState::Superseded => (
            Went::Stopped,
            format!("The build of {name} gave way to a newer one."),
        ),
        BuildState::Queued => (Went::Going, format!("{name} waits to be built.")),
        _ => (Went::Going, format!("{name} is being built.")),
    };
    Happened {
        kind: HappenedKind::Build,
        at: b.created_at.div_euclid(1000),
        ended_at: b.state.is_terminal().then(|| b.updated_at.div_euclid(1000)),
        server: Some(server.into()),
        says,
        why: b.error.clone().filter(|_| went == Went::Failed),
        went,
        who: Some(builder(b)),
        about: vec![app(name, None, Some(&b.sha))],
        id: Some(b.id.clone()),
    }
}

fn deployed(d: &Deployment, name: &str, build: Option<&BuildRow>, server: &str) -> Happened {
    let well = d.result == "ok";
    Happened {
        kind: HappenedKind::Deploy,
        at: d.started_at.div_euclid(1000),
        ended_at: Some(d.finished_at.div_euclid(1000)),
        server: Some(server.into()),
        says: match well {
            true => format!("A new {name} went live."),
            false => format!("The new {name} did not answer after its deploy."),
        },
        went: if well { Went::Done } else { Went::Failed },
        why: d
            .http_code
            .as_deref()
            .filter(|_| !well)
            .filter(|c| c.len() == 3 && *c != "000")
            .map(|c| format!("It answered {c}.")),
        who: Some(build.map_or_else(itself, builder)),
        about: vec![app(name, None, d.revision.as_deref())],
        id: Some(d.id.clone()),
    }
}

/// The builds and the deploys, both from the deploy records.
fn shipped(
    ledger: &Ledger,
    named: impl Fn(&str) -> Option<String>,
    before: i64,
    most: i64,
    server: &str,
) -> Result<Vec<Happened>, OpError> {
    let failed = |_| OpError::Failed;
    let before = before.saturating_mul(1000);
    let mut rows: Vec<Happened> = ledger
        .builds_before(before, most)
        .map_err(failed)?
        .iter()
        .map(|b| built(b, server))
        .collect();
    for d in ledger.deployments_before(before, most).map_err(failed)? {
        // An app no longer registered has no name left.
        let Some(name) = named(&d.app_id) else {
            continue;
        };
        let build = ledger
            .build_of_digest(&d.app_id, &d.digest)
            .map_err(failed)?;
        rows.push(deployed(&d, &name, build.as_ref(), server));
    }
    Ok(rows)
}

/// What an update moved, from its worker's status, or from what was asked
/// while there is none.
fn moved(kind: &str, request: &Value, status: &Value, own: Option<&Ownership>) -> Vec<About> {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let daedalus = |name: &str| About {
        name: name.into(),
        owner: Some(Owner {
            kind: OwnerKind::Daedalus,
            id: "daedalus".into(),
            name: "Daedalus".into(),
        }),
        from: text(&status["from"]),
        to: text(&status["to"]),
    };
    let container = |name: String, from, to| About {
        owner: own.and_then(|o| o.container(&name)),
        name,
        from,
        to,
    };
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    match kind {
        "engine" => vec![daedalus("Daedalus")],
        // What the run says it changes ("Codex 0.180.0 on every computer").
        "tools" => vec![About {
            owner: None,
            name: text(&status["what"]).unwrap_or_else(|| "the tools".into()),
            from: None,
            to: None,
        }],
        "version" => {
            let target = text(&status["target"]).or_else(|| text(&request["target"]));
            let Some(target) = target else { return vec![] };
            // Its first move is the version, one after it a build of it.
            let first = &status["moves"][0];
            vec![About {
                owner: own.and_then(|o| o.named(&format!("module:{target}"))),
                name: target,
                from: text(&first["from"]),
                to: text(&first["to"]),
            }]
        }
        _ => {
            let moves: Vec<_> = list(&status["moves"])
                .iter()
                .filter(|m| m["changed"] != false)
                .filter_map(|m| {
                    let name = text(&m["container"])?;
                    Some(container(name, text(&m["fromTag"]), text(&m["toTag"])))
                })
                .collect();
            if !moves.is_empty() {
                return moves;
            }
            list(&request["targets"])
                .iter()
                .filter_map(|t| {
                    let name = text(t).or_else(|| text(&t["container"]))?;
                    Some(container(name, None, text(&t["toTag"])))
                })
                .collect()
        }
    }
}

/// `a`, `a and b`, `a, b and 3 more`.
fn names(about: &[About]) -> String {
    let name = |a: &About| match &a.owner {
        Some(o) => o.name.clone(),
        None => a.name.clone(),
    };
    let mut all: Vec<String> = about.iter().map(name).collect();
    all.dedup();
    match &all[..] {
        [] => "something".into(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

fn stored(e: Stored, own: Option<&Ownership>, server: &str) -> Happened {
    let row = |kind, went, says, about, why, id| Happened {
        kind,
        at: e.at,
        ended_at: e.ended_at,
        server: Some(server.into()),
        says,
        went,
        why,
        who: Some(who(&e.actor)),
        about,
        id,
    };
    match &e.did {
        Did::Applied { commit } => {
            let (went, says) = match e.state.as_str() {
                "applied" => (Went::Done, "Settings applied."),
                "failed" => (
                    Went::Failed,
                    "The settings did not work, and were put back.",
                ),
                "not-applied" => (Went::Stopped, "The settings were not applied."),
                "committed" => (
                    Went::Unknown,
                    "The settings were saved. Nobody saw whether they took effect.",
                ),
                _ => (Went::Going, "The settings are being applied."),
            };
            row(
                HappenedKind::Settings,
                went,
                says.into(),
                vec![],
                None,
                commit.clone(),
            )
        }
        Did::Updated {
            kind,
            request,
            outcome,
        } => {
            let status = outcome.as_ref().unwrap_or(&Value::Null);
            let about = moved(kind, request, status, own);
            let what = names(&about);
            let said = |k: &str| status[k].as_str().filter(|s| !s.trim().is_empty());
            let (went, says) = match (e.state.as_str(), said("phase")) {
                ("applied", Some("no-change")) => {
                    (Went::Done, format!("There was nothing newer for {what}."))
                }
                ("applied", Some("reboot-required")) => (
                    Went::Done,
                    format!("Updated {what}. It takes effect when the home computer restarts."),
                ),
                ("applied", _) => (Went::Done, format!("Updated {what}.")),
                ("cancelled" | "restored", _) if status["state"] == "failed" => {
                    (Went::Failed, format!("The update of {what} failed."))
                }
                ("cancelled" | "restored", _) => (
                    Went::Stopped,
                    format!("The update of {what} did not start."),
                ),
                ("lost", _) => (
                    Went::Unknown,
                    format!("Nobody saw how the update of {what} ended."),
                ),
                _ => (Went::Going, format!("Updating {what}.")),
            };
            let why = said("error")
                .filter(|_| went == Went::Failed)
                .map(Into::into);
            let commit = said("commit").map(Into::into);
            row(HappenedKind::Update, went, says, about, why, commit)
        }
        // The one action a module declares is a restart.
        Did::Acted { unit } => {
            let about = vec![About {
                owner: own.and_then(|o| o.unit(unit)),
                name: unit.clone(),
                from: None,
                to: None,
            }];
            let what = names(&about);
            let (went, says) = match (e.state.as_str(), e.ended_at) {
                ("done", _) => (Went::Done, format!("Restarted {what}.")),
                ("failed", _) => (Went::Failed, format!("{what} did not restart.")),
                ("refused", _) => (Went::Stopped, format!("The restart of {what} was refused.")),
                (_, None) => (Went::Going, format!("Restarting {what}.")),
                _ => (
                    Went::Unknown,
                    format!("Nobody saw how the restart of {what} ended."),
                ),
            };
            row(HappenedKind::Restart, went, says, about, None, None)
        }
    }
}

fn seconds(rfc3339: &str) -> Option<i64> {
    Some(
        chrono::DateTime::parse_from_rfc3339(rfc3339)
            .ok()?
            .timestamp(),
    )
}

/// The start of the server, and what died and was started again. Of each only
/// the last time is known.
fn restarted(runs: &runs::RunList, booted: Option<i64>, server: &str) -> Vec<Happened> {
    let row = |at, says, about| Happened {
        kind: HappenedKind::Restart,
        at,
        ended_at: None,
        server: Some(server.into()),
        says,
        went: Went::Done,
        why: None,
        who: None,
        about,
        id: None,
    };
    let boot = booted.map(|at| row(at, "The home computer started.".into(), vec![]));
    let died = runs
        .runs
        .iter()
        .filter(|r| r.kind == RunKind::Always && r.restarts > 0);
    died.filter_map(|r| {
        let about = vec![About {
            name: r.container.clone().unwrap_or_else(|| r.id.clone()),
            owner: r.owner.clone(),
            from: None,
            to: None,
        }];
        let times = match r.restarts {
            1 => "once".into(),
            2 => "twice".into(),
            n => format!("{n} times"),
        };
        let says = format!(
            "{} stopped and was started again, {times} so far.",
            about[0].name
        );
        Some(row(r.started_at?, says, about))
    })
    .chain(boot)
    .collect()
}

#[derive(Deserialize)]
struct Machine {
    id: String,
    hostname: String,
    approved_at: Option<String>,
    approved_by: Option<String>,
}
fn joined(m: Machine) -> Option<Happened> {
    Some(Happened {
        kind: HappenedKind::Computer,
        at: seconds(&m.approved_at?)?,
        ended_at: None,
        server: None,
        says: format!("{} joined.", m.hostname),
        went: Went::Done,
        why: None,
        who: m.approved_by.as_deref().map(who),
        about: vec![About {
            name: m.hostname,
            owner: None,
            from: None,
            to: None,
        }],
        id: Some(m.id),
    })
}

async fn computers() -> Result<Vec<Happened>, OpError> {
    let mut all = machines::with_reader(|r| {
        let mut all = vec![];
        r.machines(|image| {
            all.push(serde_json::from_str::<Machine>(image)?);
            Ok(())
        })
        .map_err(|_| OpError::Failed)?;
        Ok(all)
    })
    .await?;
    #[derive(Deserialize)]
    struct Phones {
        rows: Vec<Machine>,
    }
    let phones = machines::call(ApiRequest::PhonesList).await??;
    let phones: Phones = serde_json::from_str(phones.get()).map_err(|_| OpError::Failed)?;
    all.extend(phones.rows);
    Ok(all.into_iter().filter_map(joined).collect())
}

async fn booted() -> Option<i64> {
    let info = machines::call(ApiRequest::SystemInfo).await.ok()?.ok()?;
    let info: Value = serde_json::from_str(info.get()).ok()?;
    seconds(info["booted_at"].as_str()?)
}

/// The newest `limit` of `rows` and where the next page begins. Rows of one
/// second are never split between two pages.
fn page(mut rows: Vec<Happened>, limit: usize) -> (Vec<Happened>, Option<i64>) {
    rows.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.says.cmp(&b.says)));
    let Some(last) = rows.get(limit.saturating_sub(1)).map(|r| r.at) else {
        return (rows, None);
    };
    let end = rows.partition_point(|r| r.at >= last);
    let more = end < rows.len();
    rows.truncate(end);
    (rows, more.then_some(last))
}

pub(super) async fn list(ctx: &Context, ask: ActivityAsk) -> Activity {
    use HappenedKind as K;
    let before = ask.before.unwrap_or(i64::MAX);
    let limit = ask.limit.unwrap_or(50).clamp(1, MOST);
    let most = limit + SPARE;
    let server = crate::os::hostname().unwrap_or_default();
    let host = server.clone();
    let (kept, shipped, runs, computers, booted, own) = tokio::join!(
        machines::with_reader(move |r| r.activity(before, most as u32).map_err(|e| {
            tracing::warn!(error = %e, "what was done here was not read");
            OpError::Failed
        })),
        deploy::with_copy(move |c| {
            let named = |id: &str| Some(c.apps.iter().find(|a| a.id == id)?.name.clone());
            shipped(&c.ledger, named, before, most as i64, &host)
        }),
        runs::list(ctx),
        computers(),
        booted(),
        Ownership::read(ctx),
    );
    let mut unread = vec![];
    let mut rows = vec![];
    match kept {
        Ok(events) => rows.extend(events.into_iter().map(|e| stored(e, own.as_ref(), &server))),
        Err(_) => unread.extend([K::Update, K::Settings, K::Restart]),
    }
    match shipped {
        Ok(more) => rows.extend(more),
        Err(_) => unread.extend([K::Build, K::Deploy]),
    }
    match runs {
        Ok(runs) => rows.extend(restarted(&runs, booted, &server)),
        Err(_) if unread.contains(&K::Restart) => {}
        Err(_) => unread.push(K::Restart),
    }
    match computers {
        Ok(more) => rows.extend(more),
        Err(_) => unread.push(K::Computer),
    }
    rows.retain(|r| r.at < before);
    let (events, next) = page(rows, limit);
    Activity {
        checked_at: now(),
        events,
        next,
        unread,
    }
}

pub(super) fn list_entry(
    ctx: &Context,
    given: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move { output(&list(ctx, input(given)?).await) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_store::{apply_ops, Store};
    use serde_json::{json, value::to_raw_value};

    fn stored_row(state: &str, did: Did) -> Stored {
        Stored {
            at: 100,
            ended_at: Some(160),
            actor: "ana".into(),
            state: state.into(),
            did,
        }
    }
    fn update(state: &str, kind: &str, outcome: Value) -> Happened {
        let did = Did::Updated {
            kind: kind.into(),
            request: json!({"targets": [{"container": "web", "toTag": "2"}, {"container": "gone"}]}),
            outcome: Some(outcome).filter(|o| !o.is_null()),
        };
        stored(
            stored_row(state, did),
            Some(&runs::tests::ownership()),
            "box",
        )
    }

    #[test]
    fn an_actor_is_named_for_what_it_is() {
        let of = |actor| {
            let w = who(actor);
            (w.kind, w.name)
        };
        assert_eq!(of("ana"), (WhoKind::Person, "ana".into()));
        assert_eq!(of("mcp:helper"), (WhoKind::Token, "helper".into()));
        assert_eq!(
            of("node:ana's phone"),
            (WhoKind::Device, "ana's phone".into())
        );
        assert_eq!(of("app"), (WhoKind::Daedalus, "Daedalus".into()));
        // And an assistant with the group of tools it used.
        let through = |actor| who(actor).through;
        assert_eq!(through("mcp:helper").as_deref(), Some("server"));
        assert_eq!(of("mcp/sample:helper"), of("mcp:helper"));
        let sample = &crate::integrations::sample::INTEGRATION.declared().name;
        assert_eq!(through("mcp/sample:helper").as_ref(), Some(sample));
        assert_eq!(through("ana"), None);
    }

    #[test]
    fn an_update_says_what_moved_and_how_it_went() {
        let moves = json!({"state": "done", "phase": "complete", "commit": "abc1234", "moves": [
            {"container": "web", "fromTag": "1", "toTag": "2", "changed": true},
            {"container": "chat", "fromTag": "7", "toTag": "7", "changed": false}]});
        let done = update("applied", "image", moves);
        assert_eq!((done.went, &*done.says), (Went::Done, "Updated Web."));
        assert_eq!(done.id.as_deref(), Some("abc1234"));
        let [web] = &done.about[..] else { panic!() };
        assert_eq!(web.owner.as_ref().unwrap().id, "web");
        assert_eq!(
            (web.from.as_deref(), web.to.as_deref()),
            (Some("1"), Some("2"))
        );

        // Before its worker says anything, what was asked.
        let going = update("uncertain", "image", Value::Null);
        assert_eq!(going.says, "Updating Web and gone.");
        let failed = update(
            "cancelled",
            "engine",
            json!({"state": "failed", "error": "it did not build", "from": "a", "to": "b"}),
        );
        assert_eq!(
            (failed.went, &*failed.says),
            (Went::Failed, "The update of Daedalus failed.")
        );
        assert_eq!(failed.why.as_deref(), Some("it did not build"));
        let refused = update("cancelled", "tools", json!({"state": "refused"}));
        assert_eq!((refused.went, refused.why), (Went::Stopped, None));
        assert_eq!(refused.says, "The update of the tools did not start.");
        assert_eq!(update("lost", "version", Value::Null).went, Went::Unknown);
        let later = update(
            "applied",
            "version",
            json!({"phase": "reboot-required", "target": "web", "moves": [{"from": "1", "to": "2"}]}),
        );
        assert_eq!(
            later.says,
            "Updated Web. It takes effect when the home computer restarts."
        );
    }

    #[test]
    fn a_restart_was_asked_for_or_came_by_itself() {
        let did = || Did::Acted {
            unit: "podman-chat.service".into(),
        };
        let own = runs::tests::ownership();
        let asked = stored(stored_row("done", did()), Some(&own), "box");
        assert_eq!(asked.says, "Restarted chat.");
        assert_eq!(asked.who.unwrap().name, "ana");
        assert_eq!(
            stored(stored_row("", did()), None, "box").went,
            Went::Unknown
        );
    }

    #[test]
    fn a_build_and_the_deploy_it_led_to_name_the_same_person() {
        let build: BuildRow = serde_json::from_value(json!({
            "id": "b1", "appId": "n", "app": "notes", "lane": "main", "prNumber": null,
            "sha": "c".repeat(40), "strategy": "railpack", "resolvedStrategy": null,
            "publish": "live", "requestedBy": "webhook", "actor": "ana-codes",
            "deliveryId": null, "state": "succeeded", "phase": "", "error": null,
            "detected": null, "warnings": null, "facts": null, "checks": null,
            "digest": "sha256:aa", "imageRef": null, "sizeBytes": null, "timings": {},
            "checkRunId": null, "deploymentId": null, "reported": false,
            "createdAt": 10_000, "startedAt": 11_000, "updatedAt": 20_000,
        }))
        .unwrap();
        let mut ledger = Ledger::in_memory().unwrap();
        ledger.import_row(&build).unwrap();
        let deploy = |id: &str, digest: &str, result: &str, at| Deployment {
            id: id.into(),
            app_id: "n".into(),
            digest: digest.into(),
            previous_digest: None,
            result: result.into(),
            http_code: Some("502".into()),
            started_at: at,
            finished_at: at + 5_000,
            duration_ms: 5_000,
            revision: Some("c".repeat(40)),
            source_url: None,
            image_created_at: None,
        };
        ledger
            .insert_deployments(&[
                deploy("d1", "sha256:aa", "ok", 21_000),
                deploy("d2", "sha256:bb", "failed", 31_000),
            ])
            .unwrap();
        let named = |id: &str| (id == "n").then(|| "notes".to_owned());
        let rows = shipped(&ledger, named, 1_000, 9, "box").unwrap();
        let of = |id: &str| rows.iter().find(|r| r.id.as_deref() == Some(id)).unwrap();
        assert_eq!((of("b1").at, of("b1").ended_at), (10, Some(20)));
        assert_eq!(of("b1").says, "Built notes.");
        assert_eq!(of("b1").who, of("d1").who);
        assert_eq!(of("d1").who.as_ref().unwrap().kind, WhoKind::Github);
        assert_eq!(of("d2").who, Some(itself()));
        assert_eq!(of("d2").why.as_deref(), Some("It answered 502."));
        assert_eq!(shipped(&ledger, named, 21, 9, "box").unwrap().len(), 1);
    }

    #[test]
    fn a_page_never_splits_a_second() {
        let row = |at| Happened {
            at,
            ..restarted(
                &runs::RunList {
                    checked_at: 0,
                    runs: vec![],
                },
                Some(1),
                "box",
            )
            .remove(0)
        };
        let all = || [5, 3, 9, 3, 1].map(row).to_vec();
        let times = |rows: &[Happened]| rows.iter().map(|r| r.at).collect::<Vec<_>>();
        let (first, next) = page(all(), 3);
        assert_eq!((times(&first), next), (vec![9, 5, 3, 3], Some(3)));
        assert_eq!(page(all(), 5).1, None);
        assert_eq!(page(vec![], 5).1, None);
    }

    #[tokio::test]
    async fn one_list_and_the_parts_that_did_not_answer() {
        let dir = std::env::temp_dir().join(format!("web-activity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("store.db");
        let mut store = Store::open(&file).unwrap();
        store.begin_machines().unwrap();
        let id = "0123456789abcdef";
        store.apply_op_intent(id, &[1; 32], "base", "ana").unwrap();
        store
            .apply_op_settle(id, apply_ops::State::Applied, Some("abc1234"))
            .unwrap();
        let ctx = Context::configured();
        let fake = machines::Fake {
            store: file,
            vendor: Box::new(|_| unreachable!()),
            answer: Box::new(|q| {
                Ok(to_raw_value(&match q {
                    ApiRequest::PhonesList => json!({"rows": [{"id": "p", "hostname": "phone",
                        "approved_at": "2026-01-02T03:04:05+00:00", "approved_by": "ana"}]}),
                    ApiRequest::SystemInfo => json!({"booted_at": "2026-01-01T00:00:00Z"}),
                    _ => unreachable!(),
                })
                .unwrap())
            }),
        };
        machines::FAKE
            .scope(fake, async {
                let ask = |v| serde_json::from_value::<ActivityAsk>(v).unwrap();
                let all = list(&ctx, ask(json!({}))).await;
                let says: Vec<&str> = all.events.iter().map(|e| &*e.says).collect();
                assert_eq!(says, ["Settings applied.", "phone joined."]);
                // No deploy records and no init system answer here.
                use HappenedKind as K;
                assert_eq!(all.unread, [K::Build, K::Deploy, K::Restart]);
                let first = list(&ctx, ask(json!({"limit": 1}))).await;
                let next = first.next.unwrap();
                assert_eq!(
                    list(&ctx, ask(json!({"before": next}))).await.events.len(),
                    1
                );
            })
            .await;
        assert!(serde_json::from_value::<ActivityAsk>(json!({"x": 1})).is_err());
        // Windows deletes no open file.
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
