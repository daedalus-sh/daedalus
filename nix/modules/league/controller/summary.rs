//! lib/league/summary.ts's `gameSummary`, `gameIdOf` and `queueName`: what
//! the game list shows of a game, filled from the bodies as they arrive.
use super::diff::js_keys;
use super::reads::live_summary;
use crate::service::web::integrations::{at, s16, J};

#[cfg(test)]
pub(super) const LIVE_KEY: &str = "/liveclientdata/allgamedata";
pub(super) const GAMEFLOW: &str = "/lol-gameflow/v1/session";
pub(super) const CHAMP_SELECT: &str = "/lol-champ-select/v1/session";
pub(super) const EOG: &str = "/lol-end-of-game/v1/eog-stats-block";
pub(super) const SUMMONER: &str = "/lol-summoner/v1/current-summoner";

/// `EMPTY_SUMMARY`'s keys, in its order.
const KEYS: [&str; 12] = [
    "champion",
    "championId",
    "mode",
    "queue",
    "result",
    "kills",
    "deaths",
    "assists",
    "cs",
    "gold",
    "durationSecs",
    "startedAt",
];

fn n(v: Option<&J>) -> Option<f64> {
    match v {
        Some(J::Num(x)) if x.is_finite() => Some(*x),
        _ => None,
    }
}
fn s(v: Option<&J>) -> Option<J> {
    match v {
        Some(J::Str(t)) if !t.is_empty() => Some(J::Str(t.clone())),
        _ => None,
    }
}
fn o(v: Option<&J>) -> Option<&J> {
    v.filter(|v| matches!(v, J::Obj(_)))
}
fn a(v: Option<&J>) -> &[J] {
    match v {
        Some(J::Arr(items)) => items,
        _ => &[],
    }
}
fn get<'a>(v: Option<&'a J>, key: &str) -> Option<&'a J> {
    match o(v) {
        Some(J::Obj(f)) => at(f, key),
        _ => None,
    }
}
fn num(x: f64) -> Option<J> {
    Some(J::Num(x))
}

/// Riot's queue ids for the queues people play.
pub(super) fn queue_name(id: Option<f64>) -> Option<J> {
    let id = id.filter(|i| *i > 0.0)?;
    let known = match id as i64 {
        _ if id.fract() != 0.0 => None,
        400 => Some("Normal Draft"),
        420 => Some("Ranked Solo/Duo"),
        430 => Some("Normal Blind"),
        440 => Some("Ranked Flex"),
        450 => Some("ARAM"),
        480 => Some("Swiftplay"),
        490 => Some("Quickplay"),
        700 => Some("Clash"),
        830 => Some("Co-op vs AI (Intro)"),
        840 => Some("Co-op vs AI (Beginner)"),
        850 => Some("Co-op vs AI (Intermediate)"),
        900 => Some("ARURF"),
        1700 => Some("Arena"),
        1900 => Some("URF"),
        _ => None,
    };
    let text = match known {
        Some(t) => t.to_owned(),
        None => format!("Queue {}", crate::service::web::integrations::number(id)),
    };
    Some(J::Str(s16(&text)))
}

/// `gameIdOf(key, body)`.
pub(super) fn game_id_of(key: &str, body: &J) -> Option<f64> {
    let positive = |v: Option<&J>| n(v).filter(|x| *x > 0.0);
    match key {
        GAMEFLOW => positive(get(get(Some(body), "gameData"), "gameId")),
        CHAMP_SELECT | EOG => positive(get(Some(body), "gameId")),
        _ => None,
    }
}

/// The sources `gameSummary` reads, each present or not.
#[derive(Default)]
pub(super) struct Sources<'a> {
    pub live: Option<&'a J>,
    pub eog: Option<&'a J>,
    pub detail: Option<&'a J>,
    pub session: Option<&'a J>,
    pub puuid: Option<&'a [u16]>,
}

/// `gameSummary(prev, src)`: `{...EMPTY_SUMMARY, ...prev}` with each
/// source's facts laid over, the most authoritative last.
pub(super) fn game_summary(prev: &J, src: Sources<'_>) -> J {
    let mut out: Vec<(Vec<u16>, J)> = KEYS.iter().map(|k| (s16(k), J::Null)).collect();
    if let J::Obj(fields) = prev {
        for (k, v) in js_keys(fields) {
            match out.iter_mut().find(|(have, _)| have == k) {
                Some(slot) => slot.1 = v.clone(),
                None => out.push((k.clone(), v.clone())),
            }
        }
    }
    let mut put = |k: &str, v: Option<J>| {
        let Some(v) = v.filter(|v| *v != J::Null) else {
            return;
        };
        let k = s16(k);
        match out.iter_mut().find(|(have, _)| *have == k) {
            Some(slot) => slot.1 = v,
            None => out.push((k, v)),
        }
    };

    if let Some(session) = src.session {
        let q = get(get(Some(session), "gameData"), "queue");
        put("mode", s(get(q, "gameMode")));
        put(
            "queue",
            queue_name(n(get(q, "id")))
                .or_else(|| s(get(q, "description")))
                .or_else(|| s(get(q, "type"))),
        );
    }

    if let Some(live) = src.live.and_then(|b| live_summary(b, None)) {
        let me_id = get(get(Some(&live), "me"), "riotId").cloned();
        let mut me = None;
        if let Some(J::Obj(teams)) = get(Some(&live), "teams") {
            'find: for (_, t) in js_keys(teams) {
                for p in a(get(Some(t), "players")) {
                    if me_id.is_some() && get(Some(p), "riotId") == me_id.as_ref() {
                        me = Some(p.clone());
                        break 'find;
                    }
                }
            }
        }
        put("mode", get(Some(&live), "mode").cloned());
        if let Some(t) = n(get(Some(&live), "gameTime")) {
            put("durationSecs", num((t + 0.5).floor()));
        }
        if let Some(me) = &me {
            for (k, from) in [
                ("champion", "champion"),
                ("kills", "kills"),
                ("deaths", "deaths"),
                ("assists", "assists"),
                ("cs", "cs"),
            ] {
                put(k, get(Some(me), from).cloned());
            }
        }
        let end = a(get(Some(&live), "events"))
            .iter()
            .find(|e| get(Some(e), "name") == Some(&J::Str(s16("GameEnd"))));
        if let Some(J::Str(r)) = s(get(get(end, "detail"), "Result")) {
            let win = r == s16("Win");
            put(
                "result",
                Some(J::Str(s16(if win { "win" } else { "loss" }))),
            );
        }
    }

    if let Some(eog) = src.eog.filter(|e| n(get(Some(e), "gameId")).is_some()) {
        let e = Some(eog);
        let lp = get(e, "localPlayer");
        let st = get(lp, "stats");
        put("champion", s(get(lp, "championName")));
        put("championId", n(get(lp, "championId")).and_then(num));
        put("mode", s(get(e, "gameMode")));
        put(
            "queue",
            s(get(get(e, "queueType"), "description")).or_else(|| s(get(e, "queueType"))),
        );
        put("durationSecs", n(get(e, "gameLength")).and_then(num));
        put("kills", n(get(st, "CHAMPIONS_KILLED")).and_then(num));
        put("deaths", n(get(st, "NUM_DEATHS")).and_then(num));
        put("assists", n(get(st, "ASSISTS")).and_then(num));
        if let Some(cs) = n(get(st, "MINIONS_KILLED")) {
            put(
                "cs",
                num(cs + n(get(st, "NEUTRAL_MINIONS_KILLED")).unwrap_or(0.0)),
            );
        }
        put("gold", n(get(st, "GOLD_EARNED")).and_then(num));
        let result = |b: bool| Some(J::Str(s16(if b { "win" } else { "loss" })));
        if let Some(J::Bool(w)) = get(lp, "isWinningTeam") {
            put("result", result(*w));
        } else {
            let mine = n(get(lp, "summonerId"));
            let team = a(get(e, "teams")).iter().find(|t| {
                a(get(Some(t), "players"))
                    .iter()
                    .any(|p| n(get(Some(p), "summonerId")) == mine)
            });
            if let Some(J::Bool(w)) = get(team, "isWinningTeam") {
                put("result", result(*w));
            }
        }
    }

    if let Some(detail) = src.detail.filter(|d| n(get(Some(d), "gameId")).is_some()) {
        let d = Some(detail);
        put("mode", s(get(d, "gameMode")));
        put("queue", queue_name(n(get(d, "queueId"))));
        put("durationSecs", n(get(d, "gameDuration")).and_then(num));
        if let Some(created) = n(get(d, "gameCreation")) {
            put("startedAt", iso(created).map(|t| J::Str(s16(&t))));
        }
        let pid = a(get(d, "participantIdentities"))
            .iter()
            .find(|pi| {
                src.puuid.is_some_and(|me| {
                    matches!(s(get(get(Some(pi), "player"), "puuid")), Some(J::Str(p)) if p == me)
                })
            })
            .and_then(|pi| n(get(Some(pi), "participantId")));
        let part = pid.and_then(|pid| {
            a(get(d, "participants"))
                .iter()
                .find(|p| n(get(Some(p), "participantId")) == Some(pid))
        });
        if let Some(part) = part {
            let st = get(Some(part), "stats");
            put("championId", n(get(Some(part), "championId")).and_then(num));
            put("kills", n(get(st, "kills")).and_then(num));
            put("deaths", n(get(st, "deaths")).and_then(num));
            put("assists", n(get(st, "assists")).and_then(num));
            if let Some(cs) = n(get(st, "totalMinionsKilled")) {
                put(
                    "cs",
                    num(cs + n(get(st, "neutralMinionsKilled")).unwrap_or(0.0)),
                );
            }
            put("gold", n(get(st, "goldEarned")).and_then(num));
            if let Some(J::Bool(w)) = get(st, "win") {
                put("result", Some(J::Str(s16(if *w { "win" } else { "loss" }))));
            }
        }
    }
    J::Obj(out)
}

/// `new Date(ms).toISOString()`; None where JavaScript throws.
pub(super) fn iso(ms: f64) -> Option<String> {
    if !ms.is_finite() || ms.abs() > 8.64e15 {
        return None;
    }
    let t = chrono::DateTime::from_timestamp_millis(ms.trunc() as i64)?;
    Some(t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
}
