//! The Age of Empires tab's reads beside Node (core/aoe/read.ts):
//! `aoe.now` (`readLive`), `aoe.history` (`readGames`) and `aoe.match`
//! (`readGame`), over the copy's aoe tables, the frames kept here (each
//! reader's last description, and each game's lobby, status and when it was
//! last heard) and the feed reader's datasets with the names the player
//! taught (`names()`, core/aoe/catalogue.ts). `analyse` and `summarise` are
//! lib/aoe/analysis.ts's, line for line.
use super::super::machines::{iso, js_space, micros, s16, with_reader};
use super::super::nodes::locale_cmp;
use super::super::operations::{OpError, Reply};
use super::super::reports::{number, parse, stringify, J};
use super::league::screen_meta;
use super::{vendor, Heard, Seen};
use daedalus_queries::release::wire::VendorQuery;
use daedalus_store::history::read::{Field, Reader};
use daedalus_store::history::Table;
use serde_json::value::RawValue;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

pub(in crate::service::web) mod mcp;

/// read.ts `HEARD_MS`, ingest.ts `GAMES_KEPT`.
const HEARD: Duration = Duration::from_secs(30);
const GAMES_KEPT: usize = 500;

type Fields = Vec<(Vec<u16>, J)>;

fn obj(fields: Vec<(&str, J)>) -> J {
    J::Obj(fields.into_iter().map(|(k, v)| (s16(k), v)).collect())
}
fn jstr(s: &str) -> J {
    J::Str(s16(s))
}
fn at<'a>(v: Option<&'a J>, key: &str) -> Option<&'a J> {
    match v {
        Some(J::Obj(f)) => {
            let key = s16(key);
            f.iter().rev().find(|(k, _)| *k == key).map(|(_, v)| v)
        }
        _ => None,
    }
}
/// `num(v)`: a finite number.
fn num(v: Option<&J>) -> Option<f64> {
    match v {
        Some(J::Num(x)) if x.is_finite() => Some(*x),
        _ => None,
    }
}
/// Assignment to a member: a key keeps its first place.
fn put(fields: &mut Fields, key: &str, value: J) {
    let key = s16(key);
    match fields.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 = value,
        None => fields.push((key, value)),
    }
}
/// `{...o, key: undefined}`: stringify leaves the member out.
fn unset(fields: &mut Fields, key: &str) {
    let key = s16(key);
    fields.retain(|(k, _)| *k != key);
}
/// `String(v)`, `undefined` for a missing member.
fn js_string(v: Option<&J>) -> String {
    match v {
        None => "undefined".into(),
        Some(J::Null) => "null".into(),
        Some(J::Bool(b)) => b.to_string(),
        Some(J::Num(n)) => number(*n),
        Some(J::Str(s)) => String::from_utf16_lossy(s),
        Some(J::Arr(items)) => items
            .iter()
            .map(|i| match i {
                J::Null => String::new(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(J::Obj(_)) => "[object Object]".into(),
    }
}
/// `===` between two JSON values: objects and arrays are never equal.
fn strict_eq(a: Option<&J>, b: Option<&J>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(J::Null), Some(J::Null)) => true,
        (Some(J::Bool(x)), Some(J::Bool(y))) => x == y,
        (Some(J::Num(x)), Some(J::Num(y))) => x == y,
        (Some(J::Str(x)), Some(J::Str(y))) => x == y,
        _ => false,
    }
}
/// A `Map` key's SameValueZero for the values a lobby holds.
fn same_key(a: &J, b: &J) -> bool {
    strict_eq(Some(a), Some(b))
}

// ── names (core/aoe/catalogue.ts, lib/aoe/names.ts) ─────────────────────────

/// The kinds a name can be taught for (`NAME_KINDS`).
const NAME_KINDS: [&str; 5] = ["unit", "building", "tech", "civ", "map"];

/// `names()`: the reader's tables under what the player taught.
#[derive(Default)]
pub(in crate::service::web) struct Names {
    tables: serde_json::Value,
    taught: HashMap<String, String>,
}

impl Names {
    /// `names[kind](id)`, `id` as `String(id)` spells it.
    fn get(&self, kind: &str, id: &str) -> Option<String> {
        if NAME_KINDS.contains(&kind) {
            if let Some(n) = self.taught.get(&format!("{kind} {id}")) {
                return Some(n.clone());
            }
        }
        let t = &self.tables;
        let text = |section: &str| t.get(section)?.get(id)?.as_str().map(str::to_owned);
        let tree = |group: &str| t.get(group)?.get(id)?.get(0)?.as_str().map(str::to_owned);
        match kind {
            "unit" => text("objects").or_else(|| tree("unit")),
            "building" => text("objects").or_else(|| tree("building")),
            "tech" => text("techs").or_else(|| tree("tech")),
            "civ" => text("civs"),
            "map" => text("maps"),
            "terrain" => text("terrain"),
            _ => None,
        }
    }
    fn of(&self, kind: &str, id: Option<&J>) -> Option<String> {
        self.get(kind, &js_string(id))
    }
}

/// The datasets as the reader keeps them (nothing when it gave nothing, as
/// Node's fetch answers an empty `parseNames`), and the copy's `aoe_names`.
pub(in crate::service::web) async fn names(
    feeds: Option<&Path>,
    taught: Vec<(String, String)>,
) -> Names {
    let tables = vendor(feeds, VendorQuery::Aoe)
        .await
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(serde_json::Value::Null);
    Names {
        tables,
        taught: taught.into_iter().collect(),
    }
}

// ── the text the game writes (analysis.ts's regular expressions) ────────────

/// JavaScript's line terminators, which `.` does not match.
fn terminator(c: u16) -> bool {
    matches!(c, 0x0a | 0x0d | 0x2028 | 0x2029)
}
fn space(c: u16) -> bool {
    char::from_u32(c as u32).is_some_and(js_space) || c == 0xfeff
}
fn trim(s: &[u16]) -> &[u16] {
    let start = s.iter().position(|c| !space(*c)).unwrap_or(s.len());
    let end = s.iter().rposition(|c| !space(*c)).map_or(start, |e| e + 1);
    &s[start..end.max(start)]
}
/// ASCII-only case folding, as a non-unicode `/i` does for ASCII patterns.
fn fold(c: u16) -> u16 {
    if (b'A' as u16..=b'Z' as u16).contains(&c) {
        c + 32
    } else {
        c
    }
}
fn eq_ci(s: &[u16], pat: &str) -> bool {
    s.len() == pat.len() && s.iter().zip(pat.bytes()).all(|(c, p)| fold(*c) == p as u16)
}
fn find_ci(s: &[u16], pat: &str, from: usize) -> Option<usize> {
    let n = pat.len();
    (from..=s.len().saturating_sub(n))
        .take_while(|_| s.len() >= n)
        .find(|&i| eq_ci(&s[i..i + n], pat))
}
fn ends_ci(s: &[u16], pat: &str) -> bool {
    s.len() >= pat.len() && eq_ci(&s[s.len() - pat.len()..], pat)
}
fn digit(c: u16) -> bool {
    (b'0' as u16..=b'9' as u16).contains(&c)
}
fn digits_at(s: &[u16], i: usize) -> usize {
    s[i.min(s.len())..]
        .iter()
        .take_while(|c| digit(**c))
        .count()
}
fn text_of(s: &[u16]) -> String {
    String::from_utf16_lossy(s)
}

/// `noticeOf(text)`: `/^(?:<[A-Z]+>)?--(.+)--$/` on the trimmed text.
fn notice_of(text: &[u16]) -> Option<Vec<u16>> {
    let t = trim(text);
    let inner = |from: usize| -> Option<Vec<u16>> {
        let rest = t.get(from..)?;
        if rest.len() < 5
            || rest[..2] != [b'-' as u16; 2]
            || rest[rest.len() - 2..] != [b'-' as u16; 2]
        {
            return None;
        }
        let mid = &rest[2..rest.len() - 2];
        (!mid.iter().any(|c| terminator(*c))).then(|| trim(mid).to_vec())
    };
    let tag = (t.first() == Some(&(b'<' as u16)))
        .then(|| {
            let n = t[1..]
                .iter()
                .take_while(|c| (b'A' as u16..=b'Z' as u16).contains(*c))
                .count();
            (n > 0 && t.get(1 + n) == Some(&(b'>' as u16))).then_some(n + 2)
        })
        .flatten();
    tag.and_then(inner).or_else(|| inner(0))
}

/// `<player_id,N,M>` at `i`: N's digits and the end of the tag.
fn player_tag(s: &[u16], i: usize) -> Option<(Vec<u16>, usize)> {
    let pat = s16("<player_id,");
    if s.get(i..i + pat.len())? != pat.as_slice() {
        return None;
    }
    let a = i + pat.len();
    let n = digits_at(s, a);
    if n == 0 || s.get(a + n) != Some(&(b',' as u16)) {
        return None;
    }
    let b = a + n + 1;
    let m = digits_at(s, b);
    (m > 0 && s.get(b + m) == Some(&(b'>' as u16))).then(|| (s[a..a + n].to_vec(), b + m + 1))
}

/// `/<player_id,(\d+),\d+>\s*(.*)$/.exec(text)`: the player's digits and the rest.
fn advanced(s: &[u16]) -> Option<(Vec<u16>, Vec<u16>)> {
    (0..s.len()).find_map(|i| {
        let (n, end) = player_tag(s, i)?;
        let rest = &s[end..];
        let skip = rest.iter().take_while(|c| space(**c)).count();
        let tail = &rest[skip..];
        (!tail.iter().any(|c| terminator(*c))).then(|| (n, tail.to_vec()))
    })
}

/// `/attacked by Player (\d+)|atacad\w* por (?:el )?jugador (\d+)/i`: the digits.
fn attacker(s: &[u16]) -> Option<Vec<u16>> {
    let word =
        |c: u16| digit(c) || c == b'_' as u16 || (fold(c) >= b'a' as u16 && fold(c) <= b'z' as u16);
    (0..s.len()).find_map(|i| {
        let tail = &s[i..];
        let p = "attacked by player ";
        if tail.len() >= p.len() && eq_ci(&tail[..p.len()], p) {
            let n = digits_at(tail, p.len());
            if n > 0 {
                return Some(tail[p.len()..p.len() + n].to_vec());
            }
        }
        let p = "atacad";
        if tail.len() >= p.len() && eq_ci(&tail[..p.len()], p) {
            // `\w*` gives back only what ` por ` needs: it holds no space.
            let mut j = p.len() + tail[p.len()..].iter().take_while(|c| word(**c)).count();
            for lit in [" por ", "el "] {
                let ok = tail.len() >= j + lit.len() && eq_ci(&tail[j..j + lit.len()], lit);
                if lit == " por " && !ok {
                    return None;
                }
                if ok {
                    j += lit.len();
                }
            }
            let p2 = "jugador ";
            if tail.len() >= j + p2.len() && eq_ci(&tail[j..j + p2.len()], p2) {
                let n = digits_at(tail, j + p2.len());
                if n > 0 {
                    return Some(tail[j + p2.len()..j + p2.len() + n].to_vec());
                }
            }
        }
        None
    })
}

fn created(n: &[u16]) -> bool {
    ends_ci(n, " created")
        || ["creado", "creada", "creados", "creadas"]
            .iter()
            .any(|w| ends_ci(n, &format!(" {w}")))
}
fn built(n: &[u16]) -> bool {
    ends_ci(n, " built")
        || ["construido", "construida", "construidos", "construidas"]
            .iter()
            .any(|w| ends_ci(n, &format!(" {w}")))
}
fn completed(n: &[u16]) -> bool {
    if ends_ci(n, "research complete") {
        return true;
    }
    let mut from = 0;
    while let Some(i) = find_ci(n, "investigaci", from) {
        let j = i + "investigaci".len();
        if let (Some(&o), Some(&e)) = (n.get(j), n.get(j + 1)) {
            if matches!(o, 0x6f | 0x4f | 0xf3 | 0xd3) && fold(e) == b'n' as u16 {
                return true;
            }
        }
        from = i + 1;
    }
    false
}

// ── analyse (lib/aoe/analysis.ts) ───────────────────────────────────────────

const AGES: [(f64, &str); 3] = [(101.0, "feudal"), (102.0, "castle"), (103.0, "imperial")];
const VILLAGERS: [f64; 2] = [83.0, 293.0];
const ECONOMY: [f64; 5] = [83.0, 293.0, 13.0, 128.0, 204.0];
const NOT_ACTIONS: [&str; 5] = ["chat", "view", "state", "end", "game"];
const RESOURCES: [&str; 4] = ["food", "wood", "stone", "gold"];

struct Tally {
    id: f64,
    name: String,
    count: f64,
    first: f64,
    last: f64,
}
fn tally(rows: &mut Vec<Tally>, id: f64, name: String, t: f64, n: f64) {
    match rows.iter_mut().find(|r| r.id == id) {
        Some(r) => {
            r.count += n;
            r.last = t;
        }
        None => rows.push(Tally {
            id,
            name,
            count: n,
            first: t,
            last: t,
        }),
    }
}
fn tally_json(t: &Tally) -> J {
    obj(vec![
        ("id", J::Num(t.id)),
        ("name", jstr(&t.name)),
        ("count", J::Num(t.count)),
        ("first", J::Num(t.first)),
        ("last", J::Num(t.last)),
    ])
}

struct Line {
    number: J,
    name: J,
    civ: String,
    civ_id: J,
    color: J,
    human: bool,
    me: bool,
    ages: Vec<(&'static str, Fields)>,
    queued: Vec<Tally>,
    villagers: f64,
    military: f64,
    placed: Vec<Tally>,
    spots: HashSet<String>,
    researched: Vec<(f64, String, f64)>,
    bought: Fields,
    sold: Fields,
    tributed: Vec<J>,
    actions: f64,
    apm: f64,
    state: Option<J>,
    series: Vec<J>,
    resigned: Option<f64>,
}
impl Line {
    fn mark(&mut self, age: &'static str, field: &str, t: f64) {
        let i = match self.ages.iter().position(|(a, _)| *a == age) {
            Some(i) => i,
            None => {
                self.ages.push((age, vec![]));
                self.ages.len() - 1
            }
        };
        put(&mut self.ages[i].1, field, J::Num(t));
    }
    fn json(&self) -> J {
        let mut f = vec![
            ("number", self.number.clone()),
            ("name", self.name.clone()),
            ("civ", jstr(&self.civ)),
            ("civId", self.civ_id.clone()),
            ("color", self.color.clone()),
            ("human", J::Bool(self.human)),
            ("me", J::Bool(self.me)),
            (
                "ages",
                J::Obj(
                    self.ages
                        .iter()
                        .map(|(a, m)| (s16(a), J::Obj(m.clone())))
                        .collect(),
                ),
            ),
            (
                "queued",
                J::Arr(self.queued.iter().map(tally_json).collect()),
            ),
            ("villagersQueued", J::Num(self.villagers)),
            ("militaryQueued", J::Num(self.military)),
            (
                "placed",
                J::Arr(self.placed.iter().map(tally_json).collect()),
            ),
            (
                "researched",
                J::Arr(
                    self.researched
                        .iter()
                        .map(|(id, name, t)| {
                            obj(vec![
                                ("id", J::Num(*id)),
                                ("name", jstr(name)),
                                ("t", J::Num(*t)),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "market",
                obj(vec![
                    ("bought", J::Obj(self.bought.clone())),
                    ("sold", J::Obj(self.sold.clone())),
                ]),
            ),
            ("tributed", J::Arr(self.tributed.clone())),
            ("actions", J::Num(self.actions)),
            ("apm", J::Num(self.apm)),
            ("state", self.state.clone().unwrap_or(J::Null)),
            ("series", J::Arr(self.series.clone())),
        ];
        if let Some(t) = self.resigned {
            f.push(("resignedAt", J::Num(t)));
        }
        obj(f)
    }
}

/// One game event: `p` left out when it has none.
fn event(t: f64, p: Option<J>, kind: &str, text: &str) -> (f64, J) {
    let mut f = vec![("t", J::Num(t))];
    if let Some(p) = p {
        f.push(("p", p));
    }
    f.push(("kind", jstr(kind)));
    f.push(("text", jstr(text)));
    (t, obj(f))
}

/// Counts by text, the most first (`sorted`).
fn sorted(counts: Vec<(Vec<u16>, f64)>) -> J {
    let mut c = counts;
    c.sort_by(|a, b| b.1.total_cmp(&a.1));
    J::Arr(
        c.into_iter()
            .map(|(t, n)| obj(vec![("text", J::Str(t)), ("count", J::Num(n))]))
            .collect(),
    )
}
fn count(counts: &mut Vec<(Vec<u16>, f64)>, text: &[u16]) {
    match counts.iter_mut().find(|(t, _)| t == text) {
        Some(c) => c.1 += 1.0,
        None => counts.push((text.to_vec(), 1.0)),
    }
}

/// `analyse(lobby, ops, names)`. A value the TypeScript would throw on (a
/// lobby without players, an operation that is not an object) fails.
fn analyse(lobby: &J, ops: &[J], names: &Names) -> Result<(J, f64, Vec<Line>), OpError> {
    let mut unnamed: Vec<(String, J)> = vec![];
    let mut named = |kind: &str, id: Option<&J>| -> String {
        if let Some(n) = names.of(kind, id) {
            return n;
        }
        let label = format!("{kind} {}", js_string(id));
        if !unnamed.iter().any(|(l, _)| *l == label) {
            unnamed.push((
                label.clone(),
                obj(vec![
                    ("kind", jstr(kind)),
                    ("id", id.cloned().unwrap_or(J::Null)),
                    ("label", jstr(&label)),
                ]),
            ));
        }
        label
    };
    let settings = at(Some(lobby), "settings").ok_or(OpError::Failed)?;
    if !matches!(settings, J::Obj(_) | J::Arr(_)) {
        return Err(OpError::Failed);
    }
    let map_id = num(at(Some(settings), "resolved_map_id")).unwrap_or(-1.0);
    named("map", Some(&J::Num(map_id)));
    let owner = at(Some(lobby), "owner");
    let Some(J::Arr(players)) = at(Some(lobby), "players") else {
        return Err(OpError::Failed);
    };
    let mut lines: Vec<Line> = vec![];
    for p in players {
        if !matches!(p, J::Obj(_) | J::Arr(_)) {
            return Err(OpError::Failed);
        }
        let number = at(Some(p), "player_number").cloned();
        let line = Line {
            number: number.clone().unwrap_or(J::Null),
            name: at(Some(p), "name").cloned().unwrap_or(J::Null),
            civ: named("civ", at(Some(p), "civ_id")),
            civ_id: at(Some(p), "civ_id").cloned().unwrap_or(J::Null),
            color: at(Some(p), "color_id").cloned().unwrap_or(J::Null),
            human: strict_eq(at(Some(p), "player_type"), Some(&J::Num(2.0))),
            me: strict_eq(number.as_ref(), owner),
            ages: vec![],
            queued: vec![],
            villagers: 0.0,
            military: 0.0,
            placed: vec![],
            spots: HashSet::new(),
            researched: vec![],
            bought: vec![],
            sold: vec![],
            tributed: vec![],
            actions: 0.0,
            apm: 0.0,
            state: None,
            series: vec![],
            resigned: None,
        };
        let key = line.number.clone();
        match lines.iter().position(|l| same_key(&l.number, &key)) {
            Some(i) => lines[i] = line,
            None => lines.push(line),
        }
    }
    let find = |lines: &[Line], key: &J| lines.iter().position(|l| same_key(&l.number, key));

    let mut events: Vec<(f64, J)> = vec![];
    let mut sites: Vec<J> = vec![];
    let mut chat: Vec<J> = vec![];
    let (mut created_n, mut built_n, mut other_n) = (vec![], vec![], vec![]);
    let mut completed_l: Vec<J> = vec![];
    let mut notices: Vec<J> = vec![];
    let mut villagers_created = 0.0;
    let mut attacks: Vec<(f64, Option<f64>)> = vec![];
    let mut clock = 0.0;
    let mut ended = false;
    let mut ratings: Vec<J> = vec![];

    for op in ops {
        if !matches!(op, J::Obj(_) | J::Arr(_)) {
            return Err(OpError::Failed);
        }
        let o = Some(op);
        let t = num(at(o, "t")).ok_or(OpError::Failed)?;
        if t > clock {
            clock = t;
        }
        let k = match at(o, "k") {
            Some(J::Str(k)) => text_of(k),
            _ => String::new(),
        };
        let li = at(o, "p").and_then(|p| find(&lines, p));
        if let Some(i) = li {
            if !NOT_ACTIONS.contains(&k.as_str()) || !matches!(at(o, "k"), Some(J::Str(_))) {
                lines[i].actions += 1.0;
            }
        }
        match k.as_str() {
            "queue" => {
                let (Some(i), Some(id)) = (li, num(at(o, "unit"))) else {
                    continue;
                };
                let n = num(at(o, "amount")).unwrap_or(1.0);
                let name = named("unit", Some(&J::Num(id)));
                let line = &mut lines[i];
                tally(&mut line.queued, id, name, t, n);
                if VILLAGERS.contains(&id) {
                    line.villagers += n;
                } else if !ECONOMY.contains(&id) {
                    line.military += n;
                }
            }
            "build" | "wall" => {
                let (Some(i), Some(id)) = (li, num(at(o, "building"))) else {
                    continue;
                };
                let spot = format!(
                    "{} {} {}",
                    number(id),
                    js_string(at(o, "x")),
                    js_string(at(o, "y"))
                );
                if !lines[i].spots.insert(spot) {
                    continue;
                }
                let name = named("building", Some(&J::Num(id)));
                let line = &mut lines[i];
                sites.push(obj(vec![
                    ("p", line.number.clone()),
                    ("id", J::Num(id)),
                    ("name", jstr(&name)),
                    ("x", J::Num(num(at(o, "x")).unwrap_or(0.0))),
                    ("y", J::Num(num(at(o, "y")).unwrap_or(0.0))),
                    ("t", J::Num(t)),
                ]));
                tally(&mut line.placed, id, name, t, 1.0);
            }
            "research" => {
                let (Some(i), Some(id)) = (li, num(at(o, "tech"))) else {
                    continue;
                };
                let name = named("tech", Some(&J::Num(id)));
                let line = &mut lines[i];
                let again = line.researched.iter().rev().find(|r| r.0 == id);
                if again.is_some_and(|a| t - a.2 < 10_000.0) {
                    continue;
                }
                line.researched.push((id, name.clone(), t));
                if let Some((_, age)) = AGES.iter().find(|(a, _)| *a == id) {
                    line.mark(age, "clicked", t);
                    let p = line.number.clone();
                    events.push(event(t, Some(p), "age-click", &format!("clicks {name}")));
                }
            }
            "buy" | "sell" => {
                let r = num(at(o, "resource"))
                    .filter(|r| r.fract() == 0.0 && *r >= 0.0 && *r < 4.0)
                    .map(|r| RESOURCES[r as usize].to_owned())
                    .unwrap_or_else(|| format!("resource {}", js_string(at(o, "resource"))));
                let Some(i) = li else { continue };
                let amount = num(at(o, "amount")).unwrap_or(0.0);
                let line = &mut lines[i];
                let book = if k == "buy" {
                    &mut line.bought
                } else {
                    &mut line.sold
                };
                let have = match at(Some(&J::Obj(book.clone())), &r) {
                    Some(J::Num(x)) => *x,
                    _ => 0.0,
                };
                put(book, &r, J::Num(have + amount));
            }
            "tribute" => {
                let Some(i) = li else { continue };
                let n = |k: &str| J::Num(num(at(o, k)).unwrap_or(0.0));
                lines[i].tributed.push(obj(vec![
                    ("to", n("to")),
                    ("food", n("food")),
                    ("wood", n("wood")),
                    ("gold", n("gold")),
                    ("stone", n("stone")),
                ]));
            }
            "resign" => {
                let Some(i) = li else { continue };
                lines[i].resigned = Some(t);
                let p = lines[i].number.clone();
                events.push(event(t, Some(p), "resign", "resigns"));
            }
            "state" => {
                let empty = vec![];
                let players = match at(o, "players") {
                    Some(J::Arr(p)) => p,
                    _ => &empty,
                };
                for raw in players {
                    if *raw == J::Null {
                        return Err(OpError::Failed);
                    }
                    let s = Some(raw);
                    let key = J::Num(num(at(s, "p")).unwrap_or(-1.0));
                    let Some(i) = find(&lines, &key) else {
                        continue;
                    };
                    let point = obj(vec![
                        ("t", J::Num(t)),
                        ("resources", J::Num(num(at(s, "resources")).unwrap_or(0.0))),
                        ("objects", J::Num(num(at(s, "objects")).unwrap_or(0.0))),
                    ]);
                    lines[i].state = Some(point.clone());
                    lines[i].series.push(point);
                }
            }
            "chat" => {
                let text = match at(o, "text") {
                    Some(J::Str(s)) => s.clone(),
                    _ => vec![],
                };
                let Some(notice) = notice_of(&text) else {
                    let adv = advanced(&text);
                    let rest = adv.as_ref().map_or(vec![], |a| a.1.clone());
                    let age = if find_ci(&rest, "feudal", 0).is_some() {
                        Some("feudal")
                    } else if find_ci(&rest, "castle", 0).is_some()
                        || find_ci(&rest, "castillos", 0).is_some()
                    {
                        Some("castle")
                    } else if find_ci(&rest, "imperial", 0).is_some() {
                        Some("imperial")
                    } else {
                        None
                    };
                    let who = adv.as_ref().and_then(|(n, _)| {
                        let n: f64 = text_of(n).parse().ok()?;
                        find(&lines, &J::Num(n))
                    });
                    if let (Some(_), Some(age), Some(i)) = (&adv, age, who) {
                        lines[i].mark(age, "reached", t);
                        let p = lines[i].number.clone();
                        let word = format!("{}{}", age[..1].to_uppercase(), &age[1..]);
                        events.push(event(t, Some(p), "age", &format!("reaches the {word} Age")));
                    } else {
                        let mut s: &[u16] = &text;
                        if s.starts_with(&s16("@#")) && digits_at(s, 2) > 0 {
                            s = &s[2 + digits_at(s, 2)..];
                        }
                        let mut said = vec![];
                        let mut i = 0;
                        while i < s.len() {
                            if let Some((n, end)) = player_tag(s, i) {
                                let name = text_of(&n)
                                    .parse::<f64>()
                                    .ok()
                                    .and_then(|x| find(&lines, &J::Num(x)))
                                    .map(|l| &lines[l].name)
                                    .filter(|n| **n != J::Null);
                                match name {
                                    Some(n) => said.extend(s16(&js_string(Some(n)))),
                                    None => said.extend(s16(&format!("player {}", text_of(&n)))),
                                }
                                i = end;
                            } else {
                                said.push(s[i]);
                                i += 1;
                            }
                        }
                        chat.push(obj(vec![("t", J::Num(t)), ("text", J::Str(said))]));
                    }
                    continue;
                };
                notices.push(obj(vec![
                    ("t", J::Num(t)),
                    ("text", J::Str(notice.clone())),
                ]));
                if let Some(by) = attacker(&notice) {
                    attacks.push((t, text_of(&by).parse().ok()));
                } else if created(&notice) {
                    count(&mut created_n, &notice);
                    if find_ci(&notice, "villager", 0).is_some()
                        || find_ci(&notice, "aldean", 0).is_some()
                    {
                        villagers_created += 1.0;
                    }
                } else if built(&notice) {
                    count(&mut built_n, &notice);
                } else if completed(&notice) {
                    completed_l.push(obj(vec![("text", J::Str(notice)), ("t", J::Num(t))]));
                } else {
                    count(&mut other_n, &notice);
                }
            }
            "end" => {
                ended = true;
                let board = match at(o, "leaderboards") {
                    Some(J::Arr(b)) => b.first(),
                    _ => None,
                };
                ratings = vec![];
                if let Some(J::Arr(rows)) = at(board, "players") {
                    for r in rows {
                        if *r == J::Null {
                            return Err(OpError::Failed);
                        }
                        let n = |k: &str| J::Num(num(at(Some(r), k)).unwrap_or(0.0));
                        ratings.push(obj(vec![
                            ("p", n("p")),
                            ("rating", n("rating")),
                            ("rank", n("rank")),
                        ]));
                    }
                }
            }
            _ => {}
        }
    }

    let minutes = (clock / 60_000.0).max(1.0 / 60.0);
    for line in &mut lines {
        line.queued.sort_by(|a, b| b.count.total_cmp(&a.count));
        line.placed.sort_by(|a, b| a.first.total_cmp(&b.first));
        line.apm = (line.actions / minutes + 0.5).floor();
    }
    // An attack warning repeats while the fight goes on: one per half minute.
    let kept: Vec<(f64, Option<f64>)> = attacks
        .iter()
        .enumerate()
        .filter(|(n, a)| *n == 0 || a.0 - attacks[n - 1].0 > 30_000.0)
        .map(|(_, a)| *a)
        .collect();
    for (t, by) in &kept {
        events.push(event(
            *t,
            by.map(J::Num),
            "attack",
            "attacks the recording player",
        ));
    }
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    let own = obj(vec![
        ("created", sorted(created_n)),
        ("built", sorted(built_n)),
        ("completed", J::Arr(completed_l)),
        ("other", sorted(other_n)),
        ("villagersCreated", J::Num(villagers_created)),
        (
            "attacks",
            J::Arr(
                kept.iter()
                    .map(|(t, by)| obj(vec![("t", J::Num(*t)), ("by", by.map_or(J::Null, J::Num))]))
                    .collect(),
            ),
        ),
        ("notices", J::Arr(notices)),
    ]);
    let analysis = obj(vec![
        ("clock", J::Num(clock)),
        ("ended", J::Bool(ended)),
        ("players", J::Arr(lines.iter().map(Line::json).collect())),
        ("own", own),
        ("sites", J::Arr(sites)),
        ("events", J::Arr(events.into_iter().map(|e| e.1).collect())),
        ("chat", J::Arr(chat)),
        ("ratings", J::Arr(ratings)),
        (
            "unnamed",
            J::Arr(unnamed.into_iter().map(|u| u.1).collect()),
        ),
    ]);
    Ok((analysis, clock, lines))
}

/// The ingest's `summarise(lobby, analyse(lobby, ops, names), names)`, and
/// the analysis's clock (core/aoe/ingest.ts, a `status` frame); None where
/// the TypeScript throws.
pub(in crate::service::web) fn summary_of(lobby: &J, ops: &[J], names: &Names) -> Option<(J, f64)> {
    let (analysis, clock, lines) = analyse(lobby, ops, names).ok()?;
    let ended = at(Some(&analysis), "ended") == Some(&J::Bool(true));
    Some((summarise(lobby, ended, clock, &lines, names), clock))
}

/// `summarise(lobby, analysis, names)`.
fn summarise(lobby: &J, ended: bool, clock: f64, lines: &[Line], names: &Names) -> J {
    let settings = at(Some(lobby), "settings");
    let map_id = num(at(settings, "resolved_map_id")).unwrap_or(-1.0);
    let ranked = at(settings, "ranked") == Some(&J::Bool(true))
        || at(settings, "matchmaking") == Some(&J::Bool(true));
    let players = lines
        .iter()
        .map(|p| {
            let ages = p
                .ages
                .iter()
                .map(|(age, mark)| {
                    let m = J::Obj(mark.clone());
                    let v = num(at(Some(&m), "reached"))
                        .or_else(|| num(at(Some(&m), "clicked")))
                        .unwrap_or(0.0);
                    (s16(age), J::Num(v))
                })
                .collect();
            obj(vec![
                ("number", p.number.clone()),
                ("name", p.name.clone()),
                ("civ", jstr(&p.civ)),
                ("civId", p.civ_id.clone()),
                ("me", J::Bool(p.me)),
                ("resigned", J::Bool(p.resigned.is_some())),
                ("ages", J::Obj(ages)),
            ])
        })
        .collect();
    obj(vec![
        (
            "map",
            jstr(
                &names
                    .of("map", Some(&J::Num(map_id)))
                    .unwrap_or_else(|| format!("map {}", number(map_id))),
            ),
        ),
        ("mapId", J::Num(map_id)),
        ("duration", J::Num(clock)),
        ("ended", J::Bool(ended)),
        ("ranked", J::Bool(ranked)),
        ("players", J::Arr(players)),
    ])
}

// ── the copy ────────────────────────────────────────────────────────────────

/// What the reads take from the copy.
#[derive(Default)]
pub(super) struct Copy {
    /// `aoe_clients`: node, when (ISO), body.
    clients: Vec<(String, String, J)>,
    /// `aoe_names`: `kind id` → name.
    taught: Vec<(String, String)>,
    /// One game's row (node, lobby, status) and its operations, when asked.
    game: Option<(Option<String>, J, J)>,
    ops: Vec<J>,
    /// `listGames`: the newest rows, without lobbies.
    list: Vec<J>,
    sizes: Vec<J>,
    /// The machines' names.
    names: HashMap<String, String>,
}

fn text_field(v: &Option<String>) -> Option<String> {
    match v.as_deref().and_then(parse) {
        Some(J::Str(s)) => String::from_utf16(&s).ok(),
        _ => None,
    }
}

fn json_field(v: &Option<String>) -> J {
    v.as_deref().and_then(parse).unwrap_or(J::Null)
}

/// One read of the copy: the clients and taught names always, one game
/// with `game`, the list with `list`.
fn read_copy(
    game: Option<String>,
    list: bool,
    clients: bool,
) -> impl FnOnce(&mut Reader) -> Result<Copy, OpError> {
    move |reader| {
        let read = reader.read(|view| {
            let mut c = Copy::default();
            let bad = || anyhow::anyhow!("aoe");
            view.rows(
                Table::AoeNames,
                &[
                    Field::Json("$.kind"),
                    Field::Json("$.id"),
                    Field::Json("$.name"),
                ],
                |v| {
                    let id = match v[1].as_deref().and_then(parse) {
                        Some(J::Num(n)) => number(n),
                        _ => return Err(bad()),
                    };
                    let kind = text_field(&v[0]).ok_or_else(bad)?;
                    c.taught
                        .push((format!("{kind} {id}"), text_field(&v[2]).ok_or_else(bad)?));
                    Ok(())
                },
            )?;
            if clients {
                view.rows(
                    Table::AoeClients,
                    &[
                        Field::Json("$.node_id"),
                        Field::Json("$.at"),
                        Field::Json("$.body"),
                    ],
                    |v| {
                        let at = text_field(&v[1]).and_then(|t| iso(&t)).ok_or_else(bad)?;
                        c.clients
                            .push((text_field(&v[0]).ok_or_else(bad)?, at, json_field(&v[2])));
                        Ok(())
                    },
                )?;
            }
            if let Some(key) = &game {
                view.rows(
                    Table::AoeGames,
                    &[
                        Field::Json("$.key"),
                        Field::Json("$.node_id"),
                        Field::Json("$.lobby"),
                        Field::Json("$.status"),
                    ],
                    |v| {
                        if text_field(&v[0]).as_deref() == Some(key.as_str()) {
                            c.game =
                                Some((text_field(&v[1]), json_field(&v[2]), json_field(&v[3])));
                        }
                        Ok(())
                    },
                )?;
                let mut batches = vec![];
                view.rows(
                    Table::AoeOps,
                    &[
                        Field::Json("$.key"),
                        Field::Json("$.first"),
                        Field::Json("$.ops"),
                    ],
                    |v| {
                        if text_field(&v[0]).as_deref() == Some(key.as_str()) {
                            let first = match v[1].as_deref().and_then(parse) {
                                Some(J::Num(n)) => n,
                                _ => return Err(bad()),
                            };
                            batches.push((first, json_field(&v[2])));
                        }
                        Ok(())
                    },
                )?;
                batches.sort_by(|a, b| a.0.total_cmp(&b.0));
                for (_, ops) in batches {
                    match ops {
                        J::Arr(items) => c.ops.extend(items),
                        _ => return Err(bad()),
                    }
                }
            }
            if list {
                let mut rows = vec![];
                view.rows(
                    Table::AoeGames,
                    &[
                        Field::Json("$.key"),
                        Field::Json("$.node_id"),
                        Field::Json("$.started_at"),
                        Field::Json("$.ended_at"),
                        Field::Json("$.updated_at"),
                        Field::Json("$.status"),
                        Field::Json("$.summary"),
                        Field::Json("$.ops"),
                    ],
                    |v| {
                        let stamp = |i: usize| text_field(&v[i]);
                        let order = stamp(2)
                            .or_else(|| stamp(4))
                            .and_then(|t| micros(&t))
                            .ok_or_else(bad)?;
                        let date = |i: usize| match stamp(i) {
                            Some(t) => iso(&t).map(|t| jstr(&t)).ok_or_else(bad),
                            None => Ok(J::Null),
                        };
                        let status = json_field(&v[5]);
                        let live = at(Some(&status), "live") == Some(&J::Bool(true));
                        let item = (
                            text_field(&v[0]).ok_or_else(bad)?,
                            text_field(&v[1]),
                            date(2)?,
                            date(3)?,
                            json_field(&v[7]),
                            live,
                            json_field(&v[6]),
                        );
                        rows.push((order, item));
                        Ok(())
                    },
                )?;
                rows.sort_by_key(|r| std::cmp::Reverse(r.0));
                rows.truncate(GAMES_KEPT);
                c.list = rows
                    .into_iter()
                    .map(|(_, (key, node, started, ended, ops, live, summary))| {
                        obj(vec![
                            ("key", jstr(&key)),
                            ("nodeId", node.map_or(J::Null, |n| jstr(&n))),
                            ("startedAt", started),
                            ("endedAt", ended),
                            ("ops", ops),
                            ("live", J::Bool(live)),
                            ("summary", summary),
                        ])
                    })
                    .collect();
                for table in [Table::AoeClients, Table::AoeGames, Table::AoeOps] {
                    let (rows, bytes) = view.size(table)?;
                    c.sizes.push(obj(vec![
                        ("table", jstr(table.name())),
                        ("bytes", J::Num(bytes as f64)),
                        ("rows", J::Num(rows as f64)),
                    ]));
                }
            }
            Ok(c)
        });
        let mut c = match read {
            Ok(Some((_, c))) => c,
            _ => return Err(OpError::Failed),
        };
        if clients {
            for n in super::super::nodes::all_rows(reader)? {
                let name = super::league::display_name(&n)?;
                c.names.insert(n.id.clone(), name);
            }
        }
        Ok(c)
    }
}

// ── readGame ────────────────────────────────────────────────────────────────

/// Node's `Buffer.from(text, 'base64')`: both alphabets, anything else
/// skipped, up to the first `=`.
fn base64(text: &[u16]) -> Vec<u8> {
    let mut out = vec![];
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in text {
        let v = match c {
            0x41..=0x5a => c - 0x41,
            0x61..=0x7a => c - 0x61 + 26,
            0x30..=0x39 => c - 0x30 + 52,
            0x2b | 0x2d => 62,
            0x2f | 0x5f => 63,
            0x3d => break,
            _ => continue,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

/// `readGame(key)`: None for a game the copy does not hold or without a lobby.
fn read_game(
    key: &str,
    heard: Option<&Heard>,
    copy: &Copy,
    names: &Names,
    now: Instant,
) -> Result<Option<J>, OpError> {
    let held_lobby = heard
        .and_then(|h| h.lobby.as_deref())
        .map(|t| parse(t).ok_or(OpError::Failed))
        .transpose()?;
    let held_status = heard
        .and_then(|h| h.status.as_deref())
        .map(|t| parse(t).ok_or(OpError::Failed))
        .transpose()?;
    let (row_node, row_lobby, row_status) = match &copy.game {
        Some((n, l, s)) => (n.clone(), Some(l.clone()), Some(s.clone())),
        None if held_lobby.is_some() => (None, None, None),
        None => return Ok(None),
    };
    let lobby = held_lobby.or(row_lobby).unwrap_or(J::Null);
    if lobby == J::Null {
        return Ok(None);
    }
    let status = held_status.or(row_status).unwrap_or(J::Null);
    let node = heard.and_then(|h| h.node.clone()).or(row_node);
    let (analysis, clock, lines) = analyse(&lobby, &copy.ops, names)?;
    let ended = at(Some(&analysis), "ended") == Some(&J::Bool(true));
    let J::Obj(fields) = &lobby else {
        return Err(OpError::Failed);
    };
    let map = at(Some(&lobby), "map").ok_or(OpError::Failed)?;
    let J::Obj(map_fields) = map else {
        return Err(OpError::Failed);
    };
    let terrain = match at(Some(map), "terrain") {
        None | Some(J::Null) => vec![],
        Some(J::Str(t)) => t.clone(),
        Some(_) => return Err(OpError::Failed),
    };
    let mut seen = HashSet::new();
    let mut palette = vec![];
    for b in base64(&terrain) {
        if seen.insert(b) {
            if let Some(colour) = names.get("terrain", &b.to_string()) {
                put(&mut palette, &b.to_string(), jstr(&colour));
            }
        }
    }
    let mut map_out = map_fields.clone();
    put(&mut map_out, "palette", J::Obj(palette));
    let rest: Fields = fields
        .iter()
        .filter(|(k, _)| *k != s16("map"))
        .cloned()
        .collect();
    let live = at(Some(&status), "live") == Some(&J::Bool(true))
        && heard.is_some_and(|h| now.duration_since(h.at) < HEARD);
    let summary = summarise(&lobby, ended, clock, &lines, names);
    Ok(Some(obj(vec![
        ("key", jstr(key)),
        ("nodeId", node.map_or(J::Null, |n| jstr(&n))),
        ("lobby", J::Obj(rest)),
        ("map", J::Obj(map_out)),
        ("status", status),
        ("live", J::Bool(live)),
        ("analysis", analysis),
        ("summary", summary),
    ])))
}

fn reply(v: &J) -> Reply {
    RawValue::from_string(stringify(Some(v))).map_err(|_| OpError::Failed)
}

/// `aoe.match`: one game analysed, or null.
pub(super) async fn aoe_match(feeds: Option<&Path>, key: String) -> Reply {
    let seen = super::seen().await;
    let copy = with_reader(read_copy(Some(key.clone()), false, false)).await?;
    let names = names(feeds, copy.taught.clone()).await;
    let game = read_game(&key, seen.aoe.get(&key), &copy, &names, Instant::now())?;
    reply(&game.unwrap_or(J::Null))
}

// ── readLive ────────────────────────────────────────────────────────────────

fn strings(v: Option<&J>) -> J {
    match v {
        Some(J::Arr(items)) => J::Arr(
            items
                .iter()
                .filter(|i| matches!(i, J::Str(_)))
                .cloned()
                .collect(),
        ),
        _ => J::Arr(vec![]),
    }
}

/// One machine's reader (`AoeMachine`), and the game it plays.
fn machine(id: &str, name: &str, at_: &str, body: &J, seen: &Seen) -> (J, Option<String>) {
    let b = Some(body);
    let p = at(b, "playing");
    let playing = match at(p, "key") {
        Some(J::Str(k)) => Some((
            k.clone(),
            match at(p, "file") {
                Some(J::Str(f)) => J::Str(f.clone()),
                _ => J::Null,
            },
        )),
        _ => None,
    };
    let text = |k: &str| match at(b, k) {
        Some(J::Str(s)) => J::Str(s.clone()),
        _ => J::Null,
    };
    let number_or_0 = |k: &str| match at(b, k) {
        Some(J::Num(n)) => J::Num(*n),
        _ => J::Num(0.0),
    };
    let value = obj(vec![
        ("id", jstr(id)),
        ("name", jstr(name)),
        ("at", jstr(at_)),
        ("found", J::Bool(at(b, "found") == Some(&J::Bool(true)))),
        ("dirs", strings(at(b, "dirs"))),
        ("looked", strings(at(b, "looked"))),
        ("recordings", number_or_0("recordings")),
        (
            "playing",
            match &playing {
                Some((k, f)) => obj(vec![("key", J::Str(k.clone())), ("file", f.clone())]),
                None => J::Null,
            },
        ),
        ("error", text("error")),
        ("dropped", number_or_0("dropped")),
        ("screen", screen_meta(seen.screens.get(id), "aoe", false)),
    ]);
    (value, playing.map(|(k, _)| text_of(&k)))
}

/// `aoe.now`.
pub(super) async fn aoe_now(feeds: Option<&Path>) -> Reply {
    let seen = super::seen().await;
    let copy = with_reader(read_copy(None, false, true)).await?;
    // Memory's word first, then the table's (`clients()`).
    let mut ids: Vec<&String> = seen.aoe_clients.keys().collect();
    ids.sort();
    let mut clients: Vec<(String, String, J)> = vec![];
    for id in ids {
        let (at_, body) = &seen.aoe_clients[id];
        clients.push((id.clone(), at_.clone(), parse(body).ok_or(OpError::Failed)?));
    }
    for (id, at_, body) in &copy.clients {
        if !clients.iter().any(|c| c.0 == *id) {
            clients.push((id.clone(), at_.clone(), body.clone()));
        }
    }
    let mut machines: Vec<(String, J, Option<String>)> = clients
        .iter()
        .map(|(id, at_, body)| {
            let name = copy.names.get(id).cloned().unwrap_or_else(|| id.clone());
            let empty = J::Obj(vec![]);
            let body = if *body == J::Null { &empty } else { body };
            let (v, playing) = machine(id, &name, at_, body, &seen);
            (name, v, playing)
        })
        .collect();
    machines.sort_by(|a, b| locale_cmp(&a.0, &b.0));
    let playing = machines.iter().find_map(|m| m.2.clone());
    let game = match playing {
        None => J::Null,
        Some(key) => {
            let one = with_reader(read_copy(Some(key.clone()), false, false)).await?;
            let names = names(feeds, one.taught.clone()).await;
            read_game(&key, seen.aoe.get(&key), &one, &names, Instant::now())?.unwrap_or(J::Null)
        }
    };
    reply(&obj(vec![
        (
            "machines",
            J::Arr(machines.into_iter().map(|m| m.1).collect()),
        ),
        ("game", game),
        ("gamesKept", J::Num(GAMES_KEPT as f64)),
    ]))
}

// ── readGames ───────────────────────────────────────────────────────────────

/// `renamed(summary, names)`: today's names over the ones kept.
fn renamed(s: &J, names: &Names) -> Result<J, OpError> {
    let J::Obj(fields) = s else {
        // `{...s}` of anything else keeps nothing of it but an array's indices.
        return Ok(J::Obj(vec![]));
    };
    let mut out = fields.clone();
    let map_id = at(Some(s), "mapId");
    if map_id.is_some() {
        match names
            .of("map", map_id)
            .map(|n| jstr(&n))
            .or_else(|| at(Some(s), "map").cloned())
        {
            Some(v) => put(&mut out, "map", v),
            None => unset(&mut out, "map"),
        }
    }
    if let Some(players) = at(Some(s), "players") {
        let J::Arr(players) = players else {
            return Err(OpError::Failed);
        };
        let mut list = vec![];
        for p in players {
            let mut pf = match p {
                J::Obj(f) => f.clone(),
                J::Null => return Err(OpError::Failed),
                _ => vec![],
            };
            let civ_id = at(Some(p), "civId");
            let civ = civ_id
                .and_then(|id| names.of("civ", Some(id)))
                .map(|n| jstr(&n))
                .or_else(|| at(Some(p), "civ").cloned());
            match civ {
                Some(v) => put(&mut pf, "civ", v),
                None => unset(&mut pf, "civ"),
            }
            list.push(J::Obj(pf));
        }
        put(&mut out, "players", J::Arr(list));
    }
    Ok(J::Obj(out))
}

/// `aoe.history`.
pub(super) async fn aoe_history(feeds: Option<&Path>) -> Reply {
    let copy = with_reader(read_copy(None, true, false)).await?;
    let names = names(feeds, copy.taught.clone()).await;
    let mut games = vec![];
    for g in &copy.list {
        let J::Obj(f) = g else { continue };
        let mut f = f.clone();
        let summary = renamed(at(Some(g), "summary").unwrap_or(&J::Null), &names)?;
        put(&mut f, "summary", summary);
        games.push(J::Obj(f));
    }
    reply(&obj(vec![
        ("games", J::Arr(games)),
        ("storage", J::Arr(copy.sizes.clone())),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_text_is_read_as_the_expressions_read_it() {
        assert_eq!(
            notice_of(&s16("  <AI>--Villager Created--  ")),
            Some(s16("Villager Created"))
        );
        assert_eq!(notice_of(&s16("--x--")), Some(s16("x")));
        assert_eq!(notice_of(&s16("----")), None);
        assert_eq!(notice_of(&s16("--a\nb--")), None);
        let (n, rest) = advanced(&s16("@#3<player_id,2,1> advanced to the Feudal Age")).unwrap();
        assert_eq!(
            (text_of(&n), text_of(&rest)),
            ("2".into(), "advanced to the Feudal Age".into())
        );
        assert_eq!(
            attacker(&s16("Your units are being Attacked by Player 3!")),
            Some(s16("3"))
        );
        assert_eq!(
            attacker(&s16("Has sido atacado por el jugador 12")),
            Some(s16("12"))
        );
        assert_eq!(attacker(&s16("atacados por jugador 4")), Some(s16("4")));
        assert!(created(&s16("Villager Created")) && created(&s16("Aldeano CREADO")));
        assert!(built(&s16("House Built")) && !built(&s16("Builder")));
        assert!(
            completed(&s16("Loom Research Complete")) && completed(&s16("investigaciÓn lista"))
        );
        assert_eq!(base64(&s16("AAEC-_==ignored")), vec![0, 1, 2, 251]);
    }
}
