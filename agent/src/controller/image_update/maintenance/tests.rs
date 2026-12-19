use super::*;
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
};

struct Fake {
    effects: Vec<Effect>,
    change: Option<PathBuf>,
    fail: bool,
    status: Value,
}

impl Steps for Fake {
    fn step(&mut self, input: &str, _: Option<u64>) -> Option<String> {
        let effect: Effect = serde_json::from_str(input).unwrap();
        let reply = match &effect {
            Effect::FindBinding { .. } => Reply::List(vec!["/config/module.nix".into()]),
            Effect::RewriteBinding { .. } => {
                if let Some(file) = self.change.take() {
                    fs::write(file, "{}").unwrap();
                }
                Reply::Flag(true)
            }
            Effect::Commit { paths, .. } => {
                assert_eq!(paths, &["/config/module.nix"]);
                Reply::Sha("abc1234".into())
            }
            Effect::RebootCheck => Reply::Reboot(None),
            Effect::RunVerifier { env, .. } => {
                assert_eq!(env.len(), 7);
                assert!(env.contains(&("NEW_CARGOHASH".into(), "1".repeat(52))));
                assert!(env.contains(&("NEW_VERSION".into(), "0.1.12".into())));
                if self.fail {
                    Reply::Err("verification failed".into())
                } else {
                    Reply::Ok
                }
            }
            Effect::Build
            | Effect::Switch { .. }
            | Effect::Revert { .. }
            | Effect::SwitchBack
            | Effect::Push { .. } => Reply::Ok,
            _ => panic!("unexpected effect"),
        };
        self.effects.push(effect);
        Some(serde_json::to_string(&reply).unwrap())
    }
    fn status(&mut self, status: &str) -> bool {
        self.status = serde_json::from_str(status).unwrap();
        true
    }
}

fn data(dir: &Path) -> (Value, Value) {
    let rev = "a".repeat(40);
    let fields = [
        (
            "version",
            "t3Version",
            "0.1.10".into(),
            "0.1.12".into(),
            r"[0-9]+\.[0-9]+\.[0-9]+",
        ),
        ("rev", "t3Rev", "b".repeat(40), rev.clone(), "[0-9a-f]{40}"),
        (
            "srchash",
            "t3SrcHash",
            "0".repeat(52),
            "1".repeat(52),
            "[0-9a-z]{52}",
        ),
        (
            "pnpmhash",
            "t3PnpmHash",
            "0".repeat(52),
            "1".repeat(52),
            "[0-9a-z]{52}",
        ),
        (
            "cargohash",
            "t3CargoHash",
            "0".repeat(52),
            "1".repeat(52),
            "[01][0-9abcdfghijklmnpqrsvwxyz]{51}",
        ),
        (
            "chromeversion",
            "chromeVersion",
            "140.0.0.1".into(),
            "140.0.0.1".into(),
            r"[0-9]+(\.[0-9]+){3}",
        ),
        (
            "chromehash",
            "chromeHash",
            "0".repeat(52),
            "0".repeat(52),
            "[0-9a-z]{52}",
        ),
    ];
    let mut pins = json!({});
    let mut values = json!({});
    for (name, binding, value, new, pattern) in fields {
        pins[name] = json!({"binding":binding,"value":value,"pattern":pattern});
        values[name] = json!(new);
    }
    let candidate = json!({"version":"0.1.12","values":values,"current":false,"blocked":null,
        "nixpkgs":"pkgs","recipe":"recipe","resolvedRev":rev});
    let header = json!({"kind":"version","id":"selected","request":{"target":"t3code","values":values,"actor":"alice"},
        "site":{"engineOverride":false,"flake":"/config","hostname":"box","lockfile":dir.join("lock"),"workspaces":dir},
        "pins":{"t3code":{"container":"t3code","fields":pins,"stopForRollback":false,"verify":"/verify",
            "candidate":{"candidateFile":dir.join("candidate.json"),"candidateVersion":"0.1.12","candidateRev":rev,
                "candidateRecipe":"recipe","candidateNixpkgs":"pkgs","uid":dir.metadata().unwrap().uid()}}}});
    (header, candidate)
}

fn execute(dir: &Path, header: Value, change: bool, fail: bool) -> Fake {
    let header: Header = serde_json::from_value(header).unwrap();
    let candidate = candidate::Guard::from_header(&header);
    let Header::Version {
        request,
        pins,
        site,
        ..
    } = header
    else {
        unreachable!()
    };
    let fake = Fake {
        effects: vec![],
        fail,
        change: change.then(|| dir.join("candidate.json")),
        status: Value::Null,
    };
    let mut run = Run {
        host: StepHost::new(fake, site.lockfile.clone().into(), None),
        candidate,
        journal: File::create(dir.join("journal")).unwrap(),
        workspaces: dir.into(),
        workspace_lock: None,
        site_lock: None,
        check_only: false,
    };
    let machine = version::VersionUpdate::new(request, &pins, site, String::new(), anchored);
    let outcome = run.execute(machine, |m| json!({"rolledBack":m.rolled_back()}));
    assert_eq!(outcome.is_ok(), run.host.steps.status["state"] == "done");
    run.host.steps
}

#[test]
fn selected_native_release_rechecks_before_publication_and_rolls_back_without_stopping() {
    let dir = std::env::temp_dir().join(format!("native-version-{}", crate::util::mint_id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("candidate.json");
    let (header, candidate) = data(&dir);
    fs::write(&path, candidate.to_string()).unwrap();
    let happy = execute(&dir, header.clone(), false, false);
    assert_eq!(happy.status["phase"], "complete");
    assert!(matches!(happy.effects.last(), Some(Effect::Push { .. })));
    assert!(happy
        .effects
        .iter()
        .any(|e| matches!(e,Effect::RewriteBinding{binding,..} if binding=="t3CargoHash")));
    let rollback = execute(&dir, header.clone(), false, true);
    assert_eq!(rollback.status["rolledBack"], true);
    assert!(matches!(
        rollback.effects.as_slice(),
        [
            ..,
            Effect::RunVerifier { .. },
            Effect::Revert { .. },
            Effect::SwitchBack
        ]
    ));
    let changed = execute(&dir, header, true, false);
    assert_eq!(changed.status["phase"], "committing");
    assert!(!changed
        .effects
        .iter()
        .any(|e| matches!(e, Effect::Commit { .. })));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn selected_native_release_rejects_arbitrary_or_untrusted_values_before_writing() {
    let dir = std::env::temp_dir().join(format!("native-refusal-{}", crate::util::mint_id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("candidate.json");
    let (header, candidate) = data(&dir);
    let refused = |h: Value| {
        let r = execute(&dir, h, false, false);
        assert_eq!(r.status["phase"], "validating");
        assert!(r.effects.is_empty());
    };
    refused(header.clone());
    for (k, v) in [
        ("current", json!(true)),
        ("blocked", json!("unavailable")),
        ("nixpkgs", json!("old")),
        ("recipe", json!("old")),
        ("resolvedRev", json!("b".repeat(40))),
        ("version", json!("0.1.13")),
    ] {
        let mut c = candidate.clone();
        c[k] = v;
        fs::write(&path, c.to_string()).unwrap();
        refused(header.clone());
    }
    for (k, v) in [
        ("version", "0.1.13".into()),
        ("rev", "b".repeat(40)),
        ("cargohash", "0".repeat(52)),
    ] {
        let mut h = header.clone();
        h["request"]["values"][k] = json!(v);
        fs::write(&path, candidate.to_string()).unwrap();
        refused(h.clone());
        if k != "cargohash" {
            let mut c = candidate.clone();
            c["values"][k] = json!(v);
            c[if k == "version" {
                "version"
            } else {
                "resolvedRev"
            }] = json!(v);
            fs::write(&path, c.to_string()).unwrap();
            refused(h);
        }
    }
    let mut partial = header.clone();
    partial["request"]["values"]
        .as_object_mut()
        .unwrap()
        .remove("cargohash");
    let mut c = candidate.clone();
    c["values"] = partial["request"]["values"].clone();
    fs::write(&path, c.to_string()).unwrap();
    refused(partial);
    fs::write(&path, candidate.to_string()).unwrap();
    for (k, v) in [("dataset", json!("tank/app")), ("verify", Value::Null)] {
        let mut h = header.clone();
        h["pins"]["t3code"][k] = v;
        refused(h);
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o666)).unwrap();
    refused(header.clone());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    fs::rename(&path, dir.join("target")).unwrap();
    std::os::unix::fs::symlink("target", &path).unwrap();
    refused(header);
    fs::remove_dir_all(dir).unwrap();
}
