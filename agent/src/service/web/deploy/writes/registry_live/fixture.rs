//! Invoke with deploy/tests/registry-writer.sh only. Local mock helper only, no reader.
use super::*;
use crate::{
    controller::api::Api,
    core::{config::Config, facts::Facts, shared::Shared, state::State},
    service::web::{
        machine_writes::{Grant, GRANT},
        machines, operations,
    },
    util::Shutdown,
};
use daedalus_store::{
    ownership::{Executor, Fence},
    Store,
};
use serde_json::json;
use std::sync::Arc;

async fn call(id: &str, key: &str, input: Value) -> Reply {
    let ctx = operations::Context::configured();
    GRANT
        .scope(
            Grant::own(Some("fixture".into()), key),
            operations::handler(id).unwrap()(&ctx, input),
        )
        .await
}

#[tokio::test]
#[ignore = "isolated controller created by registry-writer.sh"]
async fn owned_registry_writes() -> Result<()> {
    let dir = files::path("DAEDALUS_TEST_REGISTRY").context("fixture path")?;
    assert_eq!(dir.parent(), Some(Path::new("/tmp")));
    assert_eq!(dir.canonicalize()?, dir);
    assert!(dir
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("registry-writer."));
    for (key, rel) in [
        ("DAEDALUS_CONTROLLER_STORE", "test.sqlite"),
        ("DAEDALUS_CONTROLLER_SITE", "site"),
        ("DAEDALUS_DEPLOY_SITE_LOCK", "site.lock"),
        ("DAEDALUS_CONTROLLER_EXPORT", "export"),
        ("DAEDALUS_DEPLOY_VERBS", "verbs"),
    ] {
        assert_eq!(files::path(key), Some(dir.join(rel)));
    }
    assert!(std::env::var_os("DAEDALUS_DEPLOY_READER").is_none());
    let sock = dir.join("fixture.sock");
    let cfg: Config = toml::from_str(&format!(
        "mode=\"controller\"\n[controller]\nroot_socket={sock:?}"
    ))?;

    let shared = Arc::new(Shared::new(
        cfg.role(),
        Facts::default(),
        State::default(),
        cfg.initial_policy(),
        Shutdown::new(),
    ));
    let api = Arc::new(Api::new(shared, &cfg));
    for verb in ["deploy", "task-run", "workspace-clone", "secret-set"] {
        let req = crate::ipc::rpc::Request {
            id: 1,
            m: "root.run".into(),
            p: json!({"verb":verb}),
        }
        .typed()
        .unwrap();
        let error = api.call(req).unwrap_err();
        assert_eq!(error.code, crate::ipc::rpc::ErrorCode::Unavailable);
        assert_eq!(error.msg, "the deployment writer owns this verb");
    }
    machines::provide(Some(api));
    let path = dir.join("test.sqlite");
    let fence = Fence {
        family: "deploy",
        epoch: "fixture",
        generation: 2,
        executor: Executor::Rust,
    };
    let mut ledger = Ledger::open_owned(&path, fence)?;
    assert!(ledger.owned_apps()?.is_empty());
    let record = |name: &str| json!({"app":{"name":name,"stage":"lab","description":"sample","postgres":false,"objectStorage":false,"litellm":false,"prometheus":false}});
    let create = "registry.create_app";
    let save = "registry.save_app";
    let retry = "registry.retry_app_setup";
    let delete = "registry.delete_app";
    assert!(call(create, "reserved", record("reserved")).await.is_err());
    assert!(call(create, "taken", record("taken")).await.is_err());
    let created = call(create, "create", record(" Demo ")).await.unwrap();
    let answer: Value = serde_json::from_str(created.get())?;
    assert_eq!(answer["name"], "demo");
    assert_eq!(answer["link"]["ok"], false);
    assert!(answer.get("value").is_none());
    assert!(ledger.owned_apps()?[0].awaiting_image);
    assert!(call(create, "create", record(" Demo ")).await.is_err());
    let edit = |patch: Value| json!({"name":"demo","patch":patch});
    let env = json!([{"key":"DEMO_LOCALE","value":"en","note":"language"}]);
    let tasks = json!([{"id":"cleanup","schedule":"*-*-* 03:17:00","command":["cleanup","--quiet"],"timeoutSec":60}]);
    let input = edit(json!({"env":env,"tasks":tasks,"description":"after"}));
    let guard = site_lock()?;
    assert!(call(save, "busy", input.clone()).await.is_err());
    drop(guard);
    assert_eq!(
        call(save, "first", input.clone()).await.unwrap().get(),
        r#"{"ok":true}"#
    );
    assert!(call(save, "first", input).await.is_err());
    let row = ledger.owned_apps()?.remove(0);
    assert_eq!(row.env_vars.len(), 1);
    assert_eq!(row.tasks.len(), 1);
    assert_eq!(row.description, "after");
    for (key, patch) in [
        (
            "clash",
            json!({"env":[{"key":"DEMO_SEALED","value":"blocked"}],"tasks":[]}),
        ),
        ("invalid", json!({"env":[],"tasks":[{"id":"oops"}]})),
        ("host", json!({"hostname":"taken.example.test"})),
    ] {
        assert!(call(save, key, edit(patch)).await.is_err());
        assert!(ledger.owned_apps()?[0] == row);
    }
    let name = json!({"name":"demo"});
    let result = call(retry, "retry", name.clone()).await.unwrap();
    assert_eq!(serde_json::from_str::<Value>(result.get())?["ok"], false);
    foreground_writes(&sock, &mut ledger, &row).await?;
    crate::service::deploy::fixture_door(path.clone());
    mcp_reads().await?;
    mcp_writes(&ledger).await?;
    assert!(call(save, "clear", edit(json!({"env":[],"tasks":[]})))
        .await
        .is_ok());
    let row = ledger.owned_apps()?.remove(0);
    assert!(row.env_vars.is_empty() && row.tasks.is_empty());
    assert_eq!(
        call(delete, "delete", name).await.unwrap().get(),
        r#"{"ok":true}"#
    );
    assert!(ledger.owned_apps()?.is_empty());
    let mut store = Store::open(&path)?;
    assert!(store.pending(fence, 0)?.is_empty() && store.uncertain(fence, 0)?.is_empty());
    store.pause(fence)?;
    assert!(call(create, "paused", record("demo")).await.is_err());
    assert!(ledger.owned_apps().is_err());
    Ok(())
}

async fn foreground_writes(sock: &Path, ledger: &mut Ledger, row: &App) -> Result<()> {
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixListener,
    };
    let deploy = "deploy.trigger";
    let clone = "registry.clone_workspace";
    let task = "registry.run_task_now";
    let run = |task: &str| json!({"name":"demo","task":task});
    let repo = |repo: &str| json!({"repo":repo});
    assert!(call(deploy, "missing", json!("absent")).await.is_err());
    assert!(matches!(
        call(task, "invalid", run("../x")).await,
        Err(OpError::Invalid)
    ));
    assert!(call(task, "waiting", run("cleanup")).await.is_err());
    assert!(ledger.mark_first_image(row)?);
    assert!(call(task, "missing-task", run("unknown")).await.is_err());
    assert_eq!(
        call(clone, "unknown", repo("other/demo"))
            .await
            .unwrap()
            .get(),
        r#"{"outcome":"refused","detail":"other/demo is not one of this box's project repos"}"#
    );
    let listener = UnixListener::bind(sock)?;
    let helper = std::thread::spawn(move || {
        for (verb, selectors, outcome) in [
            ("deploy", json!({"app":"demo"}), "done"),
            ("task-run", json!({"task":"demo-task-cleanup"}), "refused"),
            (
                "workspace-clone",
                json!({"repo":"Fixture/DEMO","actor":"fixture"}),
                "done",
            ),
            ("deploy", json!({"app":"demo"}), "done"),
            ("deploy", json!({"app":"demo"}), "refused"),
            ("deploy", json!({"app":"demo"}), "done"),
            ("deploy", json!({"app":"demo"}), "done"),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let request: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(request["verb"], verb);
            assert_eq!(request["selectors"], selectors);
            assert!(request.get("payload").is_none());
            writeln!(
                stream,
                "{}",
                json!({"t":"result","outcome":outcome,"detail":"mock"})
            )
            .unwrap();
        }
    });
    let done = r#"{"outcome":"done","detail":"mock"}"#;
    assert_eq!(
        call(deploy, "deploy", json!("demo")).await.unwrap().get(),
        done
    );
    assert_eq!(
        call(deploy, "deploy", json!("demo")).await.unwrap().get(),
        r#"{"outcome":"failed","detail":"the deployment request has no confirmed result"}"#
    );
    assert_eq!(
        call(task, "run", run("cleanup")).await.unwrap().get(),
        r#"{"outcome":"refused","detail":"mock"}"#
    );
    assert_eq!(
        call(clone, "clone", repo("Fixture/DEMO"))
            .await
            .unwrap()
            .get(),
        done
    );
    mcp_deploy().await?;
    helper.join().unwrap();
    Ok(())
}

async fn mcp_deploy() -> Result<()> {
    use crate::service::web::mcp;
    use daedalus_controller_core::operations::{Catalog, Owner};
    use http_body_util::BodyExt;
    use hyper::{header, HeaderMap};
    let invoke = |id: &'static str, scope: &'static str, label: &'static str, app: &'static str| async move {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::ACCEPT,
            "application/json, text/event-stream".parse().unwrap(),
        );
        headers.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
        let body=serde_json::to_vec(&json!({"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"deploy.trigger","arguments":{"app":app,"actor":"spoofed"}}})).unwrap();
        let mcp::Plan::Rust(call) = mcp::plan("/mcp", &headers, &body, |tool| {
            Some(if tool == "deploy.trigger" {
                Owner::Rust
            } else {
                Owner::Legacy
            })
        }) else {
            panic!("expected Rust dispatch")
        };
        let mut grant = HeaderMap::new();
        grant.insert("x-controller-actor", label.parse().unwrap());
        let reply = GRANT
            .scope(
                Grant::of(&grant, id),
                mcp::answer(
                    &operations::Context::configured(),
                    &Catalog::load().unwrap(),
                    call,
                    scope,
                ),
            )
            .await;
        let bytes = reply.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice::<Value>(&bytes).unwrap()
    };
    let actor = "mcp%3Afixture";
    let error = |detail: &str| json!({"jsonrpc":"2.0","id":12,"result":{"isError":true,"content":[{"type":"text","text":detail}]}});
    assert_eq!(
        invoke("read", "read", actor, "demo").await,
        error("deploy.trigger needs a write token; this token is read-only, so nothing was done.")
    );
    assert_eq!(
        invoke("invalid", "write", "browser", "demo").await,
        error("The controller could not answer this tool.")
    );
    assert_eq!(
        invoke("absent", "write", actor, "other").await,
        error("no app named other")
    );
    // Same request key as the earlier browser deployment, different principal.
    assert_eq!(
        invoke("deploy", "write", actor, "demo").await,
        json!({"jsonrpc":"2.0","id":12,"result":{"content":[{"type":"text","text":"{\n  \"deployed\": \"demo\",\n  \"detail\": \"mock\"\n}"}]}})
    );
    assert_eq!(
        invoke("deploy", "write", actor, "demo").await,
        error("the deploy failed: the deployment request has no confirmed result")
    );
    assert_eq!(
        invoke("retry", "write", actor, "demo").await,
        error("the deploy refused: mock")
    );
    let mut h = HeaderMap::new();
    h.insert(
        header::ACCEPT,
        "application/json, text/event-stream".parse().unwrap(),
    );
    h.insert(
        header::CONTENT_TYPE,
        "application/json; charset=utf-8".parse().unwrap(),
    );
    let item = |id: u8| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"deploy.trigger","arguments":{"app":"demo"}}});
    let body = serde_json::to_vec(&[item(12), item(13)])?;
    let mcp::Plan::Rust(batch) = mcp::plan("/mcp", &h, &body, |_| Some(Owner::Rust)) else {
        panic!("batch not routed")
    };
    let reply = GRANT
        .scope(
            Grant::own(Some("mcp:fixture".into()), "batch"),
            mcp::answer(
                &operations::Context::configured(),
                &Catalog::load().unwrap(),
                batch,
                "write",
            ),
        )
        .await;
    let bytes = reply.into_body().collect().await.unwrap().to_bytes();
    let one = |id: u8| {
        format!(
            r#"{{"result":{{"content":[{{"type":"text","text":"{{\n  \"deployed\": \"demo\",\n  \"detail\": \"mock\"\n}}"}}]}},"jsonrpc":"2.0","id":{id}}}"#
        )
    };
    assert_eq!(bytes, format!("[{},{}]", one(12), one(13)));
    Ok(())
}

async fn tool(name: &str, args: Value, scope: &str, key: &str) -> Result<Value> {
    use crate::service::web::mcp;
    use daedalus_controller_core::operations::{Catalog, Owner};
    use http_body_util::BodyExt;
    use hyper::{header, HeaderMap};
    let mut h = HeaderMap::new();
    h.insert(
        header::ACCEPT,
        "application/json, text/event-stream".parse()?,
    );
    h.insert(header::CONTENT_TYPE, "application/json".parse()?);
    let body = serde_json::to_vec(
        &json!({"jsonrpc":"2.0","id":13,"method":"tools/call","params":{"name":name,"arguments":args}}),
    )?;
    let mcp::Plan::Rust(call) = mcp::plan("/mcp", &h, &body, |_| Some(Owner::Rust)) else {
        panic!("tool not routed")
    };
    let reply = GRANT
        .scope(
            Grant::own(Some("mcp:fixture".into()), key),
            mcp::answer(
                &operations::Context::configured(),
                &Catalog::load().unwrap(),
                call,
                scope,
            ),
        )
        .await;
    let bytes = reply.into_body().collect().await.unwrap().to_bytes();
    let result = &serde_json::from_slice::<Value>(&bytes)?["result"];
    let text = result["content"][0]["text"]
        .as_str()
        .context("tool result")?;
    if result["isError"] == true {
        Ok(json!(text))
    } else {
        Ok(serde_json::from_str(text)?)
    }
}

async fn mcp_reads() -> Result<()> {
    let read = |name: &'static str, args| tool(name, args, "read", "read");
    for name in ["builds.list", "deployments"] {
        assert_eq!(read(name, json!({"app":"demo"})).await?, json!([]));
        assert_eq!(
            read(name, json!({"app":"missing"})).await?,
            "No app named missing."
        );
    }
    assert_eq!(
        read("builds.get", json!({"id":"aa"})).await?,
        "No such build."
    );
    assert_eq!(
        read("builds.log", json!({"id":"aa","maxBytes":7})).await?,
        json!({"available":true,"text":"last\n","truncated":true,"sizeBytes":12})
    );
    assert_eq!(
        read("offbox.get", json!({"id":"none"})).await?,
        "Neither GitHub Pages nor Vercel lists a site by that id."
    );
    assert_eq!(
        read("apps.get", json!({"app":"missing"})).await?,
        "No app named missing."
    );
    let list = read("apps.list", json!({})).await?;
    assert!(list.is_object(), "{list}");
    assert_eq!(list["apps"][0]["name"], "demo");
    let detail = read("apps.get", json!({"app":"demo"})).await?;
    assert!(detail.is_object(), "{detail}");
    assert_eq!(detail["app"]["name"], "demo");
    assert_eq!(list["apps"][0]["status"]["state"], "unknown");
    assert_eq!(list["apps"][0]["status"], detail["status"]);
    for item in [&list, &detail] {
        assert!(item.get("metricsState").is_none() && item.get("metricsAsOf").is_none());
    }
    Ok(())
}

async fn mcp_writes(ledger: &Ledger) -> Result<()> {
    let patch = |p: Value| json!({"app":"demo","patch":p,"actor":"spoofed"});
    let update = patch(json!({"description":"via MCP","postgres":false}));
    let cancel = json!({"app":"demo","id":"12345678-1234-4000-8000-123456789ABC"});
    let now = json!({"app":"unknown"});
    for (name, args) in [
        ("app.update", &update),
        ("build.now", &now),
        ("build.cancel", &cancel),
    ] {
        assert_eq!(
            tool(name, args.clone(), "read", "read-only").await?,
            format!("{name} needs a write token; this token is read-only, so nothing was done.")
        );
    }
    let write = |name: &'static str, args, key: &'static str| tool(name, args, "write", key);
    assert_eq!(
        write("build.now", now, "build").await?,
        "No app named unknown."
    );
    assert_eq!(
        write("build.cancel", cancel, "cancel").await?,
        "No such build."
    );
    for (key,args,reason) in [
        ("type",patch(json!({"postgres":1})),"postgres must be a boolean"),
        ("field",patch(json!({"actor":true})),"actor is not an editable field"),
        ("empty",json!({"app":"missing","patch":{}}),"no app named missing"),
        ("collision",patch(json!({"hostname":"taken.example.test"})),"hostname taken.example.test is already published by something else on this box. Two traefik routers on one host is a build failure, not a race."),
    ]{
        assert_eq!(write("app.update",args,key).await?,reason);
    }
    assert_eq!(ledger.owned_apps()?[0].description, "after");
    assert_eq!(
        write("app.update", update, "edit").await?,
        json!({"updated":"demo","fields":["description","postgres"]})
    );
    assert_eq!(
        write("app.update", patch(json!({"description":"replay"})), "edit").await?,
        "The controller could not answer this tool."
    );
    assert_eq!(ledger.owned_apps()?[0].description, "via MCP");
    Ok(())
}
