//! What the League tools (`../tools.rs`, core/league/assist.ts) read of the
//! frames: the machine to answer about and the lookups every tool wants of
//! it (`machineOf`, `machine()`), over the same frames `league.now` reads.
use super::super::heard::{self, Latest};
use super::super::tracks::Change;
use super::{a, at, copied, machines, n, o, s, CHAMPIONS, LIVE_KEY, PHASE_KEYS};
use crate::service::web::integrations::{parse, seen, with_reader, OpError, J};
/// The live game's key (`LIVE_KEY`).
pub(in super::super) const LIVE: &str = LIVE_KEY;

/// One machine's newest frames, with the lookups every tool wants.
pub(in super::super) struct Machine {
    pub(in super::super) id: String,
    frames: Vec<(Latest, J)>,
    /// `client.running === true ? s(client.phase) : null`.
    pub(in super::super) phase: Option<Vec<u16>>,
    pub(in super::super) running: bool,
    /// Champion id → name, by assignment (`names[id] = name`).
    names: Vec<(f64, Vec<u16>)>,
    /// Champion name → classes, the first copy's.
    kinds: Vec<(Vec<u16>, Vec<Vec<u16>>)>,
    pub(in super::super) patch: Option<String>,
    pub(in super::super) locale: String,
    /// When, width and height of the newest picture.
    pub(in super::super) screen: Option<(String, f64, f64)>,
    /// What the tracker logged of its current game (track.ts `changes`).
    pub(in super::super) changes: Vec<Change>,
}

impl Machine {
    /// `m.body(kind, key)`: the newest body, null when none.
    pub(in super::super) fn body(&self, kind: &str, key: &str) -> &J {
        self.frames
            .iter()
            .find(|(f, _)| f.kind == kind && f.key == key)
            .map_or(&J::Null, |(_, b)| b)
    }
    /// `m.names[id]`.
    pub(in super::super) fn name(&self, id: f64) -> Option<&[u16]> {
        self.names
            .iter()
            .find(|(k, _)| *k == id)
            .map(|(_, v)| v.as_slice())
    }
    /// `m.kinds[name]`.
    pub(in super::super) fn kinds(&self, name: &[u16]) -> Option<&[Vec<u16>]> {
        self.kinds
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_slice())
    }
    /// Whether a game is being played (`m.body('live', LIVE_KEY) !== null`).
    pub(in super::super) fn live(&self) -> bool {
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
pub(in super::super) fn machine_of(id: String, frames: Vec<Latest>) -> Result<Machine, OpError> {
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
pub(in super::super) fn pick(all: Vec<Machine>) -> Option<Machine> {
    let i = all
        .iter()
        .position(Machine::live)
        .or_else(|| all.iter().position(|m| m.running))
        .or(if all.is_empty() { None } else { Some(0) })?;
    all.into_iter().nth(i)
}

/// `machine()`: the machine to answer about, from memory over the copy.
pub(in super::super) async fn machine() -> Result<Option<Machine>, OpError> {
    let seen = seen().await;
    let (copy, _) = with_reader(copied).await?;
    let mut all = vec![];
    for (id, frames) in machines(&heard::latest(), copy) {
        let mut m = machine_of(id, frames)?;
        m.screen = seen
            .screens
            .get(&m.id)
            .filter(|s| s.window == "league")
            .map(|s| (s.at.clone(), s.width, s.height));
        m.changes = heard::changes(&m.id);
        all.push(m);
    }
    Ok(pick(all))
}

// ── the item catalogue (core/league/catalogue.ts, read by the feed reader) ───

/// One purchasable item of Summoner's Rift (lib/league/items.ts `Item`).
pub(in super::super) struct Item {
    pub(in super::super) id: f64,
    pub(in super::super) name: Vec<u16>,
    pub(in super::super) total: f64,
    pub(in super::super) from: Vec<f64>,
    pub(in super::super) into: Vec<f64>,
    pub(in super::super) tags: Vec<String>,
}
/// `Catalogue`: the items by id, in item.json's order.
pub(in super::super) struct Catalogue {
    items: Vec<Item>,
    index: std::collections::HashMap<u64, usize>,
}
impl Catalogue {
    pub(in super::super) fn new(items: Vec<Item>) -> Self {
        let mut index = std::collections::HashMap::new();
        for (i, it) in items.iter().enumerate() {
            // `out.set(id, …)`: a repeated id keeps its first place, its last value.
            index.insert((it.id + 0.0).to_bits(), i);
        }
        Self { items, index }
    }
    /// The answer of `datasets.rs`: its `items` rows.
    pub(in super::super) fn of(answer: &serde_json::Value) -> Option<Self> {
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
    pub(in super::super) fn get(&self, id: f64) -> Option<&Item> {
        self.index
            .get(&(id + 0.0).to_bits())
            .map(|i| &self.items[*i])
    }
    /// `cat.values()`, a repeated id once, at its first place.
    pub(in super::super) fn items(&self) -> impl Iterator<Item = &Item> {
        self.items
            .iter()
            .enumerate()
            .filter(|(i, it)| self.index.get(&(it.id + 0.0).to_bits()) == Some(i))
            .map(|(_, it)| it)
    }
    /// `worthOf`: what each item costs in full.
    pub(in super::super) fn worth(&self) -> super::Worth {
        self.items()
            .map(|it| ((it.id + 0.0).to_bits(), J::Num(it.total)))
            .collect()
    }
}

/// `catalogue(patch, locale)`: none when the reader has none.
pub(in super::super) async fn catalogue(
    feeds: Option<&std::path::Path>,
    patch: Option<&str>,
    locale: &str,
) -> Option<Catalogue> {
    let query = super::super::datasets(patch, locale);
    let text = crate::service::web::integrations::vendor(feeds, query).await?;
    Catalogue::of(&serde_json::from_str(&text).ok()?)
}

/// A `Latest` from its parts, as the tests and fixtures hold them.
#[cfg(test)]
pub(in super::super) fn latest(kind: &str, key: &str, at: &str, seq: f64, body: &J) -> Latest {
    Latest {
        kind: kind.into(),
        key: key.into(),
        seq,
        at: at.into(),
        body: crate::service::web::integrations::stringify(Some(body)),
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
