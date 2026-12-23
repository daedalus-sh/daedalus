//! What the machines sent last, kept by the controller: the newest picture of
//! an integration's window on each machine (`nodes.screen`), read off the
//! controller's own event bus. An integration's message is handed to its own
//! memory (integrations/).
//!
//! **Bounded.** One entry per machine: one picture and the picture being put
//! together. A machine the controller no longer counts as connected, and that
//! has sent nothing for `GRACE`, is dropped at the next read.
use super::machines::{call, js_space, node_id, s16};
use super::nodes::{prop, NodeRec};
use super::operations::{input, output, Context, OpError, Reply};
use super::reports::{number, J};
use crate::api::wire::ApiRequest;
use crate::ipc::rpc::Events;
use serde::{Deserialize, Serialize};
use serde_json::{value::RawValue, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(crate) mod picture;

/// how long a machine that left keeps its picture here.
pub(super) const GRACE: Duration = Duration::from_secs(30);
/// A picture (`Screen`), its JPEG as base64.
#[derive(Clone, Debug)]
pub(crate) struct Screen {
    pub(crate) at: String,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) window: String,
    pub(crate) data: String,
}

struct Gathering {
    id: u64,
    parts: u64,
    data: Vec<String>,
}

#[derive(Default)]
struct Machine {
    gathering: Option<Gathering>,
    screen: Option<Screen>,
    heard: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Frames {
    machines: HashMap<String, Machine>,
}

static FRAMES: OnceLock<Arc<Mutex<Frames>>> = OnceLock::new();

fn frames() -> Arc<Mutex<Frames>> {
    Arc::clone(FRAMES.get_or_init(Default::default))
}

/// Called once by the controller beside `machines::provide`: one thread
/// reads the bus for as long as the process runs.
pub(in crate::service) fn start(events: &Events) {
    let rx = events.subscribe();
    let memory = frames();
    let spawned = std::thread::Builder::new()
        .name("web-frames".into())
        .spawn(move || {
            for line in rx {
                if let Ok(mut m) = memory.lock() {
                    m.take(&line, Instant::now());
                }
            }
        });
    if let Err(err) = spawned {
        tracing::warn!(%err, "web: the frames reader did not start; no picture is kept");
    }
}

impl Frames {
    /// One bus line. What is not a game's frame is ignored.
    pub(super) fn take(&mut self, line: &str, now: Instant) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let (Some(e), Some(p)) = (v.get("e").and_then(Value::as_str), v.get("p")) else {
            return;
        };
        let Some(id) = p.get("id").and_then(Value::as_str) else {
            return;
        };
        match e {
            "nodes.screen" => {
                let Some(part) = p.get("part") else { return };
                self.machine(id, now).take_part(part);
            }
            "nodes.integration" => {
                let named = p.get("integration").and_then(Value::as_str);
                let (Some(i), Some(body)) =
                    (named.and_then(crate::integrations::find), p.get("body"))
                else {
                    return;
                };
                self.machine(id, now);
                (i.controller.heard)(id, body, now);
            }
            _ => {}
        }
    }

    fn machine(&mut self, id: &str, now: Instant) -> &mut Machine {
        let m = self.machines.entry(id.to_owned()).or_default();
        m.heard = Some(now);
        m
    }

    /// Machines gone longer than the grace, by the controller's word.
    fn prune(&mut self, connected: &HashSet<String>, now: Instant) {
        self.machines.retain(|id, m| {
            connected.contains(id) || m.heard.is_some_and(|h| now.duration_since(h) < GRACE)
        });
    }
}

impl Machine {
    /// `takePart`: the parts of one picture, in order; one out of order
    /// drops the picture.
    fn take_part(&mut self, p: &Value) {
        let num = |k: &str| p.get(k).and_then(Value::as_u64);
        let text = |k: &str| p.get(k).and_then(Value::as_str);
        let (Some(id), Some(part), Some(parts)) = (num("id"), num("part"), num("parts")) else {
            return;
        };
        let same = self
            .gathering
            .as_ref()
            .is_some_and(|g| g.id == id && g.parts == parts);
        if part == 0 || !same {
            self.gathering = (part == 0).then(|| Gathering {
                id,
                parts,
                data: vec![],
            });
        }
        let Some(cur) = self.gathering.as_mut() else {
            return;
        };
        if cur.data.len() as u64 != part {
            self.gathering = None;
            return;
        }
        cur.data.push(text("data").unwrap_or("").to_owned());
        if cur.data.len() as u64 == cur.parts {
            let data = cur.data.concat();
            self.gathering = None;
            self.screen = Some(Screen {
                at: text("at").unwrap_or("").to_owned(),
                width: p.get("width").and_then(Value::as_f64).unwrap_or(0.0),
                height: p.get("height").and_then(Value::as_f64).unwrap_or(0.0),
                window: text("window").unwrap_or("").to_owned(),
                data,
            });
        }
    }
}

/// The machines the controller counts as connected; none when it cannot
/// say, so nothing within its grace is dropped for a failed ask.
async fn connected() -> Option<HashSet<String>> {
    let raw = call(ApiRequest::NodesList).await.ok()?.ok()?;
    let v: Value = serde_json::from_str(raw.get()).ok()?;
    Some(
        v.get("nodes")?
            .as_array()?
            .iter()
            .filter(|n| n.get("connected") == Some(&Value::Bool(true)))
            .filter_map(|n| n.get("id")?.as_str().map(str::to_owned))
            .collect(),
    )
}

/// What a read sees, after the machines past their grace are dropped.
pub(crate) struct Seen {
    pub(crate) screens: HashMap<String, Screen>,
}

pub(crate) async fn seen() -> Seen {
    let connected = connected().await;
    let memory = frames();
    let Ok(mut m) = memory.lock() else {
        return Seen {
            screens: HashMap::new(),
        };
    };
    if let Some(c) = &connected {
        m.prune(c, Instant::now());
    }
    let mut seen = Seen {
        screens: HashMap::new(),
    };
    for (id, machine) in &m.machines {
        if let Some(s) = &machine.screen {
            seen.screens.insert(id.clone(), s.clone());
        }
    }
    seen
}

#[cfg(test)]
pub(crate) fn reset() -> std::sync::MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let guard = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(mut m) = frames().lock() {
        *m = Frames::default();
    }
    for i in crate::integrations::ALL {
        (i.controller.forget)();
    }
    guard
}
#[cfg(test)]
pub(crate) fn feed(line: &str) {
    if let Ok(mut m) = frames().lock() {
        m.take(line, Instant::now());
    }
}

/// The feed reader's reply to one vendor query; none when it gave none.
pub(crate) async fn vendor(
    feeds: Option<&std::path::Path>,
    query: daedalus_queries::release::wire::VendorQuery,
) -> Option<String> {
    let request = daedalus_queries::release::wire::Request::Vendor(query);
    #[cfg(test)]
    if let Ok(answer) = super::machines::FAKE.try_with(|f| (f.vendor)(&request)) {
        return answer;
    }
    let raw: Box<RawValue> = super::feeds::ask(feeds?, &request).await?;
    Some(raw.get().to_owned())
}

/// `r.policy?.displayName?.trim() || r.hostname`: what a machine is called.
pub(crate) fn display_name(n: &NodeRec) -> Result<String, OpError> {
    Ok(match prop(Some(&n.policy), "displayName") {
        None | Some(J::Null) => n.hostname.clone(),
        Some(J::Str(d)) => {
            let d = String::from_utf16(d).map_err(|_| OpError::Failed)?;
            match d.trim_matches(js_space) {
                "" => n.hostname.clone(),
                t => t.to_owned(),
            }
        }
        // `displayName?.trim()` of anything else throws.
        Some(_) => return Err(OpError::Failed),
    })
}

/// When the picture of the integration's window was taken and its size, its
/// `window` included when asked; null when there is none.
pub(crate) fn screen_meta(s: Option<&Screen>, integration: &str, window: bool) -> J {
    let Some(s) = s.filter(|s| s.window == integration) else {
        return J::Null;
    };
    let mut fields = vec![
        (s16("at"), J::Str(s16(&s.at))),
        (s16("width"), J::Num(s.width)),
        (s16("height"), J::Num(s.height)),
    ];
    if window {
        fields.push((s16("window"), J::Str(s16(&s.window))));
    }
    J::Obj(fields)
}

/// `integrations.screen`: the newest picture of an integration's window on
/// a machine, or null when it is still the one taken at `since`.
async fn screen(value: Value) -> Reply {
    #[derive(Deserialize)]
    struct In {
        node: String,
        integration: String,
        since: Value,
    }
    #[derive(Serialize)]
    struct Shown<'a> {
        at: &'a str,
        width: Box<RawValue>,
        height: Box<RawValue>,
        src: String,
    }
    let In {
        node,
        integration,
        since,
    } = input(value)?;
    if !node_id(&node)
        || crate::integrations::find(&integration).is_none()
        || !(since.is_null() || since.is_string())
    {
        return Err(OpError::Invalid);
    }
    let seen = seen().await;
    let shot = seen
        .screens
        .get(&node)
        .filter(|s| s.window == integration && since.as_str() != Some(&s.at));
    let size = |n: f64| RawValue::from_string(number(n)).map_err(|_| OpError::Failed);
    let shown = match shot {
        None => None,
        Some(s) => Some(Shown {
            at: &s.at,
            width: size(s.width)?,
            height: size(s.height)?,
            src: format!("data:image/jpeg;base64,{}", s.data),
        }),
    };
    output(&shown)
}
pub(super) fn screen_entry(
    _: &Context,
    v: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Reply> + Send + '_>> {
    Box::pin(screen(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(id: u64, part: u32, parts: u32, data: &str, window: &str) -> String {
        format!(
            r#"{{"e":"nodes.screen","p":{{"id":"0123456789abcdef","part":{{"id":{id},"part":{part},"parts":{parts},"at":"2026-12-17T10:00:0{part}Z","width":1920,"height":1080,"window":"{window}","data":"{data}"}}}}}}"#
        )
    }

    #[test]
    fn a_picture_is_its_parts_in_order() {
        let mut m = Frames::default();
        let now = Instant::now();
        for l in [part(1, 0, 2, "ab", "sample"), part(1, 1, 2, "cd", "sample")] {
            m.take(&l, now);
        }
        let s = m.machines["0123456789abcdef"].screen.clone().unwrap();
        assert_eq!(
            (s.data.as_str(), s.at.as_str()),
            ("abcd", "2026-12-17T10:00:01Z")
        );
        // Out of order: the picture being gathered is dropped, the last kept.
        for l in [
            part(2, 0, 3, "x", "sample"),
            part(2, 2, 3, "z", "sample"),
            part(2, 1, 3, "y", "sample"),
        ] {
            m.take(&l, now);
        }
        let held = &m.machines["0123456789abcdef"];
        assert_eq!(held.screen.as_ref().unwrap().data, "abcd");
        assert!(held.gathering.is_none());
    }

    #[test]
    fn a_machine_leaves_after_its_grace() {
        let mut m = Frames::default();
        let t0 = Instant::now();
        m.take(&part(1, 0, 1, "ab", "sample"), t0);
        m.prune(&HashSet::new(), t0 + GRACE / 2);
        assert_eq!(m.machines.len(), 1);
        m.prune(
            &HashSet::from(["0123456789abcdef".to_owned()]),
            t0 + GRACE * 2,
        );
        assert_eq!(m.machines.len(), 1);
        m.prune(&HashSet::new(), t0 + GRACE * 2);
        assert!(m.machines.is_empty());
    }
}
