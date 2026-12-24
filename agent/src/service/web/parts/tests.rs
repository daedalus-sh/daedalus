use super::picture::tests::png_of;
use super::*;
use base64::engine::general_purpose::STANDARD;
use daedalus_controller_core::operations::{find, Mode};

const OPS: [&str; 6] = [
    "parts.choose",
    "parts.list",
    "parts.remove",
    "parts.remove_picture",
    "parts.save",
    "parts.set_picture",
];

#[test]
fn only_the_owner_sees_or_changes_them() {
    use crate::controller::admission::{admits, Caller};
    use daedalus_store::people::Role;
    for op in OPS {
        let action = find(op).unwrap();
        assert_eq!(action.mode == Mode::Read, op == "parts.list", "{op}");
        assert!(admits(action, Caller::Person(Role::Owner)), "{op}");
        for role in [Role::Member, Role::Guest] {
            assert!(!admits(action, Caller::Person(role)), "{op}");
        }
    }
}

fn asked(id: Value) -> Value {
    json!({"id": id, "kind": "disk", "name": "The big one", "detail": "",
        "specs": [{"k": "Size", "v": "8 TB"}], "match": ["ACME-8000"]})
}

#[test]
fn a_part_without_an_id_is_given_its_own() {
    let a = part(asked(Value::Null)).unwrap();
    let b = part(asked(Value::Null)).unwrap();
    assert!(a.id.starts_with(OWN) && a.id != b.id);
    assert_eq!(part(asked(json!("a-disk"))).unwrap().id, "a-disk");
    let with = |k: &str, v: Value| {
        let mut p = asked(Value::Null);
        p[k] = v;
        p
    };
    for bad in [
        Value::Null,
        json!([]),
        asked(json!("../x")),
        with("kind", json!("keyboard")),
        with("name", json!("")),
        with("match", json!(["x"])),
        with("photo", json!("https://elsewhere.example/x.png")),
    ] {
        assert_eq!(part(bad.clone()).err(), Some(OpError::Invalid), "{bad}");
    }
}

#[test]
fn a_picture_is_what_its_bytes_say_and_within_bounds() {
    let sent = |bytes: &[u8]| new_picture(json!({"id": "own-1", "base64": STANDARD.encode(bytes)}));
    let (id, p, size) = sent(&png_of(700, 346)).unwrap();
    assert_eq!(
        (id.as_str(), p.content_type.as_str(), size),
        ("own-1", "image/png", (700, 346))
    );
    let heavy = |n: usize| {
        let mut b = png_of(10, 10);
        b.resize(n, 0);
        b
    };
    assert!(sent(&heavy(MAX_PICTURE)).is_ok());
    for bad in [
        &b""[..],
        b"<svg xmlns='http://www.w3.org/2000/svg'/>",
        b"<html>",
        &png_of(0, 10),
        &png_of(MAX_SIDE + 1, 10),
        &png_of(10, MAX_SIDE + 1),
        &heavy(MAX_PICTURE + 1),
    ] {
        assert_eq!(sent(bad).err(), Some(OpError::Invalid));
    }
    for bad in [
        json!({"id": "../x", "base64": STANDARD.encode(png_of(1, 1))}),
        json!({"id": "own-1", "base64": "not base64"}),
        json!({"id": "own-1", "base64": "", "contentType": "image/svg+xml"}),
    ] {
        assert_eq!(new_picture(bad).err(), Some(OpError::Invalid));
    }
}

#[test]
fn the_route_names_one_part() {
    assert_eq!(route("/api/part-picture/own-1"), Some("own-1"));
    for no in [
        "/api/part-picture/",
        "/api/part-picture/a/b",
        "/api/part-pictures/a",
    ] {
        assert_eq!(route(no), None, "{no}");
    }
}
