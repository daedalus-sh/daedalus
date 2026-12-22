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
        assert!(!a.secret || (a.mode == Mode::Read && a.ai.is_none() && a.phone.is_none()));
        // The first command brings the door that runs it.
        assert!(
            a.command.is_none(),
            "{id}: no command line serves actions yet"
        );
    }
    assert_eq!(
        (all().count(), functions.len(), routes.len()),
        (178, 156, 23)
    );
}

#[test]
fn each_tool_list_is_whole_and_in_order() {
    let mut listed = 0;
    for (path, count) in [("/mcp", 40), ("/mcp/league", 4)] {
        let places: Vec<u8> = offered(path).iter().map(|(_, t)| t.at).collect();
        assert_eq!(places, (1..=count).collect::<Vec<u8>>(), "{path}");
        let json: serde_json::Value = serde_json::from_str(&tools(path)).unwrap();
        assert_eq!(json.as_array().unwrap().len(), places.len());
        listed += places.len();
    }
    // The rest are the integrations', each held in its folder.
    let elsewhere = all()
        .filter_map(|a| a.ai.as_ref())
        .filter(|t| !["/mcp", "/mcp/league"].contains(&t.path));
    assert_eq!(
        all().filter(|a| a.ai.is_some()).count(),
        listed + elsewhere.count()
    );
}
