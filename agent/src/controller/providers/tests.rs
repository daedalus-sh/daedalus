use super::*;
use serde_json::{json, Value};
const ID: &str = "1234567890abcdef";
const REQUEST: &str = "fedcba0987654321";
fn hello() -> Hello {
    Hello {
        node_id: ID.into(),
        os: "windows".into(),
        arch: "x86_64".into(),
        capabilities: vec![
            Capability::ProvidersLifecycle,
            Capability::ProvidersResidency,
        ],
        ..Default::default()
    }
}
fn view(h: &Hello) -> Machine<'_> {
    Machine {
        id: ID,
        approved: true,
        listed: true,
        revision: 42,
        hello: Some(h),
    }
}
fn parse(id: &str, input: Value) -> Operation {
    serde_json::from_value(json!({"id":id,"input":input})).unwrap()
}
fn replay(id: &str, input: Value, node: &Machine<'_>) -> Result<Plan, String> {
    plan(parse(id, input), Some(node), REQUEST.into(), None)
}
#[test]
fn resident_only_on_designated_provider() {
    let h = hello();
    let mut node = view(&h);
    let load = "providers.load_provider_model";
    let input =
        json!({"machine":ID,"kind":"lemonade","model":"new","pinned":true,"replacing":"old"});
    let Plan::Change {
        machine,
        revision,
        effect: Effect::Residency(p),
    } = replay(load, input.clone(), &node).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        (
            machine.as_str(),
            revision,
            p.request.as_str(),
            p.action,
            p.pinned,
            p.replacing.as_deref()
        ),
        (ID, 42, REQUEST, ModelAction::Load, true, Some("old"))
    );
    let Plan::Change {
        effect: Effect::Residency(p),
        ..
    } = replay(
        "providers.unload_provider_model",
        json!({"machine":ID,"kind":"lemonade","model":"old"}),
        &node,
    )
    .unwrap()
    else {
        panic!()
    };
    assert_eq!(
        (p.action, p.pinned, p.replacing),
        (ModelAction::Unload, false, None)
    );
    for (key, value) in [
        ("machine", "box"),
        ("machine", REQUEST),
        ("kind", "other"),
        ("model", " "),
        ("replacing", "\n"),
    ] {
        let mut bad = input.clone();
        bad[key] = json!(value);
        assert!(Operation::decode(load, &bad)
            .and_then(|op| plan(op, Some(&node), REQUEST.into(), None))
            .is_err());
    }
    node.listed = false;
    assert!(replay(load, input.clone(), &node).is_err());
    node.listed = true;
    node.approved = false;
    assert!(replay(load, input, &node).is_err());
}
#[test]
fn refuse_caller_supplied_effects() {
    for (id, extra) in [
        (
            "provider.install",
            json!({"machine":ID,"url":"https://invalid.example"}),
        ),
        (
            "provider.power",
            json!({"machine":ID,"wanted":"start","port":1}),
        ),
        (
            "providers.unload_provider_model",
            json!({"machine":ID,"kind":"lemonade","model":"a","pinned":true}),
        ),
    ] {
        assert!(serde_json::from_value::<Operation>(json!({"id":id,"input":extra})).is_err());
    }
}
#[test]
fn policy_and_outcome_reads_do_not_require_an_active_connection() {
    let h = hello();
    let mut node = view(&h);
    let power = || parse("provider.power", json!({"machine":ID,"wanted":"stop"}));
    let Plan::Change {
        effect: Effect::Power(p),
        ..
    } = plan(power(), Some(&node), REQUEST.into(), None).unwrap()
    else {
        panic!()
    };
    assert_eq!(p.wanted, PowerWanted::Stop);
    assert!(replay(
        "providers.provider_action",
        json!({"machine":ID,"request":REQUEST.to_uppercase()}),
        &node
    )
    .is_err());
    node.hello = None;
    assert!(plan(power(), Some(&node), REQUEST.into(), None).is_err());
    assert_eq!(
        replay(
            "provider.always_on",
            json!({"machine":ID,"on":false}),
            &node
        )
        .unwrap(),
        Plan::Change {
            machine: ID.into(),
            revision: 42,
            effect: Effect::AlwaysOn(false)
        }
    );
    assert_eq!(
        replay(
            "providers.provider_action",
            json!({"machine":ID,"request":REQUEST}),
            &node
        )
        .unwrap(),
        Plan::Action(ActionQuery {
            node: Some(ID.into()),
            request: REQUEST.into()
        })
    );
    assert_eq!(
        plan(
            parse("providers.provider_notes", json!({"installed":null})),
            None,
            String::new(),
            None
        )
        .unwrap(),
        Plan::Notes(None)
    );
    let mut old = hello();
    old.capabilities.clear();
    assert!(plan(power(), Some(&view(&old)), REQUEST.into(), None).is_err());
    old = hello();
    old.node_id = REQUEST.into();
    assert!(plan(power(), Some(&view(&old)), REQUEST.into(), None).is_err());
}
const TAG: &str = "v2026.40.0";
fn pin(
    h: &Hello,
    assets: &[Asset<'_>],
    fresh: bool,
    latest: bool,
    wanted: Option<&str>,
) -> Result<ProviderPin, String> {
    let release = Release {
        tag: TAG,
        assets,
        fresh,
        stable: true,
        latest,
    };
    let op = parse("provider.install", json!({"machine":ID,"version":wanted}));
    let Plan::Change { effect, .. } = plan(op, Some(&view(h)), REQUEST.into(), Some(Ok(release)))?
    else {
        panic!()
    };
    Ok(effect.desired_pin().unwrap())
}
#[test]
fn platform_matrix() {
    for (os, arch, distro, version, name) in [
        ("windows", "x86_64", "", "", "lemonade.msi"),
        ("macos", "aarch64", "", "", "Lemonade-2026.40.0-Darwin.pkg"),
        (
            "linux",
            "x86_64",
            "Ubuntu",
            "24.04",
            "lemonade-server_2026.40.0-debian13_amd64.deb",
        ),
        (
            "linux",
            "arm64",
            "Debian GNU/Linux",
            "13",
            "lemonade-server_2026.40.0-debian13_arm64.deb",
        ),
        (
            "linux",
            "amd64",
            "Fedora Linux",
            "43",
            "lemonade-server-2026.40.0-fc43.x86_64.rpm",
        ),
        (
            "linux",
            "aarch64",
            "Fedora Linux",
            "44.1",
            "lemonade-server-2026.40.0-fc44.aarch64.rpm",
        ),
    ] {
        let mut h = hello();
        h.os = os.into();
        h.arch = arch.into();
        h.facts.os_name = distro.into();
        h.facts.os_version = version.into();
        let url = format!("{LEMONADE_RELEASES}{TAG}/{name}");
        let digest = format!("sha256:{}", "E".repeat(64));
        let asset = Asset {
            name,
            url: &url,
            size: 1000000,
            digest: Some(&digest),
        };
        let rows = std::slice::from_ref(&asset);
        let p = pin(&h, rows, true, true, None).unwrap();
        assert_eq!(p.url, url);
        assert_eq!(p.sha256, "e".repeat(64));
        assert_eq!(pin(&h, rows, true, false, Some("2026.40.0")).unwrap(), p);
        assert!(pin(&h, rows, true, false, None).is_err());
        assert!(pin(&h, rows, false, true, None).is_err());
        assert!(pin(&h, rows, true, true, Some("2026.40.1")).is_err());
        assert!(pin(&h, &[Asset { ..asset }, asset], true, true, None).is_err());
    }
}
#[test]
fn installer_name_digest_size_and_tag_bound() {
    let digest = format!("sha256:{}", "a".repeat(64));
    let url = format!("{LEMONADE_RELEASES}{TAG}/lemonade.msi");
    let x = Asset {
        name: "lemonade.msi",
        url: &url,
        size: 99,
        digest: Some(&digest),
    };
    let other = format!("{LEMONADE_RELEASES}{TAG}/lemonade-server-minimal.msi");
    for bad in [
        Asset { url: &other, ..x },
        Asset { size: 0, ..x },
        Asset { size: 1 << 32, ..x },
        Asset { digest: None, ..x },
        Asset {
            digest: Some("sha256:bad"),
            ..x
        },
    ] {
        assert!(pin(&hello(), &[bad], true, true, None).is_err())
    }
    for tag in ["v2026.40.0-rc1", "2026.40.0", "v1.2.3", "v2026..1"] {
        assert!(calendar(tag).is_err())
    }
}
