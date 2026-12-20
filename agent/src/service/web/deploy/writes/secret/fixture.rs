//! Run with registry-writer.sh --secret. Real sops, synthetic recipients and a local mock.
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

use super::super::super::files;
use anyhow::{Context as _, Result};
use std::{
    io::{BufRead, BufReader},
    os::unix::net::UnixListener,
    path::Path,
};
async fn call(id: &str, key: &str, input: Value) -> Reply {
    let ctx = operations::Context::configured();
    GRANT
        .scope(
            Grant::own(Some("fixture".into()), key),
            operations::handler(id).unwrap()(&ctx, input),
        )
        .await
}

#[test]
fn encryption_errors_expose_no_process_output() {
    let value = crate::util::mint_id();
    let mut c = Command::new("/bin/sh");
    c.args(["-c", "cat >&2; exit 1"]);
    assert!(matches!(
        encrypt(c, &value, Duration::from_secs(2)),
        Err("sops failed")
    ));
    let mut slow = Command::new("/bin/sh");
    slow.args(["-c", "while :; do :; done"]);
    assert!(matches!(
        encrypt(slow, &value, Duration::from_millis(50)),
        Err("sops timed out")
    ));
}

#[tokio::test]
#[ignore = "requires registry-writer.sh --secret"]
async fn owned_secret_writes() -> Result<()> {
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
    assert_eq!(
        files::path("DAEDALUS_DEPLOY_SOPS_CONFIG"),
        Some(dir.join(".sops.yaml"))
    );
    let sock = dir.join("mock.sock");
    let listener = UnixListener::bind(&sock)?;
    let cfg: Config = toml::from_str(&format!(
        "mode=\"controller\"\n[controller]\nroot_socket={:?}",
        sock
    ))?;
    let shared = Arc::new(Shared::new(
        cfg.role(),
        Facts::default(),
        State::default(),
        cfg.initial_policy(),
        Shutdown::new(),
    ));
    let api = Arc::new(Api::new(shared, &cfg));
    machines::provide(Some(api));
    let value = format!("{}\n{}", crate::util::mint_id(), crate::util::mint_id());
    let pins = Api::deploy_recipients()?;
    assert!(pins.len() == 2);
    let sealed = seal("daedalus", &value)
        .ok()
        .context("synthetic encryption")?;
    assert!(vault::check_app_secret(sealed.as_bytes(), &pins, &value).is_ok());
    assert!(!vault::app_envelope(
        sealed.as_bytes(),
        &pins.iter().take(1).cloned().collect()
    ));
    let mut doc: Value = serde_json::from_str(&sealed)?;
    doc["sops"]["extra"] = json!(value);
    assert!(vault::check_app_secret(&serde_json::to_vec(&doc)?, &pins, &value).is_err());
    doc["sops"]["extra"] = Value::Null;
    doc["sops"]["kms"] = json!([{}]);
    assert!(!vault::app_envelope(&serde_json::to_vec(&doc)?, &pins));
    let set = "registry.set_app_secret";
    let remove = "registry.remove_app_secret";
    let input = |v: &str| json!({"name":"daedalus","key":"DEMO","value":v});
    let delete = || json!({"name":"daedalus","key":"DEMO"});
    let outcome = |reply: Reply, kind: &str| {
        reply.ok().is_some_and(|r| {
            !r.get().contains(&value)
                && serde_json::from_str::<Value>(r.get()).is_ok_and(|v| v["outcome"] == kind)
        })
    };
    assert!(outcome(call(set, "empty", input("")).await, "refused"));
    assert!(outcome(
        call(set, "oversize", input(&value.repeat(3000))).await,
        "refused"
    ));
    let mut missing = input(&value);
    missing["name"] = json!("unapplied");
    assert!(outcome(call(set, "missing", missing).await, "refused"));
    let mut invalid = input(&value);
    invalid["key"] = json!("sops_bad");
    assert!(call(set, "invalid", invalid).await.is_err());
    let check = value.clone();
    let helper = thread::spawn(move || {
        for (action, response) in [("set", "done"), ("remove", "refused"), ("remove", "")] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            assert!(!line.contains(&check));
            let r: Value = serde_json::from_str(&line).unwrap();
            assert!(r["verb"] == "secret-set");
            assert!(
                r["selectors"]
                    == json!({"app":"daedalus","action":action,"key":"DEMO","actor":"fixture"})
            );
            if action == "set" {
                assert!(vault::check_app_secret(
                    r["payload"].as_str().unwrap().as_bytes(),
                    &pins,
                    &check
                )
                .is_ok())
            } else {
                assert!(r.get("payload").is_none())
            }
            if !response.is_empty() {
                writeln!(
                    stream,
                    "{}",
                    json!({"t":"result","outcome":response,"detail":"fixture"})
                )
                .unwrap()
            }
        }
    });
    let result = call(set, "set", input(&value)).await.unwrap();
    assert!(result.get() == r#"{"outcome":"done","detail":"fixture"}"#);
    assert!(outcome(call(set, "set", input(&value)).await, "failed"));
    assert!(outcome(call(remove, "remove", delete()).await, "refused"));
    assert!(outcome(call(remove, "lost", delete()).await, "failed"));
    helper.join().unwrap();
    assert!(outcome(
        call(set, "different-id", input(&value)).await,
        "failed"
    ));
    let fence = Fence {
        family: "deploy",
        epoch: "fixture",
        generation: 1,
        executor: Executor::Rust,
    };
    let store = Store::open(&dir.join("test.sqlite"))?;
    assert!(
        matches!(store.uncertain(fence,0)?.as_slice(),[(_,op,target)] if op=="secret-set" && target=="deploy/root/secret/daedalus/DEMO")
    );
    assert!(store.pending(fence, 0)?.is_empty());
    for item in std::fs::read_dir(dir)? {
        let item = item?;
        if item
            .file_name()
            .to_string_lossy()
            .starts_with("test.sqlite")
        {
            let bytes = std::fs::read(item.path())?;
            for part in value.lines() {
                assert!(!bytes.windows(part.len()).any(|v| v == part.as_bytes()));
            }
        }
    }
    Ok(())
}
