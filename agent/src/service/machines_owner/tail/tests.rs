use super::*;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../controller/roster/roster.json")).unwrap()
}

/// A camelCase record (the fixture's, Node's) as the registry keeps it.
fn image_of(r: &Value) -> Image {
    let names = [
        ("id", "id"),
        ("publicKey", "public_key"),
        ("state", "state"),
        ("hostname", "hostname"),
        ("os", "os"),
        ("arch", "arch"),
        ("agentVersion", "agent_version"),
        ("mac", "mac"),
        ("lanIp", "lan_ip"),
        ("firstSeenAt", "first_seen_at"),
        ("lastSeenAt", "last_seen_at"),
        ("approvedAt", "approved_at"),
        ("approvedBy", "approved_by"),
        ("revokedAt", "revoked_at"),
        ("policy", "policy"),
        ("policyChangedBy", "policy_changed_by"),
        ("policyChangedAt", "policy_changed_at"),
        ("device", "device"),
    ];
    names
        .iter()
        .map(|(camel, column)| ((*column).to_owned(), r[*camel].clone()))
        .collect()
}

fn row(id: &str, state: &str, mac: Option<&str>, policy: Value) -> Image {
    let mut i = Image::new();
    i.insert("id".into(), json!(id));
    i.insert("state".into(), json!(state));
    i.insert("hostname".into(), json!("Ada's Laptop"));
    i.insert("os".into(), json!("macos"));
    i.insert("mac".into(), json!(mac));
    i.insert("lan_ip".into(), json!("192.0.2.7"));
    i.insert("policy".into(), policy);
    i
}

#[test]
fn the_set_from_the_registry_is_the_set_the_fixture_expects() {
    let f = fixture();
    let images: Vec<Image> = f["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(image_of)
        .collect();
    let set = desired_from(&images, "home.arpa", "example.test").unwrap();
    let mut want: SetDesired =
        serde_json::from_value(json!({"nodes": f["desired"].clone()})).unwrap();
    want.nodes.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(set, want);
    // The same set the roster plan reads from camelCase records.
    let records = serde_json::from_value(f["records"].clone()).unwrap();
    assert_eq!(
        crate::controller::roster::desired::set(records, "home.arpa", "example.test").unwrap(),
        set
    );
}

#[test]
fn one_unreadable_row_refuses_the_whole_set() {
    let f = fixture();
    let mut images: Vec<Image> = f["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(image_of)
        .collect();
    images[0].insert("public_key".into(), json!("not a key"));
    assert!(desired_from(&images, "home.arpa", "example.test").is_err());
    images[0].remove("public_key");
    images[0].insert("unknown".into(), json!(1));
    assert!(desired_from(&images, "home.arpa", "example.test").is_err());
}

#[test]
fn the_household_names_its_own_macs() {
    let text = "# reservations\n\nAA:bb:cc:dd:ee:01,tv\n 11:22:33:44:55:66 , 192.0.2.9, nas\nnot-a-mac,x\n";
    let macs = macs_of(text);
    assert_eq!(
        macs.into_iter().collect::<Vec<_>>(),
        ["11:22:33:44:55:66", "aa:bb:cc:dd:ee:01"]
    );
    assert!(macs_of("").is_empty());
}

#[test]
fn dhcp_lines_are_the_approved_rows_the_household_does_not_name() {
    let rows = vec![
        row(
            "00000000000000b2",
            "approved",
            Some("AA:BB:CC:DD:EE:02"),
            json!({"name": "mbp", "pinAddress": true}),
        ),
        row(
            "00000000000000a1",
            "approved",
            Some("AA:BB:CC:DD:EE:01"),
            json!({}),
        ),
        row(
            "00000000000000c3",
            "revoked",
            Some("AA:BB:CC:DD:EE:03"),
            json!({}),
        ),
        row("00000000000000d4", "approved", None, json!({})),
        row(
            "00000000000000e5",
            "approved",
            Some("AA:BB:CC:DD:EE:05"),
            json!({"pinAddress": false}),
        ),
    ];
    let household: BTreeSet<String> = ["aa:bb:cc:dd:ee:05".to_owned()].into();
    let slug = crate::controller::roster::slug("Ada's Laptop");
    assert_eq!(
        dhcp_document(&rows, &household),
        format!("AA:BB:CC:DD:EE:01,{slug}\nAA:BB:CC:DD:EE:02,192.0.2.7,mbp\n")
    );
    assert_eq!(dhcp_document(&rows[2..3], &BTreeSet::new()), "");
}

#[test]
fn a_sighting_moves_only_what_it_reported() {
    let mut i = row("00000000000000a1", "approved", Some("aa"), json!({}));
    i.insert("arch".into(), json!("arm64"));
    i.insert(
        "last_seen_at".into(),
        json!("2026-12-20T10:00:00.000000+00:00"),
    );
    // No hello: nothing.
    assert!(observed(&i, &json!({"hostname": null, "os": "linux"})).is_none());
    let seen = json!({
        "hostname": "Ada's Laptop", "os": "macos", "arch": null, "agent_version": "0.41.0",
        "mac": "bb", "lan_ip": "192.0.2.7", "last_seen": "2026-12-20T10:01:00Z"
    });
    let moved = observed(&i, &seen).unwrap();
    assert_eq!(
        Value::Object(moved),
        json!({"agent_version": "0.41.0", "mac": "bb", "last_seen_at": "2026-12-20T10:01:00Z"})
    );
    // An older sighting is no move; the same facts are none.
    let mut same = seen.clone();
    same["agent_version"] = Value::Null;
    same["mac"] = json!("aa");
    same["last_seen"] = json!("2026-12-20T09:00:00Z");
    assert!(observed(&i, &same).is_none());
    // A row never seen takes any sighting.
    i.remove("last_seen_at");
    assert!(observed(&i, &same).unwrap().contains_key("last_seen_at"));
}

#[test]
fn a_phones_facts_keep_what_it_did_not_say() {
    let at = "2026-12-20T10:00:00.000Z";
    assert!(device_facts(&json!({"status": null, "telemetry": null}), None, at).is_none());
    let d = json!({
        "model": "iPhone17,1", "agent_version": null,
        "status": {"os_version": "26.1", "version": "1.2", "memory_bytes": 8},
        "telemetry": {
            "machine": {"model": null},
            "battery": {"percent": 80, "charging": false},
            "memory": {"total_bytes": null},
            "disks": [
                {"total_bytes": 100, "free_bytes": 1},
                {"total_bytes": 200, "free_bytes": 2},
                {"total_bytes": 200, "free_bytes": 3}
            ],
            "accessories": [
                {"kind": "watch", "name": "W", "model": "Watch7,1", "os_version": "watchOS 26.1",
                 "os_build": "23S37", "battery": null, "storage_total_bytes": null,
                 "storage_free_bytes": null, "sampled_at": "bad"},
                {"kind": "unknown", "name": "?"}
            ]
        }
    });
    let f = device_facts(&d, None, at).unwrap();
    assert_eq!(f["model"], "iPhone17,1");
    assert_eq!(f["appVersion"], "1.2");
    assert_eq!(f["memoryBytes"], 8);
    assert_eq!(f["storage"], json!({"totalBytes": 200, "freeBytes": 2}));
    assert_eq!(f["battery"], json!({"percent": 80, "charging": false}));
    assert_eq!(
        f["accessories"],
        json!([{"kind": "watch", "name": "W", "model": "Watch7,1", "osVersion": "26.1",
                "osBuild": "23S37", "battery": null, "storage": null, "at": at}])
    );
    // Only a status this time: the rest is the row's.
    let later = "2026-12-20T10:01:00.000Z";
    let g = device_facts(
        &json!({"status": {"os_version": ""}, "telemetry": null}),
        Some(&f),
        later,
    )
    .unwrap();
    assert_eq!(g["osVersion"], "26.1");
    assert_eq!(g["battery"], f["battery"]);
    assert_eq!(g["accessories"], f["accessories"]);
    assert_eq!(g["at"], later);
    assert!(same_device(&g, Some(&f)));
    let mut old = f.clone();
    old.as_object_mut().unwrap().remove("accessories");
    let mut none = g.clone();
    none["accessories"] = json!([]);
    assert!(same_device(&none, Some(&old)));
    assert!(!same_device(&g, None));
}

#[test]
fn a_settings_request_names_the_three_keys() {
    let set = policy_set(
        &json!({"awake_hold": true, "santree": false, "claude_remote_control": null, "other": true}),
    );
    assert_eq!(
        Value::Object(set),
        json!({"awakeHold": true, "santree": false})
    );
    assert!(policy_set(&json!({})).is_empty());
}

#[test]
fn a_held_runner_pin_is_the_same_archive_and_digest() {
    let pin = json!({"version": "v2.330.0", "url": "u", "size": 1, "sha256": "s"});
    assert!(pin_held(
        Some(&json!({"url": "u", "sha256": "s", "version": "v2.329.0"})),
        &pin
    ));
    assert!(!pin_held(Some(&json!({"url": "u", "sha256": "t"})), &pin));
    assert!(!pin_held(None, &pin));
}

#[test]
fn a_root_answer_reads_as_the_app_read_it() {
    assert_eq!(
        root_answer_text(&json!({"outcome": "refused", "detail": ""}), "nodes-dhcp"),
        "nodes-dhcp refused"
    );
    assert_eq!(
        root_answer_text(&json!({"outcome": "failed", "detail": "no"}), "nodes-dhcp"),
        "no"
    );
}

/// The setting is the store's row: written under the owner's fence, in the
/// app's spelling, and read back as a lost write's evidence.
#[test]
fn the_box_providers_are_a_row_of_the_store() {
    use crate::controller::decisions::exec::mirror;
    let dir = std::env::temp_dir().join(format!("box-setting-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::open(&dir.join("core.sqlite")).unwrap();
    mirror::converge(&mut store).unwrap();
    own_settings(&mut store).unwrap();
    let owner = store.machines_owner().unwrap().unwrap();
    let value = json!({"subgen": {"offer": true, "models": {"whisper": {"alias": "stt"}}}});
    assert!(!setting_holds(&store, "providers.box", &value).unwrap());
    write_setting(&mut store, owner.fence(), "providers.box", &value).unwrap();
    assert!(setting_holds(&store, "providers.box", &value).unwrap());
    assert!(!setting_holds(&store, "providers.box", &json!({})).unwrap());
    let row = &store.game_images(Table::Settings).unwrap()[0];
    assert!(row.starts_with(
        r#"{"key": "providers.box", "value": {"subgen": {"offer": true, "models": {"whisper": {"alias": "stt"}}}}, "updated_at": ""#
    ));
    assert!(write_setting(&mut store, owner.fence(), "theme", &value).is_err());
    assert!(setting_holds(&store, "theme", &value).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A machine that left while this host's enrollment is not the controller's
/// keeps its token and tunnel: each is recorded once, in the census's file,
/// beside the store; a bad id or step records nothing.
#[test]
fn an_undone_cleanup_is_owed_to_the_census() {
    let dir = std::env::temp_dir().join(format!("cleanup-owed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = cleanup_owed_file(&dir.join("core.sqlite"));
    assert_eq!(file, dir.join("machines-cleanup-owed.json"));
    let _ = std::fs::remove_file(&file);
    owe_cleanup(&file, "00aa11bb22cc33dd", "tunnel").unwrap();
    owe_cleanup(&file, "00aa11bb22cc33dd", "token").unwrap();
    owe_cleanup(&file, "00aa11bb22cc33dd", "token").unwrap();
    owe_cleanup(&file, "0011223344556677", "token").unwrap();
    assert!(owe_cleanup(&file, "../x", "token").is_err());
    assert!(owe_cleanup(&file, "0011223344556677", "row").is_err());
    let owed: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(
        owed,
        json!({"0011223344556677": ["token"], "00aa11bb22cc33dd": ["token", "tunnel"]})
    );
    assert!(!dir.join("machines-cleanup-owed.json.tmp").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
