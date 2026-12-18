//! What the League MCP tools (`mcp/league.rs`, `core/league/assist.ts`)
//! read from the frames: the machine to answer about and the lookups every
//! tool wants of it (`machineOf`, `machine()`), over the same frames
//! `league.now` reads (memory over the copy's `league_latest`).
use super::super::super::machines::with_reader;
use super::super::super::operations::OpError;
use super::super::super::reports::{parse, J};
use super::super::Latest;
use super::{a, at, copied, machines, n, o, s, LIVE_KEY, PHASE_KEYS};

const CHAMPIONS: &str = super::CHAMPIONS;
/// The live game's key (`LIVE_KEY`).
pub(in crate::service::web) const LIVE: &str = LIVE_KEY;

/// One machine's newest frames, with the lookups every tool wants.
pub(in crate::service::web) struct Machine {
    pub(in crate::service::web) id: String,
    frames: Vec<(Latest, J)>,
    /// `client.running === true ? s(client.phase) : null`.
    pub(in crate::service::web) phase: Option<Vec<u16>>,
    pub(in crate::service::web) running: bool,
    /// Champion id → name, by assignment (`names[id] = name`).
    names: Vec<(f64, Vec<u16>)>,
    /// Champion name → classes, the first copy's.
    kinds: Vec<(Vec<u16>, Vec<Vec<u16>>)>,
    pub(in crate::service::web) patch: Option<String>,
    pub(in crate::service::web) locale: String,
    /// `screenMeta(m.id, 'game')`: when, width and height of the newest picture.
    pub(in crate::service::web) screen: Option<(String, f64, f64)>,
    /// What the tracker logged of its current game (track.ts `changes`).
    pub(in crate::service::web) changes: Vec<Change>,
}

impl Machine {
    /// `m.body(kind, key)`: the newest body, null when none.
    pub(in crate::service::web) fn body(&self, kind: &str, key: &str) -> &J {
        self.frames
            .iter()
            .find(|(f, _)| f.kind == kind && f.key == key)
            .map_or(&J::Null, |(_, b)| b)
    }
    /// `m.names[id]`.
    pub(in crate::service::web) fn name(&self, id: f64) -> Option<&[u16]> {
        self.names
            .iter()
            .find(|(k, _)| *k == id)
            .map(|(_, v)| v.as_slice())
    }
    /// `m.kinds[name]`.
    pub(in crate::service::web) fn kinds(&self, name: &[u16]) -> Option<&[Vec<u16>]> {
        self.kinds
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_slice())
    }
    /// Whether a game is being played (`m.body('live', LIVE_KEY) !== null`).
    pub(in crate::service::web) fn live(&self) -> bool {
        *self.body("live", LIVE_KEY) != J::Null
    }
}

fn phase_key(name: &str) -> &'static str {
    PHASE_KEYS
        .iter()
        .find(|(k, _)| *k == name)
        .map_or("", |(_, v)| v)
}

/// `machineOf(id, frames)`.
pub(in crate::service::web) fn machine_of(
    id: String,
    frames: Vec<Latest>,
) -> Result<Machine, OpError> {
    let mut parsed = vec![];
    for f in frames {
        let body = parse(&f.body).ok_or(OpError::Failed)?;
        parsed.push((f, body));
    }
    let body = |kind: &str, key: &str| {
        parsed
            .iter()
            .find(|(f, _)| f.kind == kind && f.key == key)
            .map(|(_, b)| b)
    };
    let client = o(body("client", ""));
    let running = at(client, "running") == Some(&J::Bool(true));
    let mut names: Vec<(f64, Vec<u16>)> = vec![];
    let mut kinds: Vec<(Vec<u16>, Vec<Vec<u16>>)> = vec![];
    for c in a(body("lcu", CHAMPIONS)) {
        let c = o(Some(c));
        let (Some(cid), Some(name)) = (n(at(c, "id")), s(at(c, "name"))) else {
            continue;
        };
        // Special modes add copies of a champion under high ids; the first is the one.
        if !kinds.iter().any(|(k, _)| k == name) {
            let roles = a(at(c, "roles"))
                .iter()
                .filter_map(|r| match r {
                    J::Str(r) => Some(r.clone()),
                    _ => None,
                })
                .collect();
            kinds.push((name.to_vec(), roles));
        }
        match names.iter_mut().find(|(k, _)| *k == cid) {
            Some(slot) => slot.1 = name.to_vec(),
            None => names.push((cid, name.to_vec())),
        }
    }
    let version =
        s(at(o(body("lcu", phase_key("builds"))), "version")).map(String::from_utf16_lossy);
    let patch = version.as_deref().and_then(patch_of);
    let locale = s(at(o(body("lcu", phase_key("region"))), "locale"))
        .map_or_else(|| "en_US".to_owned(), String::from_utf16_lossy);
    let phase = if running {
        s(at(client, "phase")).map(<[u16]>::to_vec)
    } else {
        None
    };
    Ok(Machine {
        id,
        frames: parsed,
        phase,
        running,
        names,
        kinds,
        patch,
        locale,
        screen: None,
        changes: vec![],
    })
}

/// `/^(\d+)\.(\d+)/` → "a.b".
fn patch_of(version: &str) -> Option<String> {
    let digits = |t: &str| t.bytes().take_while(u8::is_ascii_digit).count();
    let major = digits(version);
    if major == 0 || version.as_bytes().get(major) != Some(&b'.') {
        return None;
    }
    let rest = &version[major + 1..];
    let minor = digits(rest);
    (minor > 0).then(|| format!("{}.{}", &version[..major], &rest[..minor]))
}

/// `machine()`'s choice among every machine: the one in a game, else the one
/// whose client runs, else the first.
pub(in crate::service::web) fn pick(all: Vec<Machine>) -> Option<Machine> {
    let i = all
        .iter()
        .position(Machine::live)
        .or_else(|| all.iter().position(|m| m.running))
        .or(if all.is_empty() { None } else { Some(0) })?;
    all.into_iter().nth(i)
}

/// `machine()`: the machine to answer about, from memory over the copy.
pub(in crate::service::web) async fn machine() -> Result<Option<Machine>, OpError> {
    let seen = super::super::seen().await;
    let (copy, _) = with_reader(copied).await?;
    let mut all = vec![];
    for (id, frames) in machines(&seen.league, copy) {
        let mut m = machine_of(id, frames)?;
        m.screen = seen
            .screens
            .get(&m.id)
            .filter(|s| s.window == "game")
            .map(|s| (s.at.clone(), s.width, s.height));
        m.changes = super::super::league_changes(&m.id);
        all.push(m);
    }
    Ok(pick(all))
}

// ── the item catalogue (core/league/catalogue.ts, read by the feed reader) ───

/// One purchasable item of Summoner's Rift (lib/league/items.ts `Item`).
pub(in crate::service::web) struct Item {
    pub(in crate::service::web) id: f64,
    pub(in crate::service::web) name: Vec<u16>,
    pub(in crate::service::web) total: f64,
    pub(in crate::service::web) from: Vec<f64>,
    pub(in crate::service::web) into: Vec<f64>,
    pub(in crate::service::web) tags: Vec<String>,
}
/// `Catalogue`: the items by id, in item.json's order.
pub(in crate::service::web) struct Catalogue {
    items: Vec<Item>,
    index: std::collections::HashMap<u64, usize>,
}
impl Catalogue {
    pub(in crate::service::web) fn new(items: Vec<Item>) -> Self {
        let mut index = std::collections::HashMap::new();
        for (i, it) in items.iter().enumerate() {
            // `out.set(id, …)`: a repeated id keeps its first place, its last value.
            index.insert((it.id + 0.0).to_bits(), i);
        }
        Self { items, index }
    }
    /// The answer of `VendorQuery::League`: its `items` rows.
    pub(in crate::service::web) fn of(answer: &serde_json::Value) -> Option<Self> {
        let mut items = vec![];
        for row in answer.get("items")?.as_array()? {
            let row = row.as_array()?;
            let nums = |v: Option<&serde_json::Value>| -> Option<Vec<f64>> {
                v?.as_array()?
                    .iter()
                    .map(serde_json::Value::as_f64)
                    .collect()
            };
            items.push(Item {
                id: row.first()?.as_f64()?,
                name: row.get(1)?.as_str()?.encode_utf16().collect(),
                total: row.get(2)?.as_f64()?,
                from: nums(row.get(3))?,
                into: nums(row.get(4))?,
                tags: row
                    .get(5)?
                    .as_array()?
                    .iter()
                    .map(|t| t.as_str().map(str::to_owned))
                    .collect::<Option<_>>()?,
            });
        }
        // `cat.size === 0`: no catalogue.
        (!items.is_empty()).then(|| Self::new(items))
    }
    /// `cat.get(id)`.
    pub(in crate::service::web) fn get(&self, id: f64) -> Option<&Item> {
        self.index
            .get(&(id + 0.0).to_bits())
            .map(|i| &self.items[*i])
    }
    /// `cat.values()`, a repeated id once, at its first place.
    pub(in crate::service::web) fn items(&self) -> impl Iterator<Item = &Item> {
        self.items
            .iter()
            .enumerate()
            .filter(|(i, it)| self.index.get(&(it.id + 0.0).to_bits()) == Some(i))
            .map(|(_, it)| it)
    }
    /// `worthOf`: what each item costs in full.
    pub(in crate::service::web) fn worth(&self) -> super::Worth {
        self.items()
            .map(|it| ((it.id + 0.0).to_bits(), J::Num(it.total)))
            .collect()
    }
}

/// `catalogue(patch, locale)`: none when the reader has none.
pub(in crate::service::web) async fn catalogue(
    feeds: Option<&std::path::Path>,
    patch: Option<&str>,
    locale: &str,
) -> Option<Catalogue> {
    let text = super::vendor(
        feeds,
        daedalus_queries::release::wire::VendorQuery::League {
            patch: patch.map(str::to_owned),
            locale: locale.to_owned(),
        },
    )
    .await?;
    Catalogue::of(&serde_json::from_str(&text).ok()?)
}

// ── track.ts: what changed between two live frames ──────────────────────────

/// One thing the tracker saw happen (lib/league/brief.ts `Change`).
#[derive(Clone, Debug)]
pub(in crate::service::web) struct Change {
    pub(in crate::service::web) t: f64,
    pub(in crate::service::web) text: String,
}
/// A player the tracker has seen: riot id, level and bag.
type Seen = (Vec<u16>, f64, Vec<(f64, f64)>);
/// One machine's game as the tracker follows it.
#[derive(Default)]
pub(in crate::service::web) struct Track {
    t: f64,
    /// By riot id: the level and the bag (id → count, in first-seen order).
    seen: Vec<Seen>,
    log: Vec<Change>,
}
impl Track {
    /// The log, oldest first.
    pub(in crate::service::web) fn log(&self) -> Vec<Change> {
        self.log.clone()
    }
}
const LEVELS: [f64; 3] = [6.0, 11.0, 16.0];
const MAX_LOG: usize = 1_000;

/// `observe(node, body)`: one live frame of a machine. Never fails.
pub(in crate::service::web) fn observe(
    tracks: &mut std::collections::HashMap<String, Track>,
    node: &str,
    body: &str,
) {
    let Some(body) = parse(body).filter(|b| *b != J::Null) else {
        return;
    };
    let Some(live) = super::live_summary(&body, None) else {
        return;
    };
    let num = |v: Option<&J>| match v {
        Some(J::Num(n)) => Some(*n),
        _ => None,
    };
    let get = |v: &J, k: &str| -> Option<J> {
        match v {
            J::Obj(f) => at(f, k).cloned(),
            _ => None,
        }
    };
    let time = num(get(&live, "gameTime").as_ref()).unwrap_or(0.0);
    let me = get(&live, "me").and_then(|m| get(&m, "riotId"));
    let fresh = match tracks.get(node) {
        None => true,
        Some(tr) => time < tr.t - 5.0,
    };
    if fresh {
        tracks.insert(
            node.to_owned(),
            Track {
                t: time,
                ..Track::default()
            },
        );
    }
    let Some(tr) = tracks.get_mut(node) else {
        return;
    };
    tr.t = time;
    let teams = match get(&live, "teams") {
        Some(J::Obj(t)) => t,
        _ => vec![],
    };
    for (_, team) in &teams {
        let Some(J::Arr(players)) = get(team, "players") else {
            continue;
        };
        for p in &players {
            let riot = match get(p, "riotId") {
                Some(J::Str(r)) => r,
                _ => continue,
            };
            let champion = match get(p, "champion") {
                Some(J::Str(c)) => String::from_utf16_lossy(&c),
                _ => String::new(),
            };
            let who = if me.as_ref() == Some(&J::Str(riot.clone())) {
                format!("{champion} (you)")
            } else {
                champion
            };
            let items: Vec<(f64, f64, f64, Vec<u16>)> = match get(p, "items") {
                Some(J::Arr(items)) => items
                    .iter()
                    .map(|i| {
                        let name = match get(i, "name") {
                            Some(J::Str(n)) => n,
                            _ => vec![],
                        };
                        (
                            num(get(i, "id").as_ref()).unwrap_or(0.0),
                            num(get(i, "count").as_ref()).unwrap_or(0.0),
                            num(get(i, "price").as_ref()).unwrap_or(0.0),
                            name,
                        )
                    })
                    .collect(),
                _ => vec![],
            };
            let mut bag: Vec<(f64, f64)> = vec![];
            for (id, count, _, _) in &items {
                match bag.iter_mut().find(|(k, _)| k == id) {
                    Some(slot) => slot.1 += count,
                    None => bag.push((*id, *count)),
                }
            }
            let held = |bag: &[(f64, f64)], id: f64| {
                bag.iter().find(|(k, _)| *k == id).map_or(0.0, |(_, c)| *c)
            };
            let level = num(get(p, "level").as_ref()).unwrap_or(0.0);
            if let Some((_, before_level, before_bag)) = tr.seen.iter().find(|(r, _, _)| *r == riot)
            {
                let mut bought: Vec<String> = vec![];
                for (id, _, price, name) in &items {
                    if *price > 0.0 && held(&bag, *id) > held(before_bag, *id) {
                        let name = String::from_utf16_lossy(name);
                        if !bought.contains(&name) {
                            bought.push(name);
                        }
                    }
                }
                let before_level = *before_level;
                if !bought.is_empty() {
                    tr.log.push(Change {
                        t: time,
                        text: format!("{who} bought {}", bought.join(", ")),
                    });
                }
                if level > before_level && LEVELS.contains(&level) {
                    tr.log.push(Change {
                        t: time,
                        text: format!("{who} reached level {}", super::number(level)),
                    });
                }
            }
            match tr.seen.iter_mut().find(|(r, _, _)| *r == riot) {
                Some(slot) => {
                    slot.1 = level;
                    slot.2 = bag;
                }
                None => tr.seen.push((riot, level, bag)),
            }
        }
    }
    if tr.log.len() > MAX_LOG {
        let extra = tr.log.len() - MAX_LOG;
        tr.log.drain(..extra);
    }
}
/// A `Latest` from its parts, as the tests and fixtures hold them.
#[cfg(test)]
pub(in crate::service::web) fn latest(
    kind: &str,
    key: &str,
    at: &str,
    seq: f64,
    body: &J,
) -> Latest {
    Latest {
        kind: kind.into(),
        key: key.into(),
        seq,
        at: at.into(),
        body: super::super::super::reports::stringify(Some(body)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_is_the_first_two_numbers() {
        assert_eq!(patch_of("16.24.731.2490").as_deref(), Some("16.24"));
        assert_eq!(patch_of("16.24").as_deref(), Some("16.24"));
        assert_eq!(patch_of("16."), None);
        assert_eq!(patch_of(".24"), None);
        assert_eq!(patch_of("x16.24"), None);
    }
}
