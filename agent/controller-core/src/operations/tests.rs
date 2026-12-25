use super::*;
use std::collections::BTreeSet;

#[test]
fn every_action_is_declared_once_and_well() {
    assert_eq!(
        DOMAINS.iter().map(|d| d.len()).sum::<usize>(),
        all().count()
    );
    let (mut functions, mut routes) = (BTreeSet::new(), BTreeSet::new());
    for a in all() {
        let id = a.id;
        assert!(
            id.starts_with(|c: char| c.is_ascii_lowercase())
                && id
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.".contains(&c)),
            "{id}"
        );
        assert!(
            a.browser.is_some() || a.phone.is_some() || a.ai.is_some(),
            "{id} is offered nowhere"
        );
        if let Some(function) = a.browser {
            assert!(functions.insert(function), "{id}: {function:?}");
            assert!(!a.answers.is_empty(), "{id} has no answer's type");
        }
        if let Some((method, route)) = a.phone {
            let want = if a.mode == Mode::Read { "GET" } else { "POST" };
            assert_eq!(method, want, "{id}");
            routes.insert((method, route));
        }
        // A device and a token act for an owner, never for someone signed out
        // or on their own profile.
        if a.phone.is_some() || a.ai.is_some() {
            assert_eq!(a.who, Access::Owner, "{id}");
        }
        // An assistant has no way to ask a person yet (13.6): a tool that must
        // ask would be one it can only be refused.
        assert!(a.mode != Mode::Ask || a.ai.is_none(), "{id}");
        assert!(!a.secret || (a.mode == Mode::Read && a.ai.is_none() && a.phone.is_none()));
        // The first command brings the door that runs it.
        assert!(
            a.command.is_none(),
            "{id}: no command line serves actions yet"
        );
    }
    assert_eq!(
        (all().count(), functions.len(), routes.len()),
        (206, 186, 1)
    );
}

/// Moving an action in or out of this list changes what an assistant may do.
#[test]
fn what_asks_first() {
    let asks: Vec<_> = all()
        .filter(|a| a.mode == Mode::Ask)
        .map(|a| a.id)
        .collect();
    assert_eq!(
        asks,
        [
            "apps.put",
            "apps.take_off",
            "host.request_reboot",
            "integrations.forget",
            "nodes.forget_node",
            "nodes.revoke_node",
            "nodes.rotate_controller_key",
            "registry.delete_app",
            "registry.remove_app_secret",
            "registry.set_app_secret",
            "settings.mint_mcp_token",
            "settings.paste_app_key",
            "settings.replace_cloudflare_token",
            "settings.replace_vercel_token",
            "settings.revoke_mcp_token",
            "settings.trust_account",
            "settings.trust_installation",
            "settings.untrust_account",
            "sources.key",
            "sources.remove",
        ]
    );
    let of = |m| all().filter(|a| a.mode == m).count();
    assert_eq!((of(Mode::Read), of(Mode::Write)), (116, 70));
}

#[test]
fn each_tool_list_is_whole_and_in_order() {
    let mut lists: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
    for t in all().filter_map(|a| a.ai.as_ref()) {
        lists.entry(t.path).or_default().push(t.at);
    }
    assert_eq!(lists["/mcp"].len(), 40);
    for (path, mut places) in lists {
        places.sort_unstable();
        let whole: Vec<u8> = (1..).take(places.len()).collect();
        assert_eq!(places, whole, "{path}");
        let json: serde_json::Value = serde_json::from_str(&tools(path)).unwrap();
        assert_eq!(json.as_array().unwrap().len(), places.len());
    }
}

#[test]
fn what_an_app_may_keep_is_a_read_that_says_so() {
    let kept: Vec<_> = all().filter(|a| a.kept.is_some()).collect();
    for a in &kept {
        assert!(a.mode == Mode::Read && !a.secret, "{}", a.id);
        assert!(a.browser.is_some(), "{}: no screen shows it", a.id);
        let k = a.kept.unwrap();
        assert_eq!(k.by.is_empty(), k.only.is_empty(), "{}", a.id);
        for value in k.only {
            assert_eq!(value.split('/').count(), k.by.len(), "{}: {value}", a.id);
        }
    }
    // Messages, sessions, logs, screens, tokens, and what is good once.
    for id in all().map(|a| a.id) {
        let never = [
            "claude",
            "communications",
            "integrations",
            "network",
            "settings",
        ];
        let word = [
            "log", "reveal", "token", "request", "action", "status", "screen",
        ];
        let part = id.split_once('.').map_or("", |p| p.1);
        if (never.contains(&id.split('.').next().unwrap()) && id != "settings.theme")
            || word.iter().any(|w| part.split('_').any(|p| p == *w))
        {
            let named = id == "tab_status.tab_status";
            assert!(named || find(id).unwrap().kept.is_none(), "{id}");
        }
    }
    assert_eq!(kept.len(), 50);
}

#[test]
fn an_answer_is_kept_for_the_inputs_named_alone() {
    let covers = |id: &str, input| find(id).unwrap().kept.unwrap().covers(&input);
    use serde_json::json;
    assert!(covers("apps.list", json!(null)));
    let tab = |module, tab| covers("tab.read", json!({ "module": module, "tab": tab }));
    assert!(tab("system", "host"));
    for (m, t) in [
        ("communications", "proton"),
        ("system", "claude"),
        ("monitoring", "logs"),
        ("network", "intercept"),
        ("health", "record"),
        ("system/host", ""),
    ] {
        assert!(!tab(m, t), "{m}/{t}");
    }
    assert!(!covers("tab.read", json!({ "module": "system" })));
    let app = |t| covers("registry.app_tab", json!({ "name": "iris", "tab": t }));
    assert!(app("overview") && !app("variables") && !app("secrets") && !app("logs"));
    let report = |b| covers("machine.report", json!({ "id": "x", "browsers": b }));
    assert!(report(false) && !report(true));
}
