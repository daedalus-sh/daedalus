//! A live game as a reader with seconds to spare wants it: lib/league/brief.ts
//! `brief` over lib/league/objectives.ts `objectives`, on the summary
//! frames/league.rs `live_summary` makes, in the same words and key order.
use super::super::super::frames::league_mcp::{Catalogue, Change, Machine};
use super::super::super::reports::{self, J};
use super::super::get;
use super::shop::{damage_kind, mix};
use super::{num0, obj, round, s, some, string, to_fixed};

/// One item in a bag (`LivePlayer.items`).
pub(super) struct Item {
    pub(super) id: f64,
    pub(super) name: Vec<u16>,
    pub(super) count: f64,
    pub(super) price: f64,
    pub(super) slot: f64,
}
/// `LivePlayer`.
pub(super) struct Player {
    pub(super) riot_id: Vec<u16>,
    pub(super) champion: Vec<u16>,
    pub(super) team: Vec<u16>,
    position: Option<Vec<u16>>,
    level: Option<f64>,
    kills: f64,
    deaths: f64,
    assists: f64,
    cs: f64,
    ward_score: f64,
    is_dead: bool,
    respawn: Option<f64>,
    pub(super) items: Vec<Item>,
    item_gold: f64,
    spells: J,
    keystone: J,
}
struct Event {
    name: Vec<u16>,
    time: f64,
    detail: J,
}
struct Team {
    name: Vec<u16>,
    kills: f64,
    item_gold: f64,
    players: Vec<Player>,
}
/// `LiveSummary`, read back from its JSON.
pub(super) struct Live {
    pub(super) game_time: f64,
    mode: J,
    me_riot: Option<Vec<u16>>,
    pub(super) me_team: Option<Vec<u16>>,
    pub(super) gold: Option<f64>,
    pub(super) stats: J,
    teams: Vec<Team>,
    events: Vec<Event>,
}

fn text(v: Option<&J>) -> Option<Vec<u16>> {
    match v {
        Some(J::Str(t)) => Some(t.clone()),
        _ => None,
    }
}
fn opt(v: Option<&J>) -> Option<f64> {
    match v {
        Some(J::Num(n)) => Some(*n),
        _ => None,
    }
}
fn list(v: Option<&J>) -> &[J] {
    match v {
        Some(J::Arr(a)) => a,
        _ => &[],
    }
}

impl Live {
    /// The summary as `liveSummary` wrote it.
    pub(super) fn of(summary: &J) -> Live {
        let me = get(summary, "me");
        let player = |p: &J| Player {
            riot_id: text(get(p, "riotId")).unwrap_or_default(),
            champion: text(get(p, "champion")).unwrap_or_default(),
            team: text(get(p, "team")).unwrap_or_default(),
            position: text(get(p, "position")),
            level: opt(get(p, "level")),
            kills: num0(get(p, "kills")),
            deaths: num0(get(p, "deaths")),
            assists: num0(get(p, "assists")),
            cs: num0(get(p, "cs")),
            ward_score: num0(get(p, "wardScore")),
            is_dead: get(p, "isDead") == Some(&J::Bool(true)),
            respawn: opt(get(p, "respawn")),
            items: list(get(p, "items"))
                .iter()
                .map(|i| Item {
                    id: num0(get(i, "id")),
                    name: text(get(i, "name")).unwrap_or_default(),
                    count: num0(get(i, "count")),
                    price: num0(get(i, "price")),
                    slot: num0(get(i, "slot")),
                })
                .collect(),
            item_gold: num0(get(p, "itemGold")),
            spells: get(p, "spells").cloned().unwrap_or(J::Arr(vec![])),
            keystone: get(p, "keystone").cloned().unwrap_or(J::Null),
        };
        let teams = match get(summary, "teams") {
            Some(J::Obj(t)) => t
                .iter()
                .map(|(k, t)| Team {
                    name: k.clone(),
                    kills: num0(get(t, "kills")),
                    item_gold: num0(get(t, "itemGold")),
                    players: list(get(t, "players")).iter().map(player).collect(),
                })
                .collect(),
            _ => vec![],
        };
        Live {
            game_time: num0(get(summary, "gameTime")),
            mode: get(summary, "mode").cloned().unwrap_or(J::Null),
            me_riot: me.and_then(|m| text(get(m, "riotId"))),
            me_team: me.and_then(|m| text(get(m, "team"))),
            gold: me.and_then(|m| opt(get(m, "gold"))),
            stats: me
                .and_then(|m| get(m, "stats"))
                .cloned()
                .unwrap_or(J::Obj(vec![])),
            teams,
            events: list(get(summary, "events"))
                .iter()
                .map(|e| Event {
                    name: text(get(e, "name")).unwrap_or_default(),
                    time: num0(get(e, "time")),
                    detail: get(e, "detail").cloned().unwrap_or(J::Obj(vec![])),
                })
                .collect(),
        }
    }
    /// `Object.values(live.teams).flatMap((t) => t.players)`.
    pub(super) fn players(&self) -> impl Iterator<Item = &Player> {
        self.teams.iter().flat_map(|t| t.players.iter())
    }
    /// The player's own row.
    pub(super) fn me(&self) -> Option<&Player> {
        let riot = self.me_riot.as_ref()?;
        self.players().find(|p| p.riot_id == *riot)
    }
    fn team(&self, side: &[u16]) -> Option<&Team> {
        self.teams.iter().find(|t| t.name == side)
    }
}

fn clock(secs: f64) -> String {
    let t = secs.floor().max(0.0);
    format!(
        "{}:{:0>2}",
        reports::number((t / 60.0).floor()),
        reports::number(t % 60.0)
    )
}
fn signed(n: f64) -> String {
    format!(
        "{}{}",
        if n >= 0.0 { "+" } else { "" },
        reports::number(round(n))
    )
}
fn short(riot_id: &[u16]) -> &[u16] {
    let hash = u16::from(b'#');
    match riot_id.iter().position(|c| *c == hash) {
        Some(i) => &riot_id[..i],
        None => riot_id,
    }
}
fn u(t: &[u16]) -> String {
    String::from_utf16_lossy(t)
}
fn eq(t: &[u16], want: &str) -> bool {
    t.iter().copied().eq(want.encode_utf16())
}

fn role(p: &Player) -> Option<&'static str> {
    Some(match u(p.position.as_deref()?).as_str() {
        "TOP" => "top",
        "JUNGLE" => "jungle",
        "MIDDLE" => "mid",
        "BOTTOM" => "bot",
        "UTILITY" => "support",
        _ => return None,
    })
}

fn kinds_of(m: Option<&Machine>, champion: &[u16]) -> Option<J> {
    m?.kinds(champion).map(|k| {
        s(&k.iter()
            .map(|r| String::from_utf16_lossy(r))
            .collect::<Vec<_>>()
            .join("/"))
    })
}

fn row(p: &Player, m: Option<&Machine>, cat: Option<&Catalogue>) -> Vec<(&'static str, Option<J>)> {
    let kind = cat.and_then(|c| damage_kind(&mix(c, p.items.iter().map(|i| (i.id, i.count)))));
    vec![
        ("champion", Some(J::Str(p.champion.clone()))),
        ("role", role(p).map(s)),
        ("type", kinds_of(m, &p.champion)),
        ("level", Some(p.level.map_or(J::Null, J::Num))),
        (
            "kda",
            Some(s(&format!(
                "{}/{}/{}",
                reports::number(p.kills),
                reports::number(p.deaths),
                reports::number(p.assists)
            ))),
        ),
        ("cs", Some(J::Num(p.cs))),
        (
            "items",
            Some(J::Arr(
                p.items
                    .iter()
                    .filter(|i| i.price > 0.0 || i.slot < 6.0)
                    .map(|i| {
                        if i.count > 1.0 {
                            s(&format!("{} x{}", u(&i.name), reports::number(i.count)))
                        } else {
                            J::Str(i.name.clone())
                        }
                    })
                    .collect(),
            )),
        ),
        ("itemValue", Some(J::Num(p.item_gold))),
        ("builds", kind.map(s)),
        ("spells", Some(p.spells.clone())),
        (
            "deadFor",
            p.is_dead.then(|| J::Num(p.respawn.unwrap_or(0.0).ceil())),
        ),
    ]
}

/// `eventLine(e, champ)`.
fn event_line(e: &Event, champ: &dyn Fn(&[u16]) -> String) -> Option<String> {
    let d = &e.detail;
    let at = |k: &str| get(d, k);
    let who = match at("KillerName") {
        Some(J::Str(k)) => Some(champ(k)),
        _ => None,
    };
    let who_or = |dflt: &str| who.clone().unwrap_or_else(|| dflt.to_owned());
    let with_whom = match at("Assisters") {
        Some(J::Arr(a)) if !a.is_empty() => format!(
            " with {}",
            a.iter()
                .map(|x| champ(&string(Some(x)).encode_utf16().collect::<Vec<_>>()))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => String::new(),
    };
    let stolen = if at("Stolen") == Some(&s("True")) || at("Stolen") == Some(&J::Bool(true)) {
        " (stolen)"
    } else {
        ""
    };
    let champ_of = |k: &str| champ(&string(at(k)).encode_utf16().collect::<Vec<_>>());
    Some(match u(&e.name).as_str() {
        "ChampionKill" => format!(
            "{} killed {}{with_whom}",
            who_or("?"),
            champ_of("VictimName")
        ),
        "Multikill" => format!("{} multikill x{}", who_or("?"), string(at("KillStreak"))),
        "Ace" => format!("Ace by {}", string(at("AcingTeam"))),
        "FirstBlood" => format!("First blood: {}", champ_of("Recipient")),
        name @ ("TurretKilled" | "InhibKilled") => {
            let target = match at("TurretKilled") {
                None | Some(J::Null) => at("InhibKilled"),
                t => t,
            };
            let m = turret(&string(target), false);
            let (lane, which, whose) = match m {
                None => ("", "", ""),
                Some((side, lane, which)) => (lane, which, side),
            };
            if name == "TurretKilled" {
                format!("{} took {whose}'s {lane} {which} tower", who_or("Minions"))
            } else {
                format!("{} took {whose}'s {lane} inhibitor", who_or("Minions"))
            }
        }
        "DragonKill" => format!(
            "{} took the {} dragon{with_whom}{stolen}",
            who_or("?"),
            string(at("DragonType"))
        ),
        "HordeKill" => format!("{} took a Voidgrub{stolen}", who_or("?")),
        "HeraldKill" => format!("{} took the Rift Herald{stolen}", who_or("?")),
        "BaronKill" => format!("{} took Baron{with_whom}{stolen}", who_or("?")),
        "InhibRespawned" => "An inhibitor respawned".into(),
        "GameEnd" => format!("Game over: {}", string(at("Result"))),
        _ => return None,
    })
}

/// `/_T(Order|Chaos)_(L[012])_(P[1-5])/` over a structure's name (anchored
/// at `^(?:Turret|Inhib)` when `anchored`): whose, which lane, which tower.
fn turret(name: &str, anchored: bool) -> Option<(&'static str, &'static str, &'static str)> {
    let starts: Vec<usize> = if anchored {
        ["Turret", "Inhib"]
            .iter()
            .filter(|p| name.starts_with(*p))
            .map(|p| p.len())
            .collect()
    } else {
        name.match_indices("_T").map(|(i, _)| i).collect()
    };
    for start in starts {
        let rest = &name[start..];
        let Some(rest) = rest.strip_prefix("_T") else {
            continue;
        };
        let (side, rest) = if let Some(r) = rest.strip_prefix("Order") {
            ("ORDER", r)
        } else if let Some(r) = rest.strip_prefix("Chaos") {
            ("CHAOS", r)
        } else {
            continue;
        };
        let b = rest.as_bytes();
        if b.len() < 7 || b[0] != b'_' || b[1] != b'L' || b[3] != b'_' || b[4] != b'P' {
            continue;
        }
        let lane = match b[2] {
            b'0' => "bot",
            b'1' => "mid",
            b'2' => "top",
            _ => continue,
        };
        let which = match b[5] {
            b'3' => "outer",
            b'2' => "inner",
            b'1' => "inhibitor",
            b'4' | b'5' => "nexus",
            _ => continue,
        };
        return Some((side, lane, which));
    }
    None
}

/// `null.toFixed(2)`.
const TO_FIXED_OF_NULL: &str = "Cannot read properties of null (reading 'toFixed')";

// ── objectives.ts ───────────────────────────────────────────────────────────

const SEASON: &str = "2026";
const DRAGON_FIRST: f64 = 300.0;
const DRAGON_RESPAWN: f64 = 300.0;
const SOUL_AT: usize = 4;
const ELDER_AFTER_SOUL: f64 = 360.0;
const ELDER_RESPAWN: f64 = 360.0;
const ELDER_BUFF: f64 = 150.0;
const GRUBS_SPAWN: f64 = 480.0;
const GRUBS_COUNT: f64 = 3.0;
const GRUBS_GONE: f64 = 885.0;
const HERALD_SPAWN: f64 = 900.0;
const HERALD_GONE: f64 = 1185.0;
const BARON_SPAWN: f64 = 1200.0;
const BARON_RESPAWN: f64 = 360.0;
const BARON_BUFF: f64 = 180.0;
const INHIB_RESPAWN: f64 = 300.0;

#[derive(Default)]
struct Side {
    towers: f64,
    towers_lost: Vec<String>,
    inhibitors: f64,
    dragons: Vec<String>,
    soul: Option<String>,
    elders: f64,
    grubs: f64,
    heralds: f64,
    barons: f64,
}
enum State {
    Up,
    In,
    Gone,
}
struct Timer {
    what: &'static str,
    state: State,
    at: Option<f64>,
    within: Option<f64>,
    note: Option<String>,
}
struct Objectives {
    sides: [Side; 2],
    timers: Vec<Timer>,
    buffs: Vec<(usize, &'static str, f64)>,
    inhibitors_down: Vec<(usize, &'static str, f64)>,
}
const SIDES: [&str; 2] = ["ORDER", "CHAOS"];
fn side_index(name: &[u16]) -> Option<usize> {
    SIDES.iter().position(|s| eq(name, s))
}
/// What JavaScript says reading a member of a side that is not one.
fn undefined(member: &str) -> String {
    format!("Cannot read properties of undefined (reading '{member}')")
}

fn objectives(
    events: &[Event],
    now: f64,
    side_of: &dyn Fn(&[u16]) -> Option<Vec<u16>>,
) -> Result<Objectives, String> {
    let mut sides: [Side; 2] = Default::default();
    let mut buffs = vec![];
    let mut inhibitors_down = vec![];
    let (mut last_dragon, mut soul_at, mut last_elder, mut last_baron) = (None, None, None, None);
    let mut herald_taken = false;
    let mut grubs = 0.0;
    for e in events {
        if e.time > now {
            continue;
        }
        let by: Option<Vec<u16>> = match get(&e.detail, "KillerName") {
            Some(J::Str(k)) => side_of(k),
            _ => None,
        };
        // `sides[by]` for a team that is neither side reads undefined.
        let side = |member: &str| -> Result<Option<usize>, String> {
            match &by {
                None => Ok(None),
                Some(b) => side_index(b).map(Some).ok_or_else(|| undefined(member)),
            }
        };
        match u(&e.name).as_str() {
            "TurretKilled" | "InhibKilled" => {
                let target = match get(&e.detail, "TurretKilled") {
                    None | Some(J::Null) => get(&e.detail, "InhibKilled"),
                    t => t,
                };
                let Some(J::Str(t)) = target else { continue };
                let Some((whose, lane, which)) = turret(&u(t), true) else {
                    continue;
                };
                let i = usize::from(whose == "CHAOS");
                if eq(&e.name, "TurretKilled") {
                    sides[1 - i].towers += 1.0;
                    sides[i].towers_lost.push(format!("{lane} {which}"));
                } else {
                    sides[1 - i].inhibitors += 1.0;
                    let back = e.time + INHIB_RESPAWN - now;
                    if back > 0.0 {
                        inhibitors_down.push((i, lane, back));
                    }
                }
            }
            "DragonKill" => {
                let kind = match get(&e.detail, "DragonType") {
                    Some(J::Str(t)) => u(t),
                    _ => "?".into(),
                };
                if kind == "Elder" {
                    last_elder = Some(e.time);
                    if let Some(i) = side("elders")? {
                        sides[i].elders += 1.0;
                        let left = e.time + ELDER_BUFF - now;
                        if left > 0.0 {
                            buffs.push((i, "Elder", left));
                        }
                    }
                    continue;
                }
                last_dragon = Some(e.time);
                let Some(i) = side("dragons")? else { continue };
                sides[i].dragons.push(kind.clone());
                if sides[i].dragons.len() == SOUL_AT {
                    sides[i].soul = Some(kind);
                    soul_at = Some(e.time);
                }
            }
            "HordeKill" => {
                grubs += 1.0;
                if let Some(i) = side("grubs")? {
                    sides[i].grubs += 1.0;
                }
            }
            "HeraldKill" => {
                herald_taken = true;
                if let Some(i) = side("heralds")? {
                    sides[i].heralds += 1.0;
                }
            }
            "BaronKill" => {
                last_baron = Some(e.time);
                let Some(i) = side("barons")? else { continue };
                sides[i].barons += 1.0;
                let left = e.time + BARON_BUFF - now;
                if left > 0.0 {
                    buffs.push((i, "Baron", left));
                }
            }
            _ => {}
        }
    }
    let due = |what: &'static str, at: f64, note: Option<String>| Timer {
        what,
        state: if at <= now { State::Up } else { State::In },
        at: Some(at),
        within: (at > now).then(|| round(at - now)),
        note: note.filter(|n| !n.is_empty()),
    };
    let gone = |what: &'static str, note: &str| Timer {
        what,
        state: State::Gone,
        at: None,
        within: None,
        note: Some(note.into()),
    };
    let mut timers = vec![];
    match soul_at {
        None => {
            let at = last_dragon.map_or(DRAGON_FIRST, |t| t + DRAGON_RESPAWN);
            let lead = (0..2).find(|i| sides[*i].dragons.len() == SOUL_AT - 1);
            timers.push(due(
                "Dragon",
                at,
                lead.map(|i| format!("soul point for {}", SIDES[i])),
            ));
        }
        Some(soul) => {
            let at = last_elder.map_or(soul + ELDER_AFTER_SOUL, |t| t + ELDER_RESPAWN);
            timers.push(due("Elder Dragon", at, None));
        }
    }
    if grubs >= GRUBS_COUNT {
        timers.push(gone("Voidgrubs", "all three taken"));
    } else if now >= GRUBS_GONE {
        timers.push(gone("Voidgrubs", "left the pit"));
    } else {
        timers.push(due(
            "Voidgrubs",
            GRUBS_SPAWN,
            (grubs > 0.0).then(|| format!("{} left", reports::number(GRUBS_COUNT - grubs))),
        ));
    }
    if herald_taken {
        timers.push(gone("Rift Herald", "taken"));
    } else if now >= HERALD_GONE {
        timers.push(gone("Rift Herald", "left for Baron"));
    } else {
        timers.push(due("Rift Herald", HERALD_SPAWN, None));
    }
    timers.push(due(
        "Baron",
        last_baron.map_or(BARON_SPAWN, |t| t + BARON_RESPAWN),
        None,
    ));
    Ok(Objectives {
        sides,
        timers,
        buffs,
        inhibitors_down,
    })
}

// ── brief ───────────────────────────────────────────────────────────────────

struct TeamSum {
    side: Vec<u16>,
    kills: f64,
    item_value: f64,
    levels: f64,
    alive: f64,
    index: usize,
}

fn score(p: &Player) -> f64 {
    p.item_gold + p.level.unwrap_or(0.0) * 300.0 + p.kills * 150.0 - p.deaths * 100.0
}

/// `brief(input)`: the game, `since` already checked against its clock.
pub(super) fn brief(
    live: &Live,
    raw: &J,
    m: Option<&Machine>,
    cat: Option<&Catalogue>,
    changes: &[Change],
    since: Option<f64>,
    window: Option<f64>,
) -> Result<Vec<(Vec<u16>, J)>, String> {
    let now = live.game_time;
    let players: Vec<&Player> = live.players().collect();
    let me = live.me();
    let mine: Vec<u16> = live
        .me_team
        .clone()
        .unwrap_or_else(|| "ORDER".encode_utf16().collect());
    let theirs: Vec<u16> = if eq(&mine, "ORDER") {
        "CHAOS".encode_utf16().collect()
    } else {
        "ORDER".encode_utf16().collect()
    };
    let allies: Vec<&Player> = live
        .team(&mine)
        .map_or(vec![], |t| t.players.iter().collect());
    let enemies: Vec<&Player> = live
        .team(&theirs)
        .map_or(vec![], |t| t.players.iter().collect());
    // `new Map(players.map((p) => [short(p.riotId), p]))`: the last wins.
    let by_name = |name: &[u16]| {
        players
            .iter()
            .rev()
            .find(|p| short(&p.riot_id) == short(name))
            .copied()
    };
    let champ = |name: &[u16]| -> String {
        match by_name(name) {
            None => {
                if name.starts_with(&"Turret".encode_utf16().collect::<Vec<_>>()) {
                    "a tower".into()
                } else {
                    u(name)
                }
            }
            Some(p) if Some(&p.riot_id) == live.me_riot.as_ref() => {
                format!("{} (you)", u(&p.champion))
            }
            Some(p) => u(&p.champion),
        }
    };
    let side_of = |name: &[u16]| by_name(name).map(|p| p.team.clone());
    let obj_ = objectives(&live.events, now, &side_of)?;
    let team_sum = |side: &[u16], list: &[&Player]| -> Result<TeamSum, String> {
        let index = side_index(side).ok_or_else(|| undefined("towers"))?;
        let t = live.team(side);
        Ok(TeamSum {
            side: side.to_vec(),
            kills: t.map_or(0.0, |t| t.kills),
            item_value: t.map_or(0.0, |t| t.item_gold),
            levels: list.iter().map(|p| p.level.unwrap_or(0.0)).sum(),
            alive: list.iter().filter(|p| !p.is_dead).count() as f64,
            index,
        })
    };
    let us = team_sum(&mine, &allies)?;
    let them = team_sum(&theirs, &enemies)?;
    let team_json = |t: &TeamSum| {
        let o = &obj_.sides[t.index];
        some(vec![
            ("side", Some(J::Str(t.side.clone()))),
            ("kills", Some(J::Num(t.kills))),
            ("itemValue", Some(J::Num(t.item_value))),
            ("levels", Some(J::Num(t.levels))),
            ("alive", Some(J::Num(t.alive))),
            ("towers", Some(J::Num(o.towers))),
            ("inhibitors", Some(J::Num(o.inhibitors))),
            (
                "dragons",
                Some(J::Arr(o.dragons.iter().map(|d| s(d)).collect())),
            ),
            ("soul", o.soul.as_deref().map(s)),
            ("grubs", Some(J::Num(o.grubs))),
            ("heralds", Some(J::Num(o.heralds))),
            ("barons", Some(J::Num(o.barons))),
            (
                "towersLost",
                (!o.towers_lost.is_empty())
                    .then(|| J::Arr(o.towers_lost.iter().map(|d| s(d)).collect())),
            ),
        ])
    };
    // The enemy who matters most: a stable sort, the highest score first.
    let mut ranked = enemies.clone();
    ranked.sort_by(|a, b| (score(b) - score(a)).total_cmp(&0.0));
    let threat = ranked.first().copied();
    let opponent = me.and_then(|me| {
        let pos = me.position.as_ref()?;
        enemies
            .iter()
            .find(|p| p.position.as_ref() == Some(pos))
            .copied()
    });

    let ap = match get(raw, "activePlayer") {
        None | Some(J::Null) => J::Obj(vec![]),
        Some(ap) => ap.clone(),
    };
    let mut abilities = vec![];
    if let Some(J::Obj(a)) = get(&ap, "abilities") {
        for (k, v) in a {
            if let Some(J::Num(level)) = get(v, "abilityLevel") {
                abilities.push((k.clone(), J::Num(*level)));
            }
        }
    }
    let st = &live.stats;
    // `v === undefined ? null : Math.round(v)`.
    let r = |k: &str| -> J {
        match get(st, k) {
            None => J::Null,
            Some(J::Null) => J::Num(0.0),
            Some(J::Num(v)) => J::Num(round(*v)),
            Some(_) => J::Num(f64::NAN),
        }
    };
    let rs = |k: &str| match r(k) {
        J::Num(n) => reports::number(n),
        _ => "null".into(),
    };

    let from = since.unwrap_or_else(|| (now - window.unwrap_or(30.0)).max(0.0));
    let mut lines: Vec<(f64, String)> = live
        .events
        .iter()
        .filter(|e| e.time > from)
        .filter_map(|e| event_line(e, &champ).map(|t| (e.time, t)))
        .collect();
    lines.extend(
        changes
            .iter()
            .filter(|c| c.t > from)
            .map(|c| (c.t, c.text.clone())),
    );
    lines.sort_by(|a, b| (a.0 - b.0).total_cmp(&0.0));

    let minutes = (now / 60.0).max(1.0 / 60.0);
    let mut out: Vec<(&str, Option<J>)> = vec![
        (
            "game",
            Some(obj(vec![
                ("mode", live.mode.clone()),
                ("clock", s(&clock(now))),
                ("side", J::Str(mine.clone())),
                ("rules", s(&format!("season {SEASON}"))),
            ])),
        ),
        ("cursor", Some(J::Num(now.floor()))),
        (
            "alerts",
            Some(J::Arr(
                alerts(
                    now,
                    &obj_,
                    us.index,
                    me,
                    live.gold,
                    &us,
                    &them,
                    !enemies.is_empty(),
                )
                .into_iter()
                .map(|a| s(&a))
                .collect(),
            )),
        ),
    ];
    let you = me.map(|me| -> Result<J, String> {
        let mut f = row(me, m, cat);
        f.push((
            "gold",
            Some(live.gold.map_or(J::Null, |g| J::Num(g.floor()))),
        ));
        f.push((
            "csPerMin",
            Some(J::Num(
                to_fixed(me.cs / minutes, 1).parse().unwrap_or(f64::NAN),
            )),
        ));
        f.push(("wardScore", Some(J::Num(round(me.ward_score)))));
        f.push((
            "health",
            Some(s(&format!("{}/{}", rs("currentHealth"), rs("maxHealth")))),
        ));
        let truthy = match get(st, "resourceMax") {
            Some(J::Num(n)) => *n != 0.0 && !n.is_nan(),
            Some(J::Str(t)) => !t.is_empty(),
            Some(J::Bool(b)) => *b,
            Some(J::Arr(_) | J::Obj(_)) => true,
            _ => false,
        };
        f.push((
            "resource",
            truthy.then(|| s(&format!("{}/{}", rs("resourceValue"), rs("resourceMax")))),
        ));
        f.push(("abilities", Some(J::Obj(abilities.clone()))));
        f.push(("keystone", Some(me.keystone.clone())));
        f.push((
            "stats",
            Some(obj(vec![
                ("attackDamage", r("attackDamage")),
                ("abilityPower", r("abilityPower")),
                ("armor", r("armor")),
                ("magicResist", r("magicResist")),
                (
                    "attackSpeed",
                    match get(st, "attackSpeed") {
                        None => J::Null,
                        Some(J::Num(v)) => J::Num(to_fixed(*v, 2).parse().unwrap_or(f64::NAN)),
                        Some(J::Null) => return Err(TO_FIXED_OF_NULL.into()),
                        Some(_) => return Err("st.attackSpeed.toFixed is not a function".into()),
                    },
                ),
                ("moveSpeed", r("moveSpeed")),
                ("abilityHaste", r("abilityHaste")),
            ])),
        ));
        Ok(some(f))
    });
    let you = you.transpose()?;
    out.push(("you", Some(you.unwrap_or(J::Null))));
    if let (Some(opp), Some(me)) = (opponent, me) {
        out.push((
            "lane",
            Some(obj(vec![
                ("against", J::Str(opp.champion.clone())),
                (
                    "level",
                    s(&signed(me.level.unwrap_or(0.0) - opp.level.unwrap_or(0.0))),
                ),
                ("cs", s(&signed(me.cs - opp.cs))),
                ("itemValue", s(&signed(me.item_gold - opp.item_gold))),
            ])),
        ));
    }
    let ours = &obj_.sides[us.index];
    let their = &obj_.sides[them.index];
    out.push((
        "score",
        Some(obj(vec![
            ("yours", team_json(&us)),
            ("theirs", team_json(&them)),
            (
                "lead",
                obj(vec![
                    ("itemValue", s(&signed(us.item_value - them.item_value))),
                    ("kills", s(&signed(us.kills - them.kills))),
                    ("towers", s(&signed(ours.towers - their.towers))),
                    ("levels", s(&signed(us.levels - them.levels))),
                ]),
            ),
        ])),
    ));
    if let Some(t) = threat {
        let average = if enemies.is_empty() {
            0.0
        } else {
            enemies.iter().map(|p| p.item_gold).sum::<f64>() / enemies.len() as f64
        };
        out.push((
            "threat",
            Some(obj(vec![
                ("champion", J::Str(t.champion.clone())),
                (
                    "why",
                    s(&format!(
                        "{}/{}/{}, level {}, {} in items ({} on their average)",
                        reports::number(t.kills),
                        reports::number(t.deaths),
                        reports::number(t.assists),
                        t.level.map_or("null".into(), reports::number),
                        reports::number(t.item_gold),
                        signed(t.item_gold - average)
                    )),
                ),
            ])),
        ));
    }
    out.push((
        "allies",
        Some(J::Arr(
            allies
                .iter()
                .filter(|p| !me.is_some_and(|me| std::ptr::eq(**p, me)))
                .map(|p| some(row(p, m, cat)))
                .collect(),
        )),
    ));
    out.push((
        "enemies",
        Some(J::Arr(
            enemies.iter().map(|p| some(row(p, m, cat))).collect(),
        )),
    ));
    let mine_index = us.index;
    let team_word = |i: usize| s(if i == mine_index { "yours" } else { "theirs" });
    let timers = obj_
        .timers
        .iter()
        .map(|t| {
            let mut f: Vec<(&str, Option<J>)> = vec![("what", Some(s(t.what)))];
            match t.state {
                State::In => {
                    f.push(("at", Some(s(&clock(t.at.unwrap_or(0.0))))));
                    f.push(("in", Some(t.within.map_or(J::Null, J::Num))));
                }
                State::Up => f.push(("up", Some(J::Bool(true)))),
                State::Gone => f.push(("gone", Some(J::Bool(true)))),
            }
            f.push(("note", t.note.as_deref().map(s)));
            some(f)
        })
        .collect();
    out.push((
        "objectives",
        Some(some(vec![
            ("timers", Some(J::Arr(timers))),
            (
                "buffs",
                (!obj_.buffs.is_empty()).then(|| {
                    J::Arr(
                        obj_.buffs
                            .iter()
                            .map(|(i, what, left)| {
                                obj(vec![
                                    ("team", team_word(*i)),
                                    ("what", s(what)),
                                    ("left", J::Num(round(*left))),
                                ])
                            })
                            .collect(),
                    )
                }),
            ),
            (
                "inhibitorsDown",
                (!obj_.inhibitors_down.is_empty()).then(|| {
                    J::Arr(
                        obj_.inhibitors_down
                            .iter()
                            .map(|(i, lane, back)| {
                                obj(vec![
                                    ("team", team_word(*i)),
                                    ("lane", s(lane)),
                                    ("backIn", J::Num(round(*back))),
                                ])
                            })
                            .collect(),
                    )
                }),
            ),
        ])),
    ));
    out.push((
        "happened",
        Some(obj(vec![
            ("since", s(&clock(from))),
            (
                "events",
                J::Arr(
                    lines
                        .iter()
                        .map(|(t, text)| s(&format!("{} {text}", clock(*t))))
                        .collect(),
                ),
            ),
        ])),
    ));
    let J::Obj(fields) = some(out) else {
        unreachable!()
    };
    Ok(fields)
}

#[allow(clippy::too_many_arguments)]
fn alerts(
    now: f64,
    o: &Objectives,
    mine: usize,
    me: Option<&Player>,
    gold: Option<f64>,
    us: &TeamSum,
    them: &TeamSum,
    opposed: bool,
) -> Vec<String> {
    let mut out = vec![];
    for t in &o.timers {
        let note = t
            .note
            .as_deref()
            .map_or(String::new(), |n| format!(" ({n})"));
        if let (State::In, Some(within)) = (&t.state, t.within) {
            if within <= 75.0 {
                out.push(format!(
                    "{} spawns in {}s{note}",
                    t.what,
                    reports::number(within)
                ));
            }
        }
        if let (State::Up, Some(at)) = (&t.state, t.at) {
            if now - at < 45.0 {
                out.push(format!("{} just spawned", t.what));
            }
        }
    }
    for (side, what, left) in &o.buffs {
        out.push(format!(
            "{} {what} for {}s more",
            if *side == mine {
                "Your team has"
            } else {
                "The enemy has"
            },
            reports::number(round(*left))
        ));
    }
    if let Some(me) = me.filter(|me| me.is_dead) {
        out.push(format!(
            "You are dead for {}s",
            reports::number(me.respawn.unwrap_or(0.0).ceil())
        ));
    }
    if opposed && them.alive < us.alive && them.alive <= 3.0 {
        out.push(format!(
            "Numbers: {} of yours alive against {}",
            reports::number(us.alive),
            reports::number(them.alive)
        ));
    }
    if opposed && us.alive < them.alive && us.alive <= 3.0 {
        out.push(format!(
            "Outnumbered: {} of yours alive against {}",
            reports::number(us.alive),
            reports::number(them.alive)
        ));
    }
    if let Some(g) = gold.filter(|g| *g >= 1300.0) {
        out.push(format!(
            "You hold {} gold unspent",
            reports::number(g.floor())
        ));
    }
    out
}
