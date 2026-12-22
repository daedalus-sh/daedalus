//! Each write as the plan it sends the controller: the requests in order,
//! recorded from a fake API, and the tool's answer. Refusals send nothing.
use super::super::super::machine_writes::{Grant, GRANT};
use super::super::super::machines::{Fake, FAKE};
use super::super::super::operations::Context;
use super::super::{pretty, Content, Tool};
use super::*;
use crate::api::wire::ApiRequest;
use crate::ipc::rpc::{ApiError, ErrorCode};
use serde_json::{json, value::to_raw_value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex as Shared},
};

/// One request, as the plan names it.
fn describe(q: &ApiRequest) -> String {
    match q {
        ApiRequest::RootRun(r) => format!(
            "root.run {} detach={:?} {}",
            r.verb,
            r.detach,
            r.payload.clone().unwrap_or_default()
        ),
        ApiRequest::RootFollow(f) => format!("root.follow {}", f.run),
        ApiRequest::ApplyRun(a) => format!("apply.run {} {}", a.actor, a.digest),
        ApiRequest::UpdatesQueueRead => "updates.queue.read".into(),
        ApiRequest::UpdatesQueueWrite(w) => {
            format!("updates.queue.write {} {} {}", w.expected, w.actor, w.queue)
        }
        ApiRequest::UpdatesQueueRun(r) => format!("updates.queue.run {} {}", r.actor, r.sha256),
        other => panic!("unexpected request {other:?}"),
    }
}

struct Box_ {
    dir: PathBuf,
    ctx: Context,
    env: HashMap<&'static str, String>,
}
fn tree() -> Box_ {
    let dir = std::env::temp_dir().join(crate::util::mint_id());
    for sub in ["export", "verbs", "site"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    let mut ctx = Context::configured();
    ctx.export = Some(dir.join("export"));
    let env = HashMap::from([
        (
            "DAEDALUS_MCP_VERBS",
            dir.join("verbs").display().to_string(),
        ),
        (
            "DAEDALUS_CONTROLLER_SITE",
            dir.join("site").display().to_string(),
        ),
        ("DAEDALUS_DEPLOY_GENERATION", "rust".to_owned()),
    ]);
    Box_ { dir, ctx, env }
}
impl Box_ {
    fn export(&self, name: &str, schema: u32, data: serde_json::Value) {
        let doc = json!({"daedalusExport":1,"schemaVersion":schema,"data":data});
        std::fs::write(
            self.dir.join("export").join(format!("{name}.json")),
            doc.to_string(),
        )
        .unwrap();
    }
    fn status(&self, verb: &str, doc: serde_json::Value) {
        std::fs::write(
            self.dir.join("verbs").join(format!("{verb}-status.json")),
            doc.to_string(),
        )
        .unwrap();
    }
    fn site(&self, doc: serde_json::Value) {
        std::fs::write(self.dir.join("site").join("site.json"), doc.to_string()).unwrap();
    }
}
impl Drop for Box_ {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

type Reply = Result<serde_json::Value, ApiError>;

/// Run `tool` as a write token labelled `claude` (or a read token when
/// `write` is false), against `answer`; the outcome and the plan.
async fn run(
    b: &Box_,
    tool: Tool,
    args: serde_json::Value,
    write: bool,
    answer: impl Fn(&ApiRequest) -> Reply + Send + Sync + 'static,
) -> (Result<Outcome, OpError>, Vec<String>) {
    let plan = Arc::new(Shared::new(Vec::new()));
    let seen = plan.clone();
    let fake = Fake {
        store: b.dir.join("absent.sqlite"),
        vendor: Box::new(|_| None),
        answer: Box::new(move |q| {
            seen.lock().unwrap().push(describe(q));
            answer(q).map(|v| to_raw_value(&v).unwrap())
        }),
    };
    let args = reports::parse(&args.to_string()).unwrap();
    let grant = Grant::own(Some("mcp:claude".into()), "nonce");
    let out = ENV
        .scope(
            b.env.clone(),
            FAKE.scope(fake, GRANT.scope(grant, tool(&b.ctx, args, write))),
        )
        .await;
    let plan = plan.lock().unwrap().clone();
    (out, plan)
}
fn nothing(_: &ApiRequest) -> Reply {
    panic!("a refusal sends nothing")
}
fn said(out: &Result<Outcome, OpError>) -> (bool, String) {
    let out = out.as_ref().expect("an answer");
    let Content::Text(t) = &out.content[0] else {
        panic!("text")
    };
    (out.error, t.clone())
}
fn started(run: &str) -> Reply {
    Ok(json!({"run":run,"verb":"x","outcome":null,"detail":""}))
}

// ── the pure steps ──────────────────────────────────────────────────────────

#[test]
fn ceremonies_and_moves_word_as_the_app_does() {
    let pin = |ceremony: Option<&str>, major: Option<&str>| Pin {
        tag: "v1.4.0".into(),
        ceremony: ceremony.map(Into::into),
        major: major.map(Into::into),
    };
    assert_eq!(
        ceremony_for(&pin(Some("bounces pg"), None), None).as_deref(),
        Some("bounces pg")
    );
    assert_eq!(
        ceremony_for(&pin(None, Some("migrates")), Some("v2.0.0")).as_deref(),
        Some("migrates")
    );
    assert_eq!(
        ceremony_for(&pin(None, Some("migrates")), Some("1.9.0")),
        None
    );
    assert_eq!(
        ceremony_for(&pin(None, Some("migrates")), Some("v1.4.0")),
        None
    );
    assert_eq!(ceremony_for(&pin(None, Some("migrates")), None), None);
    assert_eq!(
        ceremony_for(&pin(None, Some("migrates")), Some("latest")),
        None
    );
    assert!(armed("pg", "  pg\u{a0}"));
    assert!(!armed("pg", "PG"));
    assert_eq!(js_trim("\u{feff}\u{2028} x \u{3000}"), "x");

    let moves = vec![
        ("1.21.4".to_owned(), Some("120".to_owned())),
        ("1.21.4".to_owned(), Some("121".to_owned())),
        ("2.0.10".to_owned(), None),
    ];
    assert_eq!(
        pick_move(&moves, "1.21.4", None).unwrap().1.as_deref(),
        Some("120")
    );
    assert_eq!(
        pick_move(&moves, "1.21.4", Some("121"))
            .unwrap()
            .1
            .as_deref(),
        Some("121")
    );
    assert_eq!(
        pick_move(&moves, "1.21.4", Some("9")).unwrap_err(),
        "1.21.4 build 9 is not one of the offered moves: 1.21.4 build 120, 1.21.4 build 121, 2.0.10"
    );
    assert_eq!(
        pick_move(&[], "1", None).unwrap_err(),
        "there is nothing newer to move to"
    );
    assert!(pin_value("1.21.4") && pin_value("a+b_c-d"));
    assert!(!pin_value("") && !pin_value("a b") && !pin_value(&"x".repeat(65)));

    assert_eq!(error_text("first\nsecond"), "first");
    assert_eq!(error_text(&"é".repeat(400)).chars().count(), 300);
}

#[test]
fn a_start_reads_the_helper_as_root_start_does() {
    let raw = |v: serde_json::Value| to_raw_value(&v).unwrap();
    assert_eq!(
        super::started("v", &raw(json!({"run":"r","outcome":null}))),
        Ok("r".into())
    );
    assert_eq!(
        super::started(
            "v",
            &raw(json!({"run":"r","outcome":"refused","detail":""}))
        ),
        Err(("busy", "the v was refused".into()))
    );
    assert_eq!(
        super::started(
            "v",
            &raw(json!({"run":"r","outcome":"failed","detail":"no unit"}))
        ),
        Err(("unavailable", "no unit".into()))
    );
    let ran = |v: serde_json::Value| applied(&reports::parse(&v.to_string()).unwrap()).tool();
    let o = ran(json!({"outcome":"busy","id":null,"reason":"an apply is running"}));
    let Content::Text(text) = &o.content[0] else {
        panic!()
    };
    assert!(o.error);
    assert_eq!(text, "busy: an apply is running");
    let o = ran(json!({"outcome":"started","id":null,"changed":[],"reason":""}));
    assert!(o.error);
}

#[test]
fn images_decode_as_the_export_writes_them() {
    let d = json!({
        "pins": {"pg": {"tag":"17.2","ceremony":"bounces every app","majorCeremony":null,"lockstep":[]},
                 "immich-server": {"tag":"v1.2","ceremony":null,"majorCeremony":"migrates","lockstep":["immich-ml"]}},
        "manual": {"factorio": {"tag":"2.0","updatable":true,"ceremony":null,"majorCeremony":null},
                   "zfs": {"tag":null,"updatable":true}}
    });
    let images = decode_images(Some(&d)).unwrap();
    assert_eq!(images.pins.len(), 2);
    assert_eq!(
        images.ceremony_pin("pg").unwrap().ceremony.as_deref(),
        Some("bounces every app")
    );
    assert!(
        images.ceremony_pin("zfs").is_none(),
        "a manual pin with no tag has no ceremony"
    );
    assert!(images.ceremony_pin("factorio").is_some());
    assert!(decode_images(Some(&json!({"pins":{"x":{"tag":1}}}))).is_none());
}

// ── the refusals: a read grant, a grant that is not a token's ───────────────

#[tokio::test]
async fn a_read_token_and_a_foreign_grant_change_nothing() {
    let b = tree();
    let tools: [(Tool, serde_json::Value); 9] = [
        (apply, json!({"digest":"ab12"})),
        (image, json!({"targets":[{"container":"pg"}]})),
        (queue_add, json!({"container":"pg"})),
        (queue_remove, json!({"container":"pg"})),
        (queue_clear, json!({})),
        (queue_run, json!({})),
        (
            version,
            json!({"game":"factorio","version":"2","confirm":"factorio"}),
        ),
        (engine, json!({})),
        (claude_code, json!({})),
    ];
    for (tool, args) in &tools {
        let (out, plan) = run(&b, *tool, args.clone(), false, nothing).await;
        assert!(matches!(out, Err(OpError::Failed)));
        assert!(plan.is_empty());
    }
    // A grant whose actor is not `mcp:<label>` (the browser's) is refused.
    for (tool, args) in tools {
        let fake = Fake {
            store: b.dir.join("absent"),
            vendor: Box::new(|_| None),
            answer: Box::new(|_| panic!("nothing is sent")),
        };
        let args = reports::parse(&args.to_string()).unwrap();
        let out = ENV
            .scope(
                b.env.clone(),
                FAKE.scope(
                    fake,
                    GRANT.scope(
                        Grant::own(Some("operator".into()), "n"),
                        tool(&b.ctx, args, true),
                    ),
                ),
            )
            .await;
        assert!(matches!(out, Err(OpError::Failed)));
    }
}

// ── apply ───────────────────────────────────────────────────────────────────

#[tokio::test]
async fn apply_runs_the_controller_apply_and_answers_its_changes() {
    let b = tree();
    // No controller Apply in the registry: refused, nothing sent.
    let (out, plan) = run(&b, apply, json!({"digest":"ab12"}), true, nothing).await;
    assert_eq!(
        said(&out),
        (
            true,
            "unavailable: The deployment registry requires controller Apply.".into()
        )
    );
    assert!(plan.is_empty());

    b.export("apply", 1, json!({"owner":"rust"}));
    b.status(
        "apply",
        json!({"id":"a1","state":"running","phase":"build"}),
    );
    let (out, plan) = run(&b, apply, json!({"digest":"ab12"}), true, |q| match q {
        // run_ended asks whether the run is still going: it is.
        ApiRequest::RootFollow(_) => Ok(json!({"run":{"outcome":null,"detail":""}})),
        _ => panic!("busy sends nothing more"),
    })
    .await;
    let _ = plan;
    assert_eq!(
        said(&out),
        (true, "busy: an apply is already running (build)".into())
    );

    b.status("apply", json!({"state":"done"}));
    let (out, plan) = run(&b, apply, json!({"digest":"ab12"}), true, |q| match q {
        ApiRequest::ApplyRun(_) => Ok(json!({"outcome":"started","id":"a2","operation":"op",
            "changed":[{"kind":"site","path":"site/site.json"}],"reason":""})),
        _ => panic!(),
    })
    .await;
    assert_eq!(plan, ["apply.run mcp:claude ab12"]);
    assert_eq!(
        said(&out),
        (false, "{\n  \"id\": \"a2\",\n  \"changed\": [\n    {\n      \"kind\": \"site\",\n      \"path\": \"site/site.json\"\n    }\n  ]\n}".into())
    );

    // The plan moved since the preview: the new list and its digest.
    let (out, plan) = run(&b, apply, json!({"digest":"ab12"}), true, |q| match q {
        ApiRequest::ApplyRun(_) => Ok(json!({"outcome":"changed","id":null,"operation":null,
            "changed":[{"name":"site","fields":["mail.sender"]}],"digest":"cd34","reason":"It moved."})),
        _ => panic!(),
    })
    .await;
    assert_eq!(plan, ["apply.run mcp:claude ab12"]);
    let (error, said) = said(&out);
    assert!(error);
    let (reason, now) = said.split_once('\n').unwrap();
    assert_eq!(reason, "changed: It moved.");
    let now: serde_json::Value = serde_json::from_str(now).unwrap();
    assert_eq!(
        now,
        json!({"changed":[{"name":"site","fields":["mail.sender"]}],"digest":"cd34"})
    );
    // No digest: refused before anything is asked.
    let (out, plan) = run(&b, apply, json!({}), true, nothing).await;
    assert!(matches!(out, Err(OpError::Failed)) && plan.is_empty());

    // The legacy Apply is the app's: not this door.
    let mut legacy = tree();
    legacy.env.remove("DAEDALUS_DEPLOY_GENERATION");
    let (out, _) = run(&legacy, apply, json!({"digest":"ab12"}), true, nothing).await;
    assert!(matches!(out, Err(OpError::Failed)));
}

// ── image.update ────────────────────────────────────────────────────────────

#[tokio::test]
async fn an_image_update_checks_then_starts_the_verb() {
    let b = tree();
    b.export("images", 2, json!({
        "pins": {"pg": {"tag":"17.2","ceremony":"bounces every app","majorCeremony":null},
                 "immich-server": {"tag":"v1.2","ceremony":null,"majorCeremony":"migrates its database"}}
    }));
    let (out, _) = run(
        &b,
        image,
        json!({"targets":[{"container":"pg"},{"container":"pg"}]}),
        true,
        nothing,
    )
    .await;
    assert_eq!(
        said(&out),
        (true, "refused: pg is in this request twice".into())
    );
    let (out, _) = run(&b, image, json!({"targets":[]}), true, nothing).await;
    assert_eq!(said(&out), (true, "refused: no container named".into()));
    let (out, _) = run(
        &b,
        image,
        json!({"targets":[{"container":"pg"}]}),
        true,
        nothing,
    )
    .await;
    assert_eq!(
        said(&out),
        (
            true,
            "refused: Updating pg bounces every app. Pass confirm: \"pg\" to proceed.".into()
        )
    );
    let (out, _) = run(
        &b,
        image,
        json!({"targets":[{"container":"immich-server","toTag":"v2.0"}]}),
        true,
        nothing,
    )
    .await;
    assert_eq!(
        said(&out),
        (true, "refused: Updating immich-server migrates its database. Pass confirm: \"immich-server\" to proceed.".into())
    );

    let (out, plan) = run(
        &b,
        image,
        json!({"targets":[{"container":"pg"},{"container":"immich-server","toTag":"v1.3"}],"confirm":" pg "}),
        true,
        |_| started("u1"),
    )
    .await;
    assert_eq!(
        plan,
        [
            r#"root.run image-update detach=Some(true) {"targets":[{"container":"pg"},{"container":"immich-server","toTag":"v1.3"}],"actor":"mcp:claude"}"#
        ]
    );
    assert_eq!(
        said(&out).1,
        pretty(&reports::parse(r#"{"id":"u1","targets":[{"container":"pg","toTag":null},{"container":"immich-server","toTag":"v1.3"}]}"#).unwrap())
    );

    // The helper refuses a second run: the flow's busy.
    let (out, _) = run(
        &b,
        image,
        json!({"targets":[{"container":"immich-server"}]}),
        true,
        |_| Ok(json!({"run":"x","outcome":"refused","detail":"image-update is already running"})),
    )
    .await;
    assert_eq!(
        said(&out),
        (true, "busy: image-update is already running".into())
    );
    // A controller error is the start's unavailable, first line only.
    let (out, _) = run(
        &b,
        image,
        json!({"targets":[{"container":"immich-server"}]}),
        true,
        |_| {
            Err(ApiError {
                code: ErrorCode::Internal,
                msg: "root helper down\nstack".into(),
                supported: None,
            })
        },
    )
    .await;
    assert_eq!(said(&out), (true, "unavailable: root helper down".into()));

    b.status(
        "image-update",
        json!({"id":"u0","state":"running","phase":"build","targets":["pg","immich-server"]}),
    );
    let (out, _) = run(
        &b,
        image,
        json!({"targets":[{"container":"immich-server"}]}),
        true,
        |q| match q {
            ApiRequest::RootFollow(_) => Ok(json!({"run":{"outcome":null,"detail":""}})),
            _ => panic!(),
        },
    )
    .await;
    assert_eq!(
        said(&out),
        (
            true,
            "busy: an update of 2 containers is already running (build)".into()
        )
    );
}

// ── the queue ───────────────────────────────────────────────────────────────

fn held(queue: &str, revision: i64) -> Reply {
    let sha =
        (queue != "[]").then(|| daedalus_controller_core::nodes_file::sha256_hex(queue.as_bytes()));
    Ok(
        json!({"owner":"rust","paused":false,"generation":2,"revision":revision,"queue":queue,"sha256":sha}),
    )
}

#[tokio::test]
async fn the_queue_writes_through_the_store_and_retries_a_conflict() {
    let b = tree();
    b.export("updates", 1, json!({"queue":"store"}));
    b.export("images", 2, json!({
        "pins": {"pg": {"tag":"17.2","ceremony":"bounces every app","majorCeremony":null,"lockstep":[]},
                 "immich-server": {"tag":"v1.2","ceremony":null,"majorCeremony":null,"lockstep":["immich-ml"]}},
        "manual": {"zfs": {"tag":null,"updatable":true}, "factorio": {"tag":"2.0","updatable":false}}
    }));
    let reads = Arc::new(Shared::new(0));
    let r = reads.clone();
    let (out, plan) = run(
        &b,
        queue_add,
        json!({"container":"pg","toTag":"17.3","confirm":"pg"}),
        true,
        move |q| match q {
            ApiRequest::UpdatesQueueRead => {
                *r.lock().unwrap() += 1;
                held("[]", 4)
            }
            ApiRequest::UpdatesQueueWrite(w) if w.expected == 4 && *reads.lock().unwrap() < 3 => {
                Ok(json!({"outcome":"conflict","revision":5}))
            }
            ApiRequest::UpdatesQueueWrite(_) => Ok(json!({"outcome":"written","revision":5})),
            _ => panic!(),
        },
    )
    .await;
    let item = r#"[{"container":"pg","toTag":"17.3","tag":"17.2","lockstep":[],"ceremony":"bounces every app","typed":"pg"}]"#;
    assert_eq!(
        plan,
        [
            "updates.queue.read".to_owned(),
            "updates.queue.read".into(),
            format!("updates.queue.write 4 app {item}"),
            "updates.queue.read".into(),
            format!("updates.queue.write 4 app {item}"),
        ]
    );
    assert_eq!(said(&out), (false, pretty(&reports::parse(item).unwrap())));

    for (container, why) in [
        ("nope", "nope has no pin on System › Updates."),
        ("zfs", "zfs is moved by hand, not from the queue."),
        ("factorio", "factorio is moved by hand, not from the queue."),
        ("immich-ml", "immich-ml has no pin on System › Updates."),
    ] {
        let (out, plan) = run(&b, queue_add, json!({"container":container}), true, |_| {
            held("[]", 1)
        })
        .await;
        assert_eq!(said(&out), (true, why.into()));
        assert_eq!(plan, ["updates.queue.read"]);
    }
    let queued = r#"[{"container":"immich-server","toTag":null,"tag":"v1.2","lockstep":["immich-ml"],"ceremony":null,"typed":""}]"#;
    b.export(
        "images",
        2,
        json!({"pins": {"immich-ml": {"tag":"v1.2","ceremony":null,"majorCeremony":null}}}),
    );
    let (out, _) = run(
        &b,
        queue_add,
        json!({"container":"immich-ml"}),
        true,
        move |_| held(queued, 1),
    )
    .await;
    assert_eq!(
        said(&out),
        (true, "immich-ml already moves with immich-server.".into())
    );

    // The store gave the queue up, mid-write.
    let (out, _) = run(&b, queue_clear, json!({}), true, |q| match q {
        ApiRequest::UpdatesQueueRead => held(queued, 2),
        _ => Ok(json!({"outcome":"not_owner","revision":2})),
    })
    .await;
    assert_eq!(said(&out).1, "The update queue is moving between the app and the controller (the store gave the queue up); try again in a moment.");
    // Five conflicts in a row.
    let (out, plan) = run(
        &b,
        queue_remove,
        json!({"container":"immich-server"}),
        true,
        |q| match q {
            ApiRequest::UpdatesQueueRead => held(queued, 2),
            _ => Ok(json!({"outcome":"conflict","revision":3})),
        },
    )
    .await;
    assert_eq!(said(&out).1, "The update queue is moving between the app and the controller (the queue kept changing under this write); try again in a moment.");
    assert_eq!(plan.len(), 10);
    assert_eq!(plan[1], "updates.queue.write 2 app []");
    // A legacy store is moving too, and nothing is written.
    let (out, plan) = run(&b, queue_clear, json!({}), true, |_| {
        Ok(json!({"owner":"legacy","paused":false,"generation":1,"revision":0,"queue":null,"sha256":null}))
    })
    .await;
    assert_eq!(said(&out).1, "The update queue is moving between the app and the controller (the store is legacy); try again in a moment.");
    assert_eq!(plan, ["updates.queue.read"]);
    // The setting's queue is the app's alone.
    b.export("updates", 1, json!({"queue":"settings"}));
    let (out, _) = run(&b, queue_clear, json!({}), true, nothing).await;
    assert!(matches!(out, Err(OpError::Failed)));
}

#[tokio::test]
async fn running_the_queue_starts_its_digest() {
    let b = tree();
    b.export("updates", 1, json!({"queue":"store"}));
    b.export(
        "images",
        2,
        json!({"pins": {"pg": {"tag":"17.2","ceremony":"bounces every app","majorCeremony":null}}}),
    );
    let (out, plan) = run(&b, queue_run, json!({}), true, |_| held("[]", 1)).await;
    assert_eq!(said(&out), (true, "The queue is empty.".into()));
    assert_eq!(plan, ["updates.queue.read"]);
    let (out, _) = run(&b, queue_run, json!({}), true, |_| {
        Ok(json!({"owner":"rust","paused":true,"generation":2,"revision":1,"queue":"[]","sha256":null}))
    })
    .await;
    assert_eq!(
        said(&out),
        (
            true,
            "refused: The queue changed. Refresh and review the pins again.".into()
        )
    );

    let untyped = r#"[{"container":"pg","toTag":"17.3","tag":"17.2","lockstep":[],"ceremony":"bounces every app","typed":""}]"#;
    let (out, _) = run(&b, queue_run, json!({}), true, move |_| held(untyped, 1)).await;
    assert_eq!(
        said(&out).1,
        "refused: Updating pg bounces every app. Pass confirm: \"pg\" to proceed."
    );
    let typed = r#"[{"container":"pg","toTag":"17.3","tag":"17.2","lockstep":[],"ceremony":"bounces every app","typed":"pg"}]"#;
    let sha = daedalus_controller_core::nodes_file::sha256_hex(typed.as_bytes());
    let (out, plan) = run(&b, queue_run, json!({}), true, move |q| match q {
        ApiRequest::UpdatesQueueRead => held(typed, 1),
        _ => started("q1"),
    })
    .await;
    assert_eq!(
        plan,
        [
            "updates.queue.read".to_owned(),
            format!("updates.queue.run mcp:claude {sha}")
        ]
    );
    assert_eq!(
        said(&out).1,
        pretty(
            &reports::parse(r#"{"id":"q1","targets":[{"container":"pg","toTag":"17.3"}]}"#)
                .unwrap()
        )
    );
}

// ── version.update, engine.update, claude_code.update ───────────────────────

#[tokio::test]
async fn a_game_update_needs_its_name_and_a_switched_on_server() {
    let b = tree();
    let (out, _) = run(
        &b,
        version,
        json!({"game":"factorio","version":"2.0.10","confirm":"Factorio"}),
        true,
        nothing,
    )
    .await;
    assert!(said(&out)
        .1
        .starts_with("type the game's name in confirm (\"factorio\"): the update restarts"));
    b.export("modules", 1, json!({"factorio":false,"minecraft":false}));
    let (out, _) = run(
        &b,
        version,
        json!({"game":"minecraft","version":"1.21","confirm":"minecraft"}),
        true,
        nothing,
    )
    .await;
    assert_eq!(
        said(&out),
        (true, "minecraft is not switched on on this box".into())
    );
}

#[tokio::test]
async fn the_pin_updates_refuse_an_override_and_a_running_engine() {
    let b = tree();
    let (out, plan) = run(&b, engine, json!({}), true, |_| started("e1")).await;
    assert_eq!(
        plan,
        [r#"root.run engine-update detach=Some(true) {"actor":"mcp:claude"}"#]
    );
    assert_eq!(said(&out), (false, "{\n  \"id\": \"e1\"\n}".into()));

    b.status(
        "engine-update",
        json!({"id":"e1","state":"running","phase":"lock"}),
    );
    let follow = |q: &ApiRequest| match q {
        ApiRequest::RootFollow(_) => Ok(json!({"run":{"outcome":null,"detail":""}})),
        _ => panic!(),
    };
    let (out, _) = run(&b, engine, json!({}), true, follow).await;
    assert_eq!(
        said(&out),
        (
            true,
            "busy: an engine update is already running (lock)".into()
        )
    );
    let (out, _) = run(&b, claude_code, json!({}), true, follow).await;
    assert_eq!(said(&out).1, "refused: an engine update is already running (lock) — this pin ends by asking for one, so wait for it to finish");

    std::fs::remove_file(b.dir.join("verbs").join("engine-update-status.json")).unwrap();
    let (out, plan) = run(&b, claude_code, json!({}), true, |_| started("c1")).await;
    assert_eq!(
        plan,
        [r#"root.run claude-code-update detach=Some(true) {"actor":"mcp:claude"}"#]
    );
    assert!(!said(&out).0);
    let _ = Path::new("");
}

#[tokio::test]
async fn an_engine_override_is_cleared_first() {
    let b = tree();
    let site = serde_json::from_str::<serde_json::Value>(include_str!(
        "../../../../../../example-host/site/site.json"
    ))
    .unwrap();
    let mut on = site.clone();
    on["developer"]["engineOverride"] = json!(true);
    if daedalus_controller_core::render::decodes(&on) {
        b.site(on);
        for tool in [engine as Tool, claude_code] {
            let (out, _) = run(&b, tool, json!({}), true, nothing).await;
            assert_eq!(said(&out).1, format!("refused: {OVERRIDE}"));
        }
    }
    b.site(site);
    let (_, plan) = run(&b, engine, json!({}), true, |_| started("e2")).await;
    assert_eq!(plan.len(), 1);
}

#[tokio::test]
async fn the_phone_s_actor_is_the_node_its_door_named() {
    let of = |a: Option<&str>| {
        GRANT.scope(Grant::own(a.map(str::to_owned), "r"), async {
            phone_actor()
        })
    };
    assert_eq!(
        of(Some("node:Test phone")).await.ok().as_deref(),
        Some("node:Test phone")
    );
    // An MCP token's actor, an empty name, or no actor at all runs nothing.
    for bad in [
        None,
        Some("mcp:claude"),
        Some("node:"),
        Some("node:  "),
        Some("Test phone"),
    ] {
        assert!(of(bad).await.is_err(), "{bad:?}");
    }
    // Outside a grant there is none.
    assert!(phone_actor().is_err());
}

#[test]
fn a_flow_is_worded_for_the_tools_as_before() {
    let words = |f: Flow| match f.tool().content.into_iter().next() {
        Some(Content::Text(t)) => t,
        _ => String::new(),
    };
    assert_eq!(
        words(Flow::refused("busy", "an apply is already running (build)")),
        "busy: an apply is already running (build)"
    );
    assert_eq!(
        words(Flow::Threw("The queue is empty.".into())),
        "The queue is empty."
    );
    assert_eq!(
        words(Flow::Controller("timeout".into(), "no answer".into())),
        "no answer"
    );
}
