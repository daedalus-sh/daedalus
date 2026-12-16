//! Portable site contract. Synthetic fixtures only, outside the packaged agent.
//! This is the minimal nodes.json projection, not a replacement for legacy readers.
#[path = "site/reader.rs"]
mod reader;

use reader::Inventory;

const EMPTY: &str = include_str!("site/empty.json");
const PC: &str = include_str!("site/pc.json");
const HOST: &str = include_str!("site/host.json");

#[test]
fn initialization_is_explicit_and_tracked_data_is_required() {
    assert_eq!(Inventory::new().json(), EMPTY);
    assert!(Inventory::read(None, &[]).is_err());
    for field in ["nodes", "bindings", "managedBy", "version"] {
        let mut value: serde_json::Value = serde_json::from_str(EMPTY).unwrap();
        value.as_object_mut().unwrap().remove(field);
        assert!(
            Inventory::read(Some(&value.to_string()), &[]).is_err(),
            "{field}"
        );
    }
}

#[test]
fn site_has_no_implicit_local_contributor() {
    let empty = Inventory::read(Some(EMPTY), &[]).unwrap();
    assert!(empty.nodes.is_empty());
    let site = Inventory::read(Some(PC), &["pc-a"]).unwrap();
    assert_eq!(site.nodes.len(), 1);
    assert_eq!(site.json(), PC);
    assert!(Inventory::read(Some(PC), &[]).is_err());
}

#[test]
fn placement_is_independent_of_controller_and_display_name() {
    let host = Inventory::read(Some(HOST), &["server", "pc-a"]).unwrap();
    assert_eq!(host.json(), HOST);
    let mut portable = Inventory::read(Some(PC), &["pc-a"]).unwrap();
    portable.nodes.get_mut("pc-a").unwrap().name = "Renamed".into();
    let reloaded = Inventory::read(Some(&portable.json()), &["pc-a"]).unwrap();
    assert_eq!(reloaded.bindings, host.bindings);
    assert_eq!(reloaded.bindings["personal-chat"].machine, "pc-a");
}

#[test]
fn reject_ambiguous_or_incompatible_inputs() {
    for bad in [
        PC.replace("daedalus", "unknown"),
        PC.replace("version\":1", "version\":2"),
        PC.replace("revision\":7", "revision\":0"),
        PC.replace("revision\":7", "revision\":7,\"revision\":8"),
        PC.replace("pc-a", "PC-A"),
        PC.replace("personal-chat", "../chat"),
        PC.replace("nodes\":{", "nodes\":{\"pc-a\":{\"name\":\"Two\",\"os\":\"windows\"},"),
        PC.replace("bindings\":{", "bindings\":{\"personal-chat\":{\"kind\":\"k\",\"machine\":\"pc-a\",\"model\":\"X\",\"revision\":1},"),
        PC.replace("machine\":\"pc-a", "machine\":\"pc-b"),
        PC.replace("name\":", "unknown\":false,\"name\":"),
    ] {
        assert!(Inventory::read(Some(&bad), &["pc-a", "PC-A", "pc-b"]).is_err(), "{bad}");
    }
}

#[test]
fn site_identity_survives_controller_changes_but_cannot_be_substituted() {
    let input = include_str!("site/site.json");
    let site = reader::Site::read(Some(input), "home").unwrap();
    assert_eq!(serde_json::to_string(&site).unwrap() + "\n", input);
    assert!(reader::Site::read(None, "home").is_err());
    assert!(reader::Site::read(Some(input), "other").is_err());
    assert!(reader::Site::read(Some(&input.replace(":1,", ":2,")), "home").is_err());
}

#[path = "site/apply.rs"]
mod apply;

#[path = "site/manifest.rs"]
mod manifest;

#[path = "site/offers.rs"]
mod offers;

#[path = "site/mesh.rs"]
mod mesh;
