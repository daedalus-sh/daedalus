//! Fixtures from core/site/network-edit.ts and network-file.ts (and their
//! tests, network-edit.test.ts / network-file.test.ts), answered as the app's
//! functions answer them.
use super::*;
use serde_json::json;

fn j(s: &str) -> J {
    reports::parse(s).unwrap()
}
fn s(v: &J) -> String {
    reports::stringify(Some(v))
}
fn facts() -> Facts {
    Facts(j(r#"{
        "exits": {
            "gluetun": {"tenants": ["qbittorrent", "prowlarr"]},
            "gluetun-argus": {"tenants": []}
        },
        "runs": {
            "qbittorrent": {"app": null, "exit": "gluetun", "eligible": ["gluetun", "gluetun-argus"]},
            "argus": {"app": "argus", "exit": "gluetun-argus", "eligible": ["gluetun-argus"]},
            "argus-worker": {"app": "argus", "exit": "gluetun-argus", "eligible": ["gluetun-argus", "gluetun"]}
        },
        "proxies": {
            "hermes": {"allowed": ["squid", "tinyproxy"]}
        }
    }"#))
}
const FILE: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\n  \"allocations\": {\n    \"ports\": {}\n  },\n  \"exits\": {\n    \"gluetun\": {\n      \"vault\": \"downloads\"\n    }\n  },\n  \"overrides\": {}\n}\n";

fn edit(v: Value) -> Edit {
    decode_edit(&v).unwrap()
}
fn base() -> Editable {
    editable_of(&body(FILE).unwrap())
}

#[test]
fn a_managed_body_drops_its_header_fields() {
    assert_eq!(
        s(&body(FILE).unwrap()),
        r#"{"allocations":{"ports":{}},"exits":{"gluetun":{"vault":"downloads"}},"overrides":{}}"#
    );
    // Not the header line, not JSON, or a part that is no object.
    assert!(body("{\"version\":1}").is_none());
    assert!(body("{\"managedBy\":\"daedalus\",\"version\":1,").is_none());
    assert!(body("{\"managedBy\":\"daedalus\",\"version\":1,\"exits\":[]}").is_none());
}

#[test]
fn the_member_decodes_only_whole() {
    assert!(decode_editable(Some(&j(r#"{"exits":{},"overrides":{}}"#))).is_some());
    for bad in [
        r#"{"exits":{}}"#,
        r#"{"exits":{},"overrides":{},"x":1}"#,
        r#"{"exits":[],"overrides":{}}"#,
        r#"{"exits":{},"other":{}}"#,
        "null",
        "[]",
    ] {
        assert!(decode_editable(Some(&j(bad))).is_none(), "{bad}");
    }
}

#[test]
fn the_view_of_no_draft_is_the_committed_file() {
    let committed = Committed::Read(FILE.into());
    assert_eq!(
        s(&view(&committed, None)),
        concat!(
            r#"{"committed":{"exits":{"gluetun":{"vault":"downloads"}},"overrides":{}},"#,
            r#""desired":{"exits":{"gluetun":{"vault":"downloads"}},"overrides":{}},"#,
            r#""changes":[],"blocked":null}"#
        )
    );
    // No file: empty parts, both sides.
    assert_eq!(
        s(&view(&Committed::Missing, None)),
        r#"{"committed":{"exits":{},"overrides":{}},"desired":{"exits":{},"overrides":{}},"changes":[],"blocked":null}"#
    );
    // A file that cannot be read: committed null, and a member is blocked.
    let member = j(r#"{"exits":{},"overrides":{}}"#);
    assert_eq!(
        s(&view(&Committed::Unreadable, Some(&member))),
        format!(
            r#"{{"committed":null,"desired":{{"exits":{{}},"overrides":{{}}}},"changes":[],"blocked":{}}}"#,
            s(&jstr(UNREADABLE))
        )
    );
    // A member that does not decode: blocked as INVALID, desired the base.
    let bad = j(r#"{"exits":{}}"#);
    assert!(s(&view(&committed, Some(&bad))).ends_with(&format!(
        r#""changes":[],"blocked":{}}}"#,
        s(&jstr(INVALID))
    )));
}

#[test]
fn the_bar_reads_each_difference_in_its_order() {
    let committed = Committed::Read(FILE.into());
    let member = j(r#"{
        "exits": {"zeta": {"vault": "z"}, "gluetun": {"vault": "other"}},
        "overrides": {
            "runs": {"qbittorrent": {"exit": "gluetun-argus"}, "odd": 1},
            "apps": {"argus": {"exit": "gluetun"}},
            "proxies": {"hermes": "squid", "other": 2},
            "web": {"x": true}
        }
    }"#);
    let Plan::Fields(words) = plan(&committed, Some(&member)) else {
        panic!("a plan");
    };
    assert_eq!(
        words,
        [
            "exit gluetun changed",
            "exit zeta added",
            "argus (all its containers) through gluetun",
            "hermes through squid",
            "other changed",
            "odd changed",
            "qbittorrent through gluetun-argus",
            "x changed",
        ]
    );
    // Undone: each id back on its default.
    let before = j(
        r#"{"overrides":{"runs":{"a":{"exit":"e"}},"apps":{"b":{"exit":"e"}},"proxies":{"c":"p"},"web":3}}"#,
    );
    let after = j(r#"{"overrides":{"web":{}}}"#);
    assert_eq!(
        words_of(&before, &after),
        [
            "b (all its containers) on their default exit",
            "c without a forward proxy",
            "a on its default exit",
            "overrides.web changed",
        ]
    );
    // The same parts in another key order, or 1 and 1.0: no change.
    let same_member = j(r#"{"overrides":{},"exits":{"gluetun":{"vault":"downloads"}}}"#);
    assert_eq!(plan(&committed, Some(&same_member)), Plan::Nothing);
    assert_eq!(plan(&committed, Some(&J::Null)), Plan::Nothing);
}
fn words_of(before: &J, after: &J) -> Vec<String> {
    words(before, after)
}

#[test]
fn edits_are_admitted_as_is_network_edit_admits_them() {
    assert_eq!(
        edit(json!({"kind": "run", "id": "qbittorrent", "exit": null})),
        Edit::Run {
            id: "qbittorrent".into(),
            exit: None
        }
    );
    for bad in [
        json!({"kind": "run", "id": "a"}),
        json!({"kind": "run", "id": "a", "exit": null, "x": 1}),
        json!({"kind": "run", "id": "", "exit": null}),
        json!({"kind": "app", "id": "a", "exit": "b".repeat(201)}),
        json!({"kind": "proxy", "id": "a", "exit": null}),
        json!({"kind": "addExit", "name": "a", "vault": "b", "keyExpiry": "c", "reminderDates": vec!["d"; 13]}),
        json!({"kind": "addExit", "name": "a", "vault": "b", "keyExpiry": "c", "reminderDates": [1]}),
        json!({"kind": "removeExit"}),
        json!({"kind": "other", "name": "a"}),
        json!(["kind"]),
        Value::Null,
    ] {
        assert!(decode_edit(&bad).is_none(), "{bad}");
    }
}

#[test]
fn a_run_moves_only_where_its_module_allows() {
    let f = facts();
    let moved = apply_edit(
        &base(),
        &edit(json!({"kind": "run", "id": "qbittorrent", "exit": "gluetun-argus"})),
        &f,
    )
    .unwrap();
    assert_eq!(
        s(&moved.value()),
        r#"{"exits":{"gluetun":{"vault":"downloads"}},"overrides":{"runs":{"qbittorrent":{"exit":"gluetun-argus"}}}}"#
    );
    // Back to its default: the section goes with its last row.
    let back = apply_edit(
        &moved,
        &edit(json!({"kind": "run", "id": "qbittorrent", "exit": null})),
        &f,
    )
    .unwrap();
    assert_eq!(s(&back.overrides), "{}");
    for refused in [
        json!({"kind": "run", "id": "argus", "exit": "gluetun"}),
        json!({"kind": "run", "id": "nobody", "exit": null}),
        // `facts.runs.constructor` is a function: no `eligible` to ask.
        json!({"kind": "run", "id": "constructor", "exit": "gluetun"}),
    ] {
        assert!(
            apply_edit(&base(), &edit(refused.clone()), &f).is_none(),
            "{refused}"
        );
    }
    // …but moving it to its default asks nothing of it, as in the app.
    assert!(apply_edit(
        &base(),
        &edit(json!({"kind": "run", "id": "constructor", "exit": null})),
        &f
    )
    .is_some());
}

#[test]
fn an_app_moves_all_its_containers_or_none() {
    let f = facts();
    assert!(apply_edit(
        &base(),
        &edit(json!({"kind": "app", "id": "argus", "exit": "gluetun"})),
        &f
    )
    .is_none());
    let moved = apply_edit(
        &base(),
        &edit(json!({"kind": "app", "id": "argus", "exit": "gluetun-argus"})),
        &f,
    )
    .unwrap();
    assert_eq!(
        s(&moved.overrides),
        r#"{"apps":{"argus":{"exit":"gluetun-argus"}}}"#
    );
    assert!(apply_edit(
        &base(),
        &edit(json!({"kind": "app", "id": "nobody", "exit": null})),
        &f
    )
    .is_none());
}

#[test]
fn a_proxy_is_chosen_only_for_a_direct_client() {
    let f = facts();
    let chosen = apply_edit(
        &base(),
        &edit(json!({"kind": "proxy", "id": "hermes", "peer": "squid"})),
        &f,
    )
    .unwrap();
    assert_eq!(s(&chosen.overrides), r#"{"proxies":{"hermes":"squid"}}"#);
    for refused in [
        json!({"kind": "proxy", "id": "hermes", "peer": "other"}),
        json!({"kind": "proxy", "id": "qbittorrent", "peer": null}),
        json!({"kind": "proxy", "id": "nobody", "peer": null}),
        json!({"kind": "proxy", "id": "toString", "peer": null}),
    ] {
        assert!(
            apply_edit(&base(), &edit(refused.clone()), &f).is_none(),
            "{refused}"
        );
    }
}

#[test]
fn an_exit_is_added_once_with_its_dates() {
    let f = facts();
    let add = |v: Value| apply_edit(&base(), &edit(v), &f);
    let added = add(json!({
        "kind": "addExit", "name": "wg-two", "vault": "two",
        "keyExpiry": "2028-02-29", "reminderDates": ["2028-01-01", "2027-12-01"]
    }))
    .unwrap();
    assert_eq!(
        s(&added.exits),
        r#"{"gluetun":{"vault":"downloads"},"wg-two":{"keyExpiry":"2028-02-29","reminderDates":["2028-01-01","2027-12-01"],"vault":"two"}}"#
    );
    let row = |name: &str, vault: &str, expiry: &str, dates: Value| json!({"kind": "addExit", "name": name, "vault": vault, "keyExpiry": expiry, "reminderDates": dates});
    for refused in [
        row("Upper", "two", "2028-01-01", json!(["2027-01-01"])),
        row("x-exporter", "two", "2028-01-01", json!(["2027-01-01"])),
        row("gluetun", "two", "2028-01-01", json!(["2027-01-01"])),
        // `"constructor" in exits` is true in JavaScript.
        row("constructor", "two", "2028-01-01", json!(["2027-01-01"])),
        row("wg-two", "downloads", "2028-01-01", json!(["2027-01-01"])),
        row("wg-two", "Two", "2028-01-01", json!(["2027-01-01"])),
        row("wg-two", "two", "2027-02-29", json!(["2027-01-01"])),
        row("wg-two", "two", "2028-01-01", json!([])),
        row("wg-two", "two", "2028-01-01", json!(["2028-01-01"])),
        row("wg-two", "two", "2028-01-01", json!(["2027-13-01"])),
    ] {
        assert!(add(refused.clone()).is_none(), "{refused}");
    }
}

#[test]
fn an_exit_is_removed_only_when_nothing_uses_it() {
    let f = facts();
    let mut current = base();
    put_member(
        &mut current.exits,
        &u("gluetun-argus"),
        j(r#"{"vault":"argus"}"#),
    );
    let removed = apply_edit(
        &current,
        &edit(json!({"kind": "removeExit", "name": "gluetun-argus"})),
        &f,
    )
    .unwrap();
    assert_eq!(s(&removed.exits), r#"{"gluetun":{"vault":"downloads"}}"#);
    // Tenants, a move in the draft, or no such exit.
    assert!(apply_edit(
        &current,
        &edit(json!({"kind": "removeExit", "name": "gluetun"})),
        &f
    )
    .is_none());
    let mut moving = current.clone();
    put_member(
        &mut moving.overrides,
        &u("apps"),
        j(r#"{"argus":{"exit":"gluetun-argus"}}"#),
    );
    assert!(apply_edit(
        &moving,
        &edit(json!({"kind": "removeExit", "name": "gluetun-argus"})),
        &f
    )
    .is_none());
    assert!(apply_edit(
        &current,
        &edit(json!({"kind": "removeExit", "name": "nothing"})),
        &f
    )
    .is_none());
    // `"valueOf" in exits`: found, nothing carried, and the delete is a no-op.
    let kept = apply_edit(
        &current,
        &edit(json!({"kind": "removeExit", "name": "valueOf"})),
        &f,
    )
    .unwrap();
    assert_eq!(s(&kept.value()), s(&current.value()));
}

#[test]
fn calendar_dates_are_checked_as_allocations_nix_reads_them() {
    for ok in ["2028-02-29", "2000-02-29", "1999-12-31", "9999-01-01"] {
        assert!(is_date(ok), "{ok}");
    }
    for bad in [
        "1900-02-29",
        "2027-02-29",
        "2027-04-31",
        "0999-01-01",
        "2027-1-01",
        "2027-01-01\n",
        "２０２７-01-01",
    ] {
        assert!(!is_date(bad), "{bad}");
    }
}

#[test]
fn a_save_lays_the_member_over_the_draft_or_drops_it() {
    let f = facts();
    let committed = Committed::Read(FILE.into());
    let site =
        json!({"identity": {"baseDomain": "example.org"}, "network": {"lanIp": "192.168.0.2"}});
    let run = edit(json!({"kind": "run", "id": "qbittorrent", "exit": "gluetun-argus"}));
    // An empty draft takes the site document as the app's desired one.
    let (stored, bytes) = save_once(&run, &f, &committed, None, Some(&site), &site).unwrap();
    assert_eq!(
        bytes.as_deref().unwrap(),
        concat!(
            r#"{"identity":{"baseDomain":"example.org"},"network":{"lanIp":"192.168.0.2"},"#,
            r#""networkFile":{"exits":{"gluetun":{"vault":"downloads"}},"overrides":{"runs":{"qbittorrent":{"exit":"gluetun-argus"}}}}}"#
        )
    );
    match written(Write::Written { revision: 2 }, &committed, stored).unwrap() {
        Saved::Written(answer) => assert_eq!(
            s(&answer),
            concat!(
                r#"{"committed":{"exits":{"gluetun":{"vault":"downloads"}},"overrides":{}},"#,
                r#""desired":{"exits":{"gluetun":{"vault":"downloads"}},"overrides":{"runs":{"qbittorrent":{"exit":"gluetun-argus"}}}},"#,
                r#""changes":["qbittorrent through gluetun-argus"],"blocked":null}"#
            )
        ),
        Saved::Conflict => panic!("written"),
    }
    // A draft that holds the move: the edit back drops the member, and the
    // whole draft when the site fields are as committed too.
    let draft = j(&bytes.unwrap());
    let undo = edit(json!({"kind": "run", "id": "qbittorrent", "exit": null}));
    let (stored, bytes) = save_once(
        &undo,
        &f,
        &committed,
        Some(draft.clone()),
        Some(&site),
        &site,
    )
    .unwrap();
    assert!(stored.is_none() && bytes.is_none());
    // …but kept, without the member, while a site field differs.
    let desired =
        json!({"identity": {"baseDomain": "example.net"}, "network": {"lanIp": "192.168.0.2"}});
    let (_, bytes) = save_once(&undo, &f, &committed, Some(draft), Some(&site), &desired).unwrap();
    assert_eq!(
        bytes.as_deref().unwrap(),
        r#"{"identity":{"baseDomain":"example.org"},"network":{"lanIp":"192.168.0.2"}}"#
    );
    // A conflict is another attempt; a store that lost the draft, the 500.
    assert!(matches!(
        written(Write::Conflict { revision: 3 }, &committed, None).unwrap(),
        Saved::Conflict
    ));
    assert!(written(
        Write::NotOwner {
            owner: Owner::MovingOut
        },
        &committed,
        None
    )
    .is_err());
}

#[test]
fn a_save_refuses_what_the_app_throws_over() {
    let f = facts();
    let site = json!({});
    let run = edit(json!({"kind": "run", "id": "qbittorrent", "exit": null}));
    // network.json unreadable, or not a managed file.
    assert!(save_once(&run, &f, &Committed::Unreadable, None, None, &site).is_err());
    assert!(save_once(&run, &f, &Committed::Read("{}".into()), None, None, &site).is_err());
    // A member that does not decode.
    let draft = j(r#"{"networkFile":{"exits":{}}}"#);
    assert!(save_once(&run, &f, &Committed::Missing, Some(draft), None, &site).is_err());
    // A refused edit.
    let bad = edit(json!({"kind": "run", "id": "nobody", "exit": null}));
    assert!(save_once(&bad, &f, &Committed::Missing, None, None, &site).is_err());
}

#[tokio::test]
async fn the_facts_are_the_connectivity_export() {
    let dir = std::env::temp_dir().join(format!("g-network-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let write = |v: Value| {
        std::fs::write(dir.join("connectivity.json"), v.to_string()).unwrap();
    };
    write(
        json!({"domain": "connectivity", "schemaVersion": 1, "data": {"exits": {}, "runs": {}, "proxies": {}}}),
    );
    assert!(read_facts(Some(&dir)).await.is_some());
    for bad in [
        json!({"domain": "other", "schemaVersion": 1, "data": {"exits": {}, "runs": {}, "proxies": {}}}),
        json!({"domain": "connectivity", "schemaVersion": 2, "data": {"exits": {}, "runs": {}, "proxies": {}}}),
        json!({"domain": "connectivity", "schemaVersion": 1, "data": {"exits": {}, "runs": []}}),
    ] {
        write(bad.clone());
        assert!(read_facts(Some(&dir)).await.is_none(), "{bad}");
    }
    assert!(read_facts(None).await.is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn a_save_is_checked_before_anything_is_read() {
    let ctx = Context {
        export: None,
        zoneinfo: "/etc/zoneinfo".into(),
        labels: None,
        feeds: None,
        bridge_status: None,
        matrix_status: None,
    };
    assert_eq!(
        save_network_edit_entry(&ctx, json!({"kind": "run"}))
            .await
            .unwrap_err(),
        OpError::Invalid
    );
    // No grant (a write outside a request Node granted): refused.
    assert_eq!(
        save_network_edit_entry(&ctx, json!({"kind": "removeExit", "name": "a"}))
            .await
            .unwrap_err(),
        OpError::Failed
    );
}
