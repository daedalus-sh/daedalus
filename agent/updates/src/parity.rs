//! The same inputs through the retired code and this crate. `fixtures/parity.json`
//! holds its answers: the ceremony gate and the queue edits from the real
//! TypeScript, the image-lock edit from image-lock.sh's own jq, recorded by
//! `fixtures/parity.sh` (`git show 4a8557d3:agent/updates/fixtures/parity.sh`).
//! Wave 6.7.7 removed image-lock.sh and the script with it: the file is frozen.
use crate::image::{self, Move};
use crate::policy::{self, Pins};
use crate::queue::{self, QueueItem};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../fixtures/parity.json")).unwrap()
}

fn opt(v: &Value) -> Option<&str> {
    v.as_str()
}

#[test]
fn the_ceremony_gate_is_the_apps() {
    let f = fixture();
    let armed = f["armed"].as_array().unwrap();
    assert_eq!(armed.len(), 18);
    for c in armed {
        let container = c["container"].as_str().unwrap();
        let ceremony = opt(&c["ceremony"]);
        assert_eq!(
            policy::ceremony_armed(container, ceremony, opt(&c["typed"])),
            c["armed"].as_bool().unwrap(),
            "{c}"
        );
        if let Some(cer) = ceremony {
            assert_eq!(
                policy::ceremony_refusal(container, cer),
                c["refusal"].as_str().unwrap()
            );
        }
    }
    let cases = f["ceremonyFor"].as_array().unwrap();
    assert_eq!(cases.len(), 90);
    for c in cases {
        let p = &c["pin"];
        assert_eq!(
            policy::ceremony_for(
                p["tag"].as_str().unwrap(),
                opt(&p["ceremony"]),
                opt(&p["majorCeremony"]),
                opt(&c["toTag"])
            )
            .as_deref(),
            opt(&c["out"]),
            "{c}"
        );
    }
}

#[test]
fn queue_edits_are_the_apps() {
    let f = fixture();
    let cases = f["queue"].as_array().unwrap();
    assert_eq!(cases.len(), 9);
    for c in cases {
        let q: Vec<QueueItem> = serde_json::from_value(c["queue"].clone()).unwrap();
        match c["op"].as_str().unwrap() {
            "with" => {
                let item: QueueItem = serde_json::from_value(c["item"].clone()).unwrap();
                let out: Vec<QueueItem> = serde_json::from_value(c["out"].clone()).unwrap();
                assert_eq!(queue::with_item(&q, item), out, "{c}");
            }
            "without" => {
                let out: Vec<QueueItem> = serde_json::from_value(c["out"].clone()).unwrap();
                assert_eq!(
                    queue::without_item(&q, c["container"].as_str().unwrap()),
                    out
                );
            }
            _ => assert_eq!(
                queue::covered_by(&q, c["container"].as_str().unwrap()),
                opt(&c["out"]),
                "{c}"
            ),
        }
    }
}

#[test]
fn the_lock_edit_is_image_lock_sh() {
    let f = fixture();
    let pins: Pins = serde_json::from_value(f["pins"].clone()).unwrap();
    let cases = f["lock"].as_array().unwrap();
    assert_eq!(cases.len(), 16);
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let moves: Vec<Move> = serde_json::from_value(c["moves"].clone()).unwrap();
        let locked = match image::lock_moves(&moves, &pins) {
            Err(e) => {
                assert_eq!(Some(e.as_str()), opt(&c["lockedError"]), "{name}");
                continue;
            }
            Ok(l) => l,
        };
        assert!(c["lockedError"].is_null(), "{name}: today refuses");
        let want: Vec<Move> = serde_json::from_value(c["locked"].clone()).unwrap();
        assert_eq!(locked, want, "{name}");
        if locked.is_empty() {
            // image-lock.sh returns before reading the file.
            continue;
        }
        match image::apply_moves(c["before"].as_str().unwrap(), &locked) {
            Ok(after) => assert_eq!(Some(after.as_str()), opt(&c["after"]), "{name}"),
            Err(e) => assert_eq!(Some(e.as_str()), opt(&c["afterError"]), "{name}"),
        }
    }
}
