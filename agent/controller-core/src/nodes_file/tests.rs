use super::*;
use serde_json::json;

fn fixture() -> Value {
    serde_json::from_str(include_str!("resolve.json")).unwrap()
}

#[test]
fn resolves_and_renders_as_node_does() {
    // Recorded from Node's own nodesForFile body and renderNodesFile.
    let all = fixture();
    let cases = all.as_object().unwrap();
    assert_eq!(cases.len(), 4);
    for (name, case) in cases {
        let rows = resolve(&case["table"]).unwrap();
        assert_eq!(rows, case["rows"], "{name}: rows");
        let bytes = String::from_utf8(render(&rows).unwrap()).unwrap();
        assert_eq!(bytes, case["bytes"].as_str().unwrap(), "{name}: bytes");
        let held: Bindings = serde_json::from_value(case["bindings"].clone()).unwrap();
        let bound =
            String::from_utf8(render_with(&rows, &nodes::carry(&held, &rows)).unwrap()).unwrap();
        assert_eq!(bound, case["bound"].as_str().unwrap(), "{name}: bound");
    }
}

#[test]
fn slugs_as_node_does() {
    for (from, to) in [
        ("Alex’s MacBook Pro (2)", "alexs-macbook-pro-2"),
        ("SANTI-PC", "santi-pc"),
        ("--", ""),
        ("", ""),
        ("a'b", "ab"),
        ("a ' b", "a-b"),
    ] {
        assert_eq!(slug(from), to, "{from}");
    }
}

fn table() -> Value {
    json!([
        {"id":"00000000000000a1","state":"approved","os":"windows","hostname":"GPU",
         "policy":{"name":"gpu","providers":{"lemonade":{"offer":true,"models":{
             "Qwen3-8B-GGUF":{"alias":"chat"},"Gemma-3-4b-it-GGUF":{"alias":"small"}}}}}},
        {"id":"00000000000000b2","state":"approved","os":"macos","hostname":"Desk",
         "policy":{"providers":{"lemonade":{"port":14000,"offer":true,"models":{
             "Llama-3-8B":{"alias":"chat"},"Withheld":{"alias":"small","offer":false}}}}}},
        {"id":"00000000000000c3","state":"revoked","os":"linux","hostname":"old",
         "policy":{"providers":{"lemonade":{"offer":true,"models":{"x":{"alias":"chat"}}}}}},
        {"id":"00000000000000d4","state":"approved","os":"ios","hostname":"Phone","policy":{}}
    ])
}

#[test]
fn plans_against_the_committed_base() {
    let t = table();
    let first = plan(&t, None, "absent").unwrap();
    assert!(first.changed);
    assert_eq!(first.base, "absent");
    assert_eq!(first.sha256, sha256_hex(first.bytes.as_bytes()));
    assert_eq!(
        first.fields,
        [
            "gpu joined (offers lemonade)",
            "desk joined (offers lemonade)"
        ]
    );
    // The same rows over what they made: nothing to write.
    let base = sha256_hex(first.bytes.as_bytes());
    let again = plan(&t, Some(first.bytes.as_bytes()), &base).unwrap();
    assert!(!again.changed);
    assert!(again.fields.is_empty());
    // A base read before another write landed.
    assert_eq!(
        plan(&t, Some(first.bytes.as_bytes()), "absent").unwrap_err(),
        Refusal::Stale
    );
    // A rename over the first file.
    let mut renamed = t.clone();
    renamed[1]["policy"]["name"] = json!("studio");
    let moved = plan(&renamed, Some(first.bytes.as_bytes()), &base).unwrap();
    assert!(moved.changed);
    assert_eq!(moved.fields, ["desk renamed studio"]);
    // No machines and no file: nix reads both the same.
    assert!(!plan(&json!([]), None, "absent").unwrap().changed);
}

#[test]
fn never_replaces_what_it_cannot_read_and_refuses_bad_rows() {
    let t = table();
    for bad in ["{", "{\"schemaVersion\":2,\"nodes\":[]}", ""] {
        let base = sha256_hex(bad.as_bytes());
        assert_eq!(
            plan(&t, Some(bad.as_bytes()), &base).unwrap_err(),
            Refusal::Committed
        );
    }
    for base in ["", "ABSENT", &"A".repeat(64), &"0".repeat(63)] {
        assert_eq!(plan(&t, None, base).unwrap_err(), Refusal::Invalid);
    }
    let mut twice = t.clone();
    twice[1]["policy"]["name"] = json!("gpu");
    assert_eq!(plan(&twice, None, "absent").unwrap_err(), Refusal::Invalid);
    assert_eq!(
        plan(&json!({}), None, "absent").unwrap_err(),
        Refusal::Invalid
    );
    let mut shape = t;
    shape[0]["policy"]["providers"]["lemonade"]["port"] = json!("13305");
    assert_eq!(plan(&shape, None, "absent").unwrap_err(), Refusal::Invalid);
}

#[test]
fn flags_an_alias_two_offered_models_claim() {
    let conflicts = alias_conflicts(&table());
    // `small` is withheld on desk and `chat` on the revoked machine does not
    // count: one conflict, two claims, the file still written.
    assert_eq!(
        conflicts,
        [AliasConflict {
            alias: "chat".into(),
            claims: vec![
                Claim {
                    node: "00000000000000a1".into(),
                    kind: "lemonade".into(),
                    model: "Qwen3-8B-GGUF".into()
                },
                Claim {
                    node: "00000000000000b2".into(),
                    kind: "lemonade".into(),
                    model: "Llama-3-8B".into()
                },
            ]
        }]
    );
    assert_eq!(plan(&table(), None, "absent").unwrap().conflicts, conflicts);
    // Not offering the provider releases its claims.
    let mut off = table();
    off[1]["policy"]["providers"]["lemonade"]["offer"] = json!(false);
    assert!(alias_conflicts(&off).is_empty());
}

#[test]
fn compares_the_file_with_the_table_machine_by_machine() {
    let t = table();
    let bytes = plan(&t, None, "absent").unwrap().bytes;
    let same = compare_table(&t, Some(bytes.as_bytes())).unwrap();
    assert!(same.equal(), "{same:?}");
    assert_eq!(same.machines.len(), 2);

    // The file from before a rename and a provider switched off, with a
    // machine since revoked.
    let mut now = t.clone();
    now[1]["policy"]["name"] = json!("studio");
    now[0]["state"] = json!("revoked");
    let mut later = t.clone();
    later[1]["policy"]["providers"]["lemonade"]["offer"] = json!(false);
    later[1]["policy"]["name"] = json!("studio");
    later
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"00000000000000e5","state":"approved",
        "os":"linux","hostname":"New Box","policy":{}}));
    let older = plan(&now, None, "absent").unwrap().bytes;
    let report = compare_table(&later, Some(older.as_bytes())).unwrap();
    assert!(!report.equal());
    assert_eq!(
        report.machines,
        [
            Machine::Missing {
                id: "00000000000000a1".into(),
                name: "gpu".into()
            },
            Machine::Differs {
                id: "00000000000000b2".into(),
                name: "studio".into(),
                fields: vec!["file offers lemonade, table does not".into()]
            },
            Machine::Missing {
                id: "00000000000000e5".into(),
                name: "new-box".into()
            },
        ]
    );
    let extra = compare_table(&now, Some(bytes.as_bytes())).unwrap();
    assert!(extra.machines.contains(&Machine::Extra {
        id: "00000000000000a1".into(),
        name: "gpu".into()
    }));
    assert!(extra.machines.contains(&Machine::Differs {
        id: "00000000000000b2".into(),
        name: "studio".into(),
        fields: vec!["name desk → studio".into()]
    }));

    assert!(compare_table(&json!([]), None).unwrap().equal());
    assert!(!compare_table(&t, None).unwrap().equal());
    assert_eq!(
        compare_table(&t, Some(b"{")).unwrap_err(),
        CompareError::File
    );
    // Same machines, other bytes (key order): equal by machine, not by bytes.
    let reordered = serde_json::to_vec(&serde_json::from_str::<Value>(&bytes).unwrap()).unwrap();
    let r = compare_table(&t, Some(&reordered)).unwrap();
    assert!(r.machines.iter().all(Machine::same) && !r.bytes_equal && !r.equal());
}

fn assign(alias: &str, expected: u64, machine: Option<&str>) -> Bind {
    Bind {
        alias: alias.into(),
        expected,
        floor: 0,
        machine: machine.map(str::to_owned),
        kind: "lemonade".into(),
        model: "Qwen3-8B-GGUF".into(),
        also: vec![],
        wake: false,
        outside: None,
    }
}

#[test]
fn a_binding_is_stored_with_its_revision_and_carried() {
    let t = table();
    let first = plan(&t, None, "absent").unwrap();
    let base = sha256_hex(first.bytes.as_bytes());
    let file = first.bytes.as_bytes();
    // Assign chat to gpu, from no binding (revision 0).
    let a = plan_bind(
        &t,
        Some(&assign("chat", 0, Some("00000000000000a1"))),
        Some(file),
        &base,
    )
    .unwrap();
    assert!(a.changed);
    assert_eq!(a.fields, ["chat served from gpu"]);
    let held = nodes::bindings_of(a.bytes.as_bytes()).unwrap();
    assert_eq!(held["chat"].revision, 1);
    assert_eq!(held["chat"].machine.as_deref(), Some("00000000000000a1"));
    // A write without a binding change carries it.
    let a_base = sha256_hex(a.bytes.as_bytes());
    let mut renamed = t.clone();
    renamed[1]["policy"]["name"] = json!("studio");
    let carried = plan(&renamed, Some(a.bytes.as_bytes()), &a_base).unwrap();
    assert_eq!(carried.fields, ["desk renamed studio"]);
    assert_eq!(nodes::bindings_of(carried.bytes.as_bytes()).unwrap(), held);
    // A page that read revision 0 is refused; revision 1 moves it to desk.
    assert_eq!(
        plan_bind(
            &t,
            Some(&assign("chat", 0, Some("00000000000000b2"))),
            Some(a.bytes.as_bytes()),
            &a_base
        )
        .unwrap_err(),
        Refusal::BindingStale
    );
    let moved = plan_bind(
        &t,
        Some(&assign("chat", 1, Some("00000000000000b2"))),
        Some(a.bytes.as_bytes()),
        &a_base,
    )
    .unwrap();
    assert_eq!(moved.fields, ["chat served from desk"]);
    let m_base = sha256_hex(moved.bytes.as_bytes());
    // Withdrawn: kept, no machine, revision 3; a reassignment is 4, never an old one.
    let off = plan_bind(
        &t,
        Some(&assign("chat", 2, None)),
        Some(moved.bytes.as_bytes()),
        &m_base,
    )
    .unwrap();
    assert_eq!(off.fields, ["chat unassigned"]);
    let held = nodes::bindings_of(off.bytes.as_bytes()).unwrap();
    assert_eq!(
        (held["chat"].machine.as_ref(), held["chat"].revision),
        (None, 3)
    );
    let o_base = sha256_hex(off.bytes.as_bytes());
    let back = plan_bind(
        &t,
        Some(&assign("chat", 3, Some("00000000000000a1"))),
        Some(off.bytes.as_bytes()),
        &o_base,
    )
    .unwrap();
    assert_eq!(
        nodes::bindings_of(back.bytes.as_bytes()).unwrap()["chat"].revision,
        4
    );
    // An alias only discovered can be withdrawn: that is recorded. One that
    // nothing ever served writes nothing.
    let mut small = assign("small", 0, None);
    let off = plan_bind(&t, Some(&small), Some(file), &base).unwrap();
    let held = nodes::bindings_of(off.bytes.as_bytes()).unwrap();
    assert_eq!(
        (held["small"].machine.as_ref(), held["small"].revision),
        (None, 1)
    );
    small.model.clear();
    assert!(
        !plan_bind(&t, Some(&small), Some(file), &base)
            .unwrap()
            .changed
    );
    // The writer follows revision 7 and an older file was restored: the next
    // assignment is newer than both.
    let mut after = assign("chat", 0, Some("00000000000000a1"));
    after.floor = 7;
    let held = plan_bind(&t, Some(&after), Some(file), &base).unwrap();
    assert_eq!(
        nodes::bindings_of(held.bytes.as_bytes()).unwrap()["chat"].revision,
        8
    );
    // A machine the rows do not hold (revoked, or a phone) is refused; this box is not.
    for gone in ["00000000000000c3", "00000000000000d4", "ffffffffffffffff"] {
        assert_eq!(
            plan_bind(&t, Some(&assign("chat", 0, Some(gone))), Some(file), &base).unwrap_err(),
            Refusal::Invalid
        );
    }
    let mut subgen = assign("stt", 0, Some("box"));
    subgen.kind = "subgen".into();
    subgen.model = "whisper".into();
    let b = plan_bind(&t, Some(&subgen), Some(file), &base).unwrap();
    assert_eq!(b.fields, ["stt served from this box"]);
    // A base read before the write is still stale before the revision is read.
    assert_eq!(
        plan_bind(
            &t,
            Some(&assign("chat", 1, None)),
            Some(a.bytes.as_bytes()),
            &base
        )
        .unwrap_err(),
        Refusal::Stale
    );
}

#[test]
fn a_schema_1_file_is_migrated_by_the_next_write_and_compares_equal_until_then() {
    let t = table();
    let v2 = plan(&t, None, "absent").unwrap().bytes;
    let v1 = v2
        .replace("\"schemaVersion\": 2", "\"schemaVersion\": 1")
        .replace(",\n  \"bindings\": {}\n}", "\n}");
    assert_ne!(v1, v2);
    assert!(compare_table(&t, Some(v1.as_bytes())).unwrap().equal());
    let base = sha256_hex(v1.as_bytes());
    let migrated = plan(&t, Some(v1.as_bytes()), &base).unwrap();
    assert!(migrated.changed);
    assert_eq!(migrated.fields, ["nodes.json format 2 (model bindings)"]);
    assert_eq!(migrated.bytes, v2);
}
