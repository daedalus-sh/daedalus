//! Computers › Tools: the home's list of tools, how each stands on every
//! computer, the newest version of each, and what changes them. One read for
//! the page and the assistant, and one flow for every change to the list
//! (daedalus-updates `tools.rs`).
//!
//! A change names a tool there is a file for, a version and a computer, and
//! nothing else: no address, no command and no fingerprint comes from a page.
use super::{
    feeds, machines,
    mcp::{
        self, browser, status,
        tools::Run,
        writes::{self, Flow},
        Outcome,
    },
    operations::{ignored, output, Context, OpError, Reply},
    reports::{self, J},
};
use crate::api::wire::{ApiRequest, HomeTools, ToolCopyUpdate, ToolsReach};
use daedalus_queries::release::wire::Request;
use daedalus_tools::list::{Change, HOME};
use serde::Serialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, future::Future, pin::Pin};

type Entry<'a> = Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

#[derive(Serialize, Debug, Clone)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ToolsPage {
    #[serde(flatten)]
    pub home: HomeTools,
    /// Each tool's newest version, by id; one whose maker did not answer is
    /// missing.
    pub newest: BTreeMap<String, String>,
}

pub(super) async fn home() -> Result<HomeTools, OpError> {
    let raw = machines::call(ApiRequest::ToolsList)
        .await?
        .map_err(|_| OpError::Failed)?;
    serde_json::from_str(raw.get()).map_err(|_| OpError::Failed)
}

async fn newest(ctx: &Context) -> BTreeMap<String, String> {
    let Some(socket) = ctx.feeds.as_deref() else {
        return BTreeMap::new();
    };
    feeds::ask(socket, &Request::Tools)
        .await
        .unwrap_or_default()
}

pub(super) async fn page(ctx: &Context) -> Result<ToolsPage, OpError> {
    let (home, newest) = tokio::join!(home(), newest(ctx));
    Ok(ToolsPage {
        home: home?,
        newest,
    })
}

/// The tools on the list whose maker has a newer version: id, name, the
/// list's version, the newest.
pub(super) fn behind(p: &ToolsPage) -> Vec<[&str; 4]> {
    let row = |t| {
        let t: &crate::api::wire::HomeTool = t;
        let (has, new) = (t.version.as_deref()?, p.newest.get(&t.id)?);
        let newer = daedalus_tools::version::newer(new, has)?;
        newer.then_some([&*t.id, &*t.name, has, &**new])
    };
    p.home.tools.iter().filter_map(row).collect()
}

pub(super) fn page_entry(ctx: &Context, v: Value) -> Entry<'_> {
    ignored(v);
    Box::pin(async move { output(&page(ctx).await?) })
}

/// Start a change of the list. `Flow::Refused` before anything runs where it
/// could only fail.
async fn change(change: Change, actor: String) -> Result<Flow, OpError> {
    if let Err(e) = daedalus_updates::tools::check(&change) {
        return Ok(Flow::refused("refused", &e));
    }
    if let Change::Add { computer, tool, .. } = &change {
        let home = home().await?;
        let Some(c) = home.computers.iter().find(|c| c.id == *computer) else {
            return Ok(Flow::refused("refused", "no such computer"));
        };
        let system = c.report.as_ref().and_then(|r| r.system.as_ref());
        let built = |s: &String| {
            let t = home.tools.iter().find(|t| t.id == *tool);
            t.is_some_and(|t| t.systems.contains(s))
        };
        if computer != HOME && matches!(c.state, ToolsReach::Off | ToolsReach::Old) {
            let why = format!("{} does not let this home look after its tools", c.name);
            return Ok(Flow::refused("refused", &why));
        }
        if system.is_some_and(|s| !built(s)) {
            let why = format!("its maker has no build for {}", c.name);
            return Ok(Flow::refused("refused", &why));
        }
    }
    writes::tools_flow(json!({ "change": change, "actor": actor })).await
}

pub(super) fn change_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let asked: Change = serde_json::from_value(v).map_err(|_| OpError::Invalid)?;
        let actor = browser::writer("tools.change")?;
        browser::reply(&browser::outcome(change(asked, actor).await?)?)
    })
}

pub(super) fn copy_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let ask: ToolCopyUpdate = serde_json::from_value(v).map_err(|_| OpError::Invalid)?;
        browser::writer("tools.update_copy")?;
        output(
            &match machines::call(ApiRequest::ToolsUpdateCopy(ask)).await? {
                Ok(raw) => {
                    let sent: Value =
                        serde_json::from_str(raw.get()).map_err(|_| OpError::Failed)?;
                    json!({ "ok": true, "id": sent["request"] })
                }
                Err(e) => json!({ "ok": false, "code": "refused", "reason": e.msg }),
            },
        )
    })
}

/// The assistant's `tools.list`.
pub(super) fn list_tool(ctx: &Context, _: J, _: bool) -> Run<'_> {
    Box::pin(async move {
        let p = page(ctx).await?;
        let status = status::read(&status::dir()?, status::TOOLS).await;
        let mut doc = serde_json::to_value(&p).map_err(|_| OpError::Failed)?;
        doc["lastUpdate"] = serde_json::from_str(&reports::stringify(Some(&status)))
            .map_err(|_| OpError::Failed)?;
        let doc = reports::parse(&doc.to_string()).ok_or(OpError::Failed)?;
        Ok(Outcome::value(&doc))
    })
}

/// The assistant's `tools.update`: one tool, to `version` or the newest,
/// everywhere it is.
pub(super) fn update_tool(ctx: &Context, args: J, write: bool) -> Run<'_> {
    Box::pin(async move {
        let actor = writes::writer("tools.update", write)?;
        let arg = |k: &str| mcp::text(mcp::get(&args, k));
        let Some(tool) = arg("tool") else {
            return Err(OpError::Invalid);
        };
        let version = match arg("version") {
            Some(v) => v,
            None => match newest(ctx).await.remove(&tool) {
                Some(v) => v,
                None => {
                    return Ok(Outcome::refuse(
                        "refused: its newest version is not known now, name one",
                    ))
                }
            },
        };
        let tools = BTreeMap::from([(tool, version)]);
        change(Change::Update { tools }, actor)
            .await
            .map(Flow::tool)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::wire::{HomeTool, ToolComputer};
    use serde_json::value::to_raw_value;

    /// A home and one laptop, whose agent is `state`.
    fn answer(q: &ApiRequest, state: ToolsReach) -> Value {
        match q {
            ApiRequest::ToolsList => {
                let computer = |id: &str, name: &str, state| ToolComputer {
                    id: id.into(),
                    name: name.into(),
                    os: None,
                    state,
                    report: None,
                };
                let tool = HomeTool {
                    id: "codex".into(),
                    name: "Codex".into(),
                    command: "codex".into(),
                    notes: String::new(),
                    systems: vec!["linux-x64".into()],
                    version: None,
                    before: None,
                    computers: BTreeMap::new(),
                };
                serde_json::to_value(HomeTools {
                    problem: None,
                    tools: vec![tool],
                    computers: vec![
                        computer(HOME, "home", ToolsReach::Here),
                        computer("0123456789abcdef", "laptop", state),
                    ],
                })
                .unwrap()
            }
            ApiRequest::RootRun(r) => {
                assert_eq!(r.verb, "tools-update");
                json!({"run": "t1", "verb": "tools-update", "outcome": null, "detail": ""})
            }
            q => panic!("{q:?}"),
        }
    }

    async fn asked(change: Value, state: ToolsReach) -> String {
        let dir = std::env::temp_dir().join(crate::util::mint_id());
        std::fs::create_dir_all(dir.join("verbs")).unwrap();
        let fake = machines::Fake {
            store: dir.join("absent"),
            vendor: Box::new(|_| None),
            answer: Box::new(move |q| Ok(to_raw_value(&answer(q, state)).unwrap())),
        };
        let env = [
            ("DAEDALUS_MCP_VERBS", "verbs"),
            ("DAEDALUS_CONTROLLER_SITE", "site"),
        ]
        .map(|(k, d)| (k, dir.join(d).display().to_string()))
        .into();
        let change = serde_json::from_value(change).unwrap();
        let run = super::change(change, "ana".into());
        let flow = writes::ENV
            .scope(env, machines::FAKE.scope(fake, run))
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(dir);
        reports::stringify(Some(&browser::outcome(flow).unwrap()))
    }

    #[tokio::test]
    async fn a_change_names_what_there_is_a_file_for_and_a_computer_of_this_home() {
        let add = |computer: &str| json!({"do": "add", "tool": "codex", "computer": computer, "version": "1.2.3"});
        let here = ToolsReach::Here;
        assert_eq!(asked(add(HOME), here).await, r#"{"ok":true,"id":"t1"}"#);
        assert_eq!(
            asked(add("0123456789abcdef"), here).await,
            r#"{"ok":true,"id":"t1"}"#
        );
        // Asleep, it follows when it wakes.
        assert!(asked(add("0123456789abcdef"), ToolsReach::Away)
            .await
            .contains("\"ok\":true"));
        for state in [ToolsReach::Off, ToolsReach::Old] {
            let said = asked(add("0123456789abcdef"), state).await;
            assert!(said.contains("laptop does not let this home"), "{said}");
        }
        for (change, why) in [
            (add("fedcba9876543210"), "no such computer"),
            (
                json!({"do": "update", "tools": {"curl": "1.0.0"}}),
                "no file for a tool named",
            ),
            (
                json!({"do": "update", "tools": {"codex": "../1"}}),
                "is not a version",
            ),
        ] {
            let said = asked(change, here).await;
            assert!(
                said.contains("\"ok\":false") && said.contains(why),
                "{said}"
            );
        }
        // No word of an address or a fingerprint is even understood.
        let foreign = json!({"do": "back", "tool": "codex", "url": "https://example.org"});
        assert!(serde_json::from_value::<Change>(foreign).is_err());
    }
}
