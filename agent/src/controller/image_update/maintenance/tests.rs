use super::*;
use std::fs;

struct Fake {
    effects: Vec<Effect>,
    /// The home is not on the new version once it has switched.
    bad: bool,
    status: Value,
    page: String,
}

impl Steps for Fake {
    fn step(&mut self, input: &str, _: Option<u64>) -> Option<String> {
        let effect: Effect = serde_json::from_str(input).unwrap();
        let reply = match &effect {
            Effect::ReadToolsList => Reply::Text(String::new()),
            Effect::FetchPage { url, .. } => {
                assert!(url.starts_with("https://api.github.com/"), "{url}");
                Reply::Text(self.page.clone())
            }
            Effect::Commit { .. } => Reply::Sha("abc1234".into()),
            Effect::RebootCheck => Reply::Reboot(None),
            Effect::VerifyTools { holds } => {
                assert_eq!((&*holds[0].id, &*holds[0].version), ("codex", "9.9.9"));
                Reply::List(self.bad.then(|| "codex".into()).into_iter().collect())
            }
            _ => Reply::Ok,
        };
        self.effects.push(effect);
        Some(serde_json::to_string(&reply).unwrap())
    }
    fn status(&mut self, status: &str) -> bool {
        self.status = serde_json::from_str(status).unwrap();
        true
    }
}

fn execute(dir: &Path, bad: bool) -> Fake {
    let tool = daedalus_tools::find("codex").unwrap();
    let assets: Vec<Value> = tool
        .builds
        .values()
        .map(|b| json!({"name": b.name("9.9.9"), "size": 7, "digest": format!("sha256:{}", "ab".repeat(32))}))
        .collect();
    let header = json!({"kind": "tools", "id": "one",
        "request": {"change": {"do": "add", "tool": "codex", "computer": "home", "version": "9.9.9"}, "actor": "ana"},
        "site": {"engineOverride": false, "flake": "/config", "hostname": "box",
            "lockfile": dir.join("lock"), "workspaces": dir}});
    let Header::Tools { request, site, .. } = serde_json::from_value(header).unwrap() else {
        unreachable!()
    };
    let fake = Fake {
        effects: vec![],
        bad,
        status: Value::Null,
        page: json!({"tag_name": "rust-v9.9.9", "assets": assets}).to_string(),
    };
    let mut run = Run {
        host: StepHost::new(fake, site.lockfile.clone().into()),
        journal: File::create(dir.join("journal")).unwrap(),
        workspaces: dir.into(),
        workspace_lock: None,
        site_lock: None,
    };
    let outcome = run.execute(
        tools::ToolsUpdate::new(request, site),
        |m| json!({"rolledBack": m.rolled_back()}),
    );
    assert_eq!(outcome.is_ok(), run.host.steps.status["state"] == "done");
    run.host.steps
}

#[test]
fn a_change_of_the_tools_is_carried_out_and_put_back_when_the_home_is_not_on_it() {
    let dir = std::env::temp_dir().join(format!("tools-update-{}", crate::util::mint_id()));
    fs::create_dir(&dir).unwrap();
    let good = execute(&dir, false);
    assert_eq!(good.status["phase"], "complete", "{}", good.status);
    assert_eq!(good.status["rolledBack"], false);
    assert!(matches!(good.effects.last(), Some(Effect::Push)));
    let written = good.effects.iter().find_map(|e| match e {
        Effect::PublishToolsList { after, .. } => Some(after),
        _ => None,
    });
    let list = daedalus_tools::list::List::read(written.unwrap().as_bytes()).unwrap();
    assert_eq!(list.of("home")[0].release.version, "9.9.9");

    let bad = execute(&dir, true);
    assert_eq!(
        (&bad.status["state"], &bad.status["rolledBack"]),
        (&json!("failed"), &json!(true))
    );
    assert!(matches!(
        bad.effects.as_slice(),
        [
            ..,
            Effect::VerifyTools { .. },
            Effect::Revert { .. },
            Effect::SwitchBack
        ]
    ));
    fs::remove_dir_all(dir).unwrap();
}
