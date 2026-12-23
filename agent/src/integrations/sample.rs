//! A third integration, in tests alone: nothing of a game, so what passes
//! with it holds nothing of one. Its folder is this file and `sample.json`.

use std::time::Duration;

use serde_json::{json, Value};

use super::machine::{Hub, Reader, Until, Window};
use super::Integration;

pub const ID: &str = "sample";

pub static INTEGRATION: Integration = Integration {
    id: ID,
    manifest: include_str!("sample.json"),
    reader: Reader {
        run,
        answer: Some(answer),
        window: Some(Window {
            title: "A sample",
            class: None,
            owner: |name| name == "sample",
        }),
    },
    #[cfg(feature = "controller")]
    controller: crate::service::web::integrations::sample::PART,
};

fn run(hub: &Hub, until: &Until) {
    let mut n = 0;
    loop {
        n += 1;
        hub.playing.set(true, Some("reading".into()), None, None);
        hub.send(&json!({ "key": "k", "n": n }));
        if until.wait(Duration::from_millis(20)) {
            return;
        }
    }
}

/// The key the client gives comes back with the answer.
fn answer(body: &Value) -> Result<Value, String> {
    let key = body["key"].as_str().ok_or("a request names its key")?;
    Ok(json!({ "key": key, "size": 3 }))
}
