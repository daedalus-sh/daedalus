use super::*;

/// What the app's schemas said of each input, first complaint first
/// (`refusals.json`, written by those schemas with zod 4.6.2 on 2026-12-21).
#[test]
fn a_request_is_refused_in_the_schemas_words() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("../refusals.json")).unwrap();
    assert!(cases.len() > 140);
    for case in cases {
        let input = &case["input"];
        let query = |path: &str| match input {
            Value::Object(q) => query_shape(path, q),
            _ => panic!("a query is an object: {case}"),
        };
        let checked = match case["schema"].as_str().unwrap() {
            "none" => body_shape("/deploy", input),
            "hours" => query("/overview"),
            "logs" => query("/logs"),
            "changelog" => query("/updates/changelog"),
            "action" => query("/claude/action"),
            "queue" => body_shape("/updates/queue", input),
            "run" => body_shape("/updates/run", input),
            "command" => body_shape("/machines/:id/command", input),
            "restart" => body_shape("/claude/restart", input),
            "session" => body_shape("/claude/session", input),
            "machineParam" => params_shape(&[("id".into(), input["id"].as_str().unwrap().into())]),
            other => panic!("unknown schema {other}"),
        };
        let mut said = checked.err().map(|(at, why)| {
            if at.is_empty() {
                why
            } else {
                format!("{at}: {why}")
            }
        });
        let mut want = case["refusal"].as_str().map(str::to_owned);
        // Two unknown keys are named in the input's order there, sorted here.
        for text in [&mut said, &mut want].into_iter().flatten() {
            if let Some((head, keys)) = text.split_once("keys: ") {
                let mut keys: Vec<&str> = keys.split(", ").collect();
                keys.sort_unstable();
                *text = format!("{head}keys: {}", keys.join(", "));
            }
        }
        assert_eq!(said, want, "{case}");
    }
}

#[test]
fn a_token_is_read_from_one_bearer_header() {
    let of = |values: &[&str]| {
        let mut h = hyper::HeaderMap::new();
        for v in values {
            h.append(header::AUTHORIZATION, v.parse().unwrap());
        }
        bearer(&h)
    };
    assert_eq!(of(&["Bearer dnode_a"]).as_deref(), Some("dnode_a"));
    assert_eq!(of(&["bEARER  \tdnode_a"]).as_deref(), Some("dnode_a"));
    for no in ["Bearer", "Bearer ", "Bearerdnode_a", "Basic dnode_a", ""] {
        assert_eq!(of(&[no]), None, "{no:?}");
    }
    assert_eq!(of(&["Bearer a", "Bearer b"]), None);
    assert_eq!(of(&[]), None);
    assert!(device(&format!(
        "ddevice_{}",
        "a-_9".repeat(11).split_at(43).0
    )));
    assert!(!device("ddevice_short"));
    assert!(!device(&format!("ddevice_{}", "=".repeat(43))));
}

#[test]
fn who_reads_the_logs_is_bound_to_the_credential() {
    let device = |digest: &str| Credential::Device {
        digest: digest.into(),
        method: "GET".into(),
        route: "/api/v1/logs".into(),
        operation: None,
    };
    let node = Credential::Node { digest: "a".into() };
    let id = "0123456789abcdef";
    assert_ne!(device("a").principal(id), device("b").principal(id));
    assert_ne!(device("a").principal(id), node.principal(id));
    assert_eq!(
        node.principal(id),
        sha(r#"["phone","0123456789abcdef","approved"]"#)
    );
}
