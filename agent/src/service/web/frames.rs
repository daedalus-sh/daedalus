//! What the machines' games sent last, kept by the controller beside Node's
//! own memory: the newest League frame of each key and the newest picture of
//! each machine (`nodes.league`, `nodes.screen`; Node's core/league/ingest.ts
//! and screen.ts), read off the controller's own event bus as the app's
//! subscription reads it, so both see the same frames in the same order.
//! An integration's message is handed to its own memory (integrations/).
//!
//! **Bounded.** One entry per machine; per machine at most `MAX_KEYS` League
//! keys (the oldest heard goes first), one picture and the picture being put
//! together. A machine the controller
//! no longer counts as connected, and that has sent nothing for `GRACE`, is
//! dropped at the next read; what a read then needs it finds in the copy
//! (`league_latest`), as Node finds it in that table after a start.
//!
//! The reads: `league.league_key` (`readKey`) and `league.screen`
//! (`screenSince`), with `league.now` reading the same memory.
use super::machines::{call, iso, node_id, s16, with_reader};
use super::operations::{ignored, input, Context, OpError, Reply};
use super::reports::{parse, stringify, J};
use crate::api::wire::ApiRequest;
use crate::ipc::rpc::Events;
use daedalus_store::history::read::Field;
use daedalus_store::history::Table;
use serde::Deserialize;
use serde_json::{value::RawValue, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(crate) mod league;
pub(crate) mod picture;
pub(in crate::service::web) use league::live_summary;
pub(super) use league::mcp as league_mcp;

/// How long a machine that left keeps its frames here.
pub(super) const GRACE: Duration = Duration::from_secs(30);
/// The League keys one machine pushes: the client, the phases' bodies, the
/// live game and the match history's records, which come and go.
const MAX_KEYS: usize = 256;

/// One key's newest frame (`Latest`), its body as the bus carried it.
#[derive(Clone, Debug)]
pub(crate) struct Latest {
    pub(super) kind: String,
    pub(super) key: String,
    pub(super) seq: f64,
    pub(super) at: String,
    pub(super) body: String,
}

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
    /// In arrival order of each key's last frame.
    league: Vec<Latest>,
    gathering: Option<Gathering>,
    screen: Option<Screen>,
    heard: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Frames {
    machines: HashMap<String, Machine>,
    /// Each machine's League game as core/league/track.ts follows it: the
    /// purchases and levels the live frames show. Never pruned with the
    /// machine, as Node's module-level map is not.
    league_tracks: HashMap<String, league::mcp::Track>,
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
        tracing::warn!(%err, "web: the frames reader did not start; the game reads use the copy");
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
            "nodes.league" => {
                let Some(f) = p.get("frame") else { return };
                let text = |k: &str| f.get(k).and_then(Value::as_str).map(str::to_owned);
                let (Some(kind), Some(key), Some(at), Some(seq)) = (
                    text("kind"),
                    text("key"),
                    text("at"),
                    f.get("seq").and_then(Value::as_f64),
                ) else {
                    return;
                };
                let body = f.get("body").map_or("null".into(), Value::to_string);
                if kind == "live" {
                    league::mcp::observe(&mut self.league_tracks, id, &body);
                }
                let m = self.machine(id, now);
                m.league.retain(|l| !(l.kind == kind && l.key == key));
                m.league.push(Latest {
                    kind,
                    key,
                    seq,
                    at,
                    body,
                });
                if m.league.len() > MAX_KEYS {
                    m.league.remove(0);
                }
            }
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

/// What a read sees: every machine's League frames and pictures, after the machines past their grace are dropped.
pub(crate) struct Seen {
    pub(crate) league: HashMap<String, Vec<Latest>>,
    pub(crate) screens: HashMap<String, Screen>,
}

/// What the tracker logged of a machine's current League game, oldest first
/// (track.ts `changes`).
pub(super) fn league_changes(id: &str) -> Vec<league::mcp::Change> {
    let memory = frames();
    let Ok(m) = memory.lock() else { return vec![] };
    m.league_tracks
        .get(id)
        .map_or(vec![], league::mcp::Track::log)
}

pub(crate) async fn seen() -> Seen {
    let connected = connected().await;
    let memory = frames();
    let Ok(mut m) = memory.lock() else {
        return Seen {
            league: HashMap::new(),
            screens: HashMap::new(),
        };
    };
    if let Some(c) = &connected {
        m.prune(c, Instant::now());
    }
    let mut seen = Seen {
        league: HashMap::new(),
        screens: HashMap::new(),
    };
    for (id, machine) in &m.machines {
        if !machine.league.is_empty() {
            seen.league.insert(id.clone(), machine.league.clone());
        }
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

// ── league.league_key (`readKey`, core/league/read.ts) ──────────────────────

/// One `league_latest` row of the copy, as `latest()` fills memory from it.
fn copied(
    node: &str,
    kind: &str,
    key: &str,
) -> impl FnOnce(&mut daedalus_store::history::read::Reader) -> Result<Option<Latest>, OpError> {
    let (node, kind, key) = (node.to_owned(), kind.to_owned(), key.to_owned());
    move |reader| {
        let read = reader.read(|view| {
            let mut found = None;
            view.rows(
                Table::LeagueLatest,
                &[
                    Field::Json("$.node_id"),
                    Field::Json("$.kind"),
                    Field::Json("$.key"),
                    Field::Json("$.seq"),
                    Field::Json("$.at"),
                    Field::Json("$.body"),
                ],
                |v| {
                    let is = |i: usize, want: &str| {
                        matches!(v[i].as_deref().map(parse), Some(Some(J::Str(s))) if s == s16(want))
                    };
                    if is(0, &node) && is(1, &kind) && is(2, &key) {
                        let at = match v[4].as_deref().and_then(parse) {
                            Some(J::Str(s)) => String::from_utf16(&s).ok().and_then(|t| iso(&t)),
                            _ => None,
                        }
                        .ok_or_else(|| anyhow::anyhow!("league_latest.at"))?;
                        let seq = match v[3].as_deref().and_then(parse) {
                            Some(J::Num(n)) => n,
                            _ => 0.0,
                        };
                        found = Some(Latest {
                            kind: kind.clone(),
                            key: key.clone(),
                            seq,
                            at,
                            body: v[5].clone().unwrap_or_else(|| "null".into()),
                        });
                    }
                    Ok(())
                },
            )?;
            Ok(found)
        });
        match read {
            Ok(Some(found)) => Ok(found),
            _ => Err(OpError::Failed),
        }
    }
}

/// `{ at, body }`: the body as Node's `JSON.stringify` writes what it parsed.
fn key_reply(l: &Latest) -> Reply {
    let body = parse(&l.body).ok_or(OpError::Failed)?;
    let value = J::Obj(vec![(s16("at"), J::Str(s16(&l.at))), (s16("body"), body)]);
    RawValue::from_string(stringify(Some(&value))).map_err(|_| OpError::Failed)
}

pub(super) async fn league_key(value: Value) -> Reply {
    #[derive(Deserialize)]
    struct In {
        node: Value,
        kind: Value,
        key: Value,
    }
    let In { node, kind, key } = input(value)?;
    let (Value::String(node), Value::String(kind), Value::String(key)) = (node, kind, key) else {
        return Err(OpError::Invalid);
    };
    if !node_id(&node) || !matches!(kind.as_str(), "client" | "lcu" | "live") {
        return Err(OpError::Invalid);
    }
    let seen = seen().await;
    let held = seen
        .league
        .get(&node)
        .and_then(|l| l.iter().find(|l| l.kind == kind && l.key == key).cloned());
    let found = match held {
        Some(l) => Some(l),
        None => with_reader(copied(&node, &kind, &key)).await?,
    };
    match found {
        Some(l) => key_reply(&l),
        None => RawValue::from_string("null".into()).map_err(|_| OpError::Failed),
    }
}

// ── league.screen (`fetchLeagueScreenFn`, server/league.ts) ─────────────────

pub(super) async fn league_screen(value: Value) -> Reply {
    #[derive(Deserialize)]
    struct In {
        node: Value,
        since: Value,
        game: Value,
    }
    let In { node, since, game } = input(value)?;
    let Value::String(node) = node else {
        return Err(OpError::Invalid);
    };
    let since = match since {
        Value::Null => None,
        Value::String(s) => Some(s),
        _ => return Err(OpError::Invalid),
    };
    let game = match game {
        Value::String(g) if g == "game" || crate::integrations::find(&g).is_some() => g,
        _ => return Err(OpError::Invalid),
    };
    if !node_id(&node) {
        return Err(OpError::Invalid);
    }
    let seen = seen().await;
    let shot = seen
        .screens
        .get(&node)
        .filter(|s| s.window == game && Some(&s.at) != since.as_ref());
    let text = match shot {
        None => "null".to_owned(),
        Some(s) => {
            let quote = |t: &str| serde_json::to_string(t).unwrap_or_default();
            format!(
                "{{\"at\":{},\"width\":{},\"height\":{},\"src\":{}}}",
                quote(&s.at),
                super::reports::number(s.width),
                super::reports::number(s.height),
                quote(&format!("data:image/jpeg;base64,{}", s.data)),
            )
        }
    };
    RawValue::from_string(text).map_err(|_| OpError::Failed)
}

pub(crate) type Entry<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Reply> + Send + 'a>>;
/// A member of an `obj({...})` input: anything but an object is refused,
/// and other members are let through.
fn member_of<'a>(v: &'a Value, key: &str) -> Result<&'a Value, OpError> {
    v.as_object()
        .and_then(|o| o.get(key))
        .ok_or(OpError::Invalid)
}
pub(super) fn league_match_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        // `obj({ gameId: int })`.
        let id = league::game_id(member_of(&v, "gameId")?).ok_or(OpError::Invalid)?;
        league::league_match(ctx.feeds.as_deref(), id).await
    })
}
pub(super) fn league_now_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        ignored(v);
        league::league_now(ctx.feeds.as_deref()).await
    })
}
pub(super) fn league_key_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(league_key(v))
}
pub(super) fn league_screen_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(league_screen(v))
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
        for l in [part(1, 0, 2, "ab", "game"), part(1, 1, 2, "cd", "game")] {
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
    fn a_key_keeps_its_newest_frame_and_a_machine_leaves_after_its_grace() {
        let mut m = Frames::default();
        let t0 = Instant::now();
        let frame = |seq: u32, body: &str| {
            format!(
                r#"{{"e":"nodes.league","p":{{"id":"0123456789abcdef","frame":{{"seq":{seq},"at":"x","kind":"lcu","key":"/k","body":{body}}}}}}}"#
            )
        };
        m.take(&frame(1, r#"{"b":1,"a":2}"#), t0);
        m.take(&frame(2, "null"), t0);
        let l = &m.machines["0123456789abcdef"].league;
        assert_eq!((l.len(), l[0].seq, l[0].body.as_str()), (1, 2.0, "null"));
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

    /// fixtures/frames.json: the bus lines fed to both, league_latest's
    /// images in the copy, and Node's answers.
    // The lock is the one memory's: held for the whole test on purpose.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn the_frame_reads_answer_as_node() {
        use super::super::machines::{Fake, FAKE};
        use super::super::operations::envelope;
        use daedalus_queries::release::wire::{Request, VendorQuery};
        use daedalus_store::history::Change;
        let f: Value = serde_json::from_slice(
            &std::fs::read(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("src/service/web/fixtures/frames.json"),
            )
            .unwrap(),
        )
        .unwrap();
        let _one = reset();
        let dir = std::env::temp_dir().join(format!("frames-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("core.sqlite");
        let images: Vec<String> = f["images"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap().to_owned())
            .collect();
        let nodes: Vec<String> = f["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap().to_owned())
            .collect();
        let vendor = f["vendor"].as_str().unwrap().to_owned();
        let strings = |name: &str| -> Vec<String> {
            f[name]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t.as_str().unwrap().to_owned())
                .collect()
        };
        let (games, frames) = (strings("gameImages"), strings("frameImages"));
        let changes: Vec<Change<'_>> = images
            .iter()
            .map(|json| (Table::LeagueLatest, json))
            .chain(games.iter().map(|json| (Table::LeagueGames, json)))
            .chain(frames.iter().map(|json| (Table::LeagueFrames, json)))
            .map(|(table, json)| Change {
                table,
                json,
                delete: false,
            })
            .collect();
        let mut store = daedalus_store::Store::open(&file).unwrap();
        // The machines' names are the registry's (6.3.6).
        let names: Vec<&str> = nodes.iter().map(String::as_str).collect();
        crate::controller::decisions::exec::upkeep::registry_for_tests(&mut store, &names).unwrap();
        crate::controller::decisions::exec::upkeep::history_for_tests(&mut store, &changes)
            .unwrap();
        drop(store);
        for line in f["lines"].as_array().unwrap() {
            feed(line.as_str().unwrap());
        }
        let list = serde_json::json!({ "nodes": f["connected"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| serde_json::json!({ "id": id, "connected": true }))
            .collect::<Vec<_>>() })
        .to_string();
        let request = f["requestId"].as_str().unwrap();
        for case in f["cases"].as_array().unwrap() {
            let (op, name) = (case["op"].as_str().unwrap(), case["name"].as_str().unwrap());
            let list = list.clone();
            let fake = Fake {
                answer: Box::new(move |r| match r {
                    ApiRequest::NodesList => Ok(RawValue::from_string(list.clone()).unwrap()),
                    other => panic!("an unexpected call: {other:?}"),
                }),
                vendor: {
                    let vendor = vendor.clone();
                    Box::new(move |r| match r {
                        Request::Vendor(VendorQuery::League {
                            patch: None,
                            locale,
                        }) if locale == "en_US" => Some(vendor.clone()),
                        other => panic!("an unexpected question: {other:?}"),
                    })
                },
                store: file.clone(),
            };
            let input = case["input"].clone();
            let reply = FAKE
                .scope(fake, async {
                    match op {
                        "league.league_key" => league_key(input).await,
                        "league.screen" => league_screen(input).await,
                        "league.now" => league::league_now(None).await,
                        "league.match" => {
                            let id = league::game_id(member_of(&input, "gameId")?)
                                .ok_or(OpError::Invalid)?;
                            league::league_match(None, id).await
                        }
                        other => panic!("{other}"),
                    }
                })
                .await;
            let Some(node) = case["reply"].as_str() else {
                assert_eq!(reply.unwrap_err(), OpError::Invalid, "{op} {name}");
                continue;
            };
            let rust = envelope(
                request,
                &reply.unwrap_or_else(|e| panic!("{op} {name}: {e:?}")),
            )
            .unwrap();
            // `keys` is each side's own.
            if op == "league.match"
                && super::super::machines::recorded::own_fields(op, &rust, node.as_bytes())
            {
                continue;
            }
            assert_eq!(String::from_utf8_lossy(&rust), node, "{op} {name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keys_are_bounded() {
        let mut m = Frames::default();
        let now = Instant::now();
        for i in 0..MAX_KEYS + 3 {
            m.take(
                &format!(
                    r#"{{"e":"nodes.league","p":{{"id":"0123456789abcdef","frame":{{"seq":{i},"at":"x","kind":"lcu","key":"/k{i}","body":null}}}}}}"#
                ),
                now,
            );
        }
        let l = &m.machines["0123456789abcdef"].league;
        assert_eq!((l.len(), l[0].key.as_str()), (MAX_KEYS, "/k3"));
    }
}
