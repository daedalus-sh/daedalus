//! The League tools (`host/mcp/league.ts` over `core/league/assist.ts` and
//! `lib/league/form.ts`): the same answers, from the operations the League
//! tab reads here (`league.history`, `league.match`) and the machine
//! frames/league/mcp.rs picks.
use super::super::frames::league_mcp::{self, Machine};
use super::super::machines::s16;
use super::super::operations::{Context, OpError};
use super::super::reports::{self, J};
use super::tools::{compact, value, Run};
use super::{get, Outcome};

/// An object's fields in insertion order, keys as UTF-16.
type Fields = Vec<(Vec<u16>, J)>;

mod live;
mod shop;

fn s(text: &str) -> J {
    J::Str(text.encode_utf16().collect())
}
fn obj(fields: Vec<(&str, J)>) -> J {
    J::Obj(
        fields
            .into_iter()
            .map(|(k, v)| (k.encode_utf16().collect(), v))
            .collect(),
    )
}
/// An object whose members may be `undefined`: those are left out, as
/// `JSON.stringify` leaves them.
fn some(fields: Vec<(&str, Option<J>)>) -> J {
    J::Obj(
        fields
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| (k.encode_utf16().collect(), v)))
            .collect(),
    )
}
/// `a ?? b`: `a` unless it is null or missing.
fn coalesce<'a>(a: Option<&'a J>, b: Option<&'a J>) -> Option<&'a J> {
    match a {
        None | Some(J::Null) => b,
        a => a,
    }
}
/// `x ?? 0` over a typed number.
fn num0(v: Option<&J>) -> f64 {
    match v {
        Some(J::Num(n)) => *n,
        _ => 0.0,
    }
}
/// `Math.round`.
fn round(x: f64) -> f64 {
    (x + 0.5).floor()
}
/// `String(v)`.
fn string(v: Option<&J>) -> String {
    match v {
        None => "undefined".into(),
        Some(J::Null) => "null".into(),
        Some(J::Bool(b)) => b.to_string(),
        Some(J::Num(n)) => reports::number(*n),
        Some(J::Str(t)) => String::from_utf16_lossy(t),
        Some(J::Arr(items)) => items
            .iter()
            .map(|i| match i {
                J::Null => String::new(),
                i => string(Some(i)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(J::Obj(_)) => "[object Object]".into(),
    }
}
/// `d === null ? null : Math.round(d / 60)`: NaN, and so null, for
/// anything but a number.
fn minutes(d: Option<&J>) -> J {
    match d {
        Some(J::Num(x)) => J::Num(round(x / 60.0)),
        _ => J::Null,
    }
}

/// `Number.prototype.toFixed(digits)`: the decimal closest to `x`, the
/// larger on a tie, from `x`'s exact expansion.
pub(super) fn to_fixed(x: f64, digits: usize) -> String {
    if !x.is_finite() || x.abs() >= 1e21 {
        return reports::number(x);
    }
    let negative = x < 0.0;
    // A double's expansion ends within 1074 places: this is exact.
    let exact = format!("{:.1100}", x.abs());
    let (whole, frac) = exact.split_once('.').unwrap_or((&exact, ""));
    let mut out: Vec<u8> = whole.bytes().chain(frac.bytes().take(digits)).collect();
    if frac.as_bytes().get(digits).is_some_and(|d| *d >= b'5') {
        let mut i = out.len();
        loop {
            if i == 0 {
                out.insert(0, b'1');
                break;
            }
            i -= 1;
            if out[i] == b'9' {
                out[i] = b'0';
            } else {
                out[i] += 1;
                break;
            }
        }
    }
    let split = out.len() - digits;
    let mut text = String::from_utf8_lossy(&out[..split]).into_owned();
    if digits > 0 {
        text.push('.');
        text.push_str(&String::from_utf8_lossy(&out[split..]));
    }
    if negative {
        text.insert(0, '-');
    }
    text
}

/// `kda(k, d, a)`: (K + A) / D, "Perfect" with no deaths.
fn kda(k: Option<f64>, d: Option<f64>, a: Option<f64>) -> String {
    match (k, d, a) {
        (Some(_), Some(0.0), Some(_)) => "Perfect".into(),
        (Some(k), Some(d), Some(a)) => to_fixed((k + a) / d, 2),
        _ => "—".into(),
    }
}

/// `finished(games)`: those with a result.
fn finished(games: &[J]) -> Vec<&J> {
    games
        .iter()
        .filter(|g| {
            let r = get(g, "summary").and_then(|s| get(s, "result"));
            r == Some(&s("win")) || r == Some(&s("loss"))
        })
        .collect()
}

struct Champion {
    key: String,
    name: J,
    games: f64,
    wins: f64,
    k: f64,
    d: f64,
    a: f64,
}
struct Form {
    games: f64,
    wins: f64,
    k: f64,
    d: f64,
    a: f64,
    cs_per_min: Option<f64>,
    champions: Vec<Champion>,
}

/// `form(games, champions)` (lib/league/form.ts).
fn form(games: &[&J], champions: usize) -> Form {
    let mut f = Form {
        games: games.len() as f64,
        wins: 0.0,
        k: 0.0,
        d: 0.0,
        a: 0.0,
        cs_per_min: None,
        champions: vec![],
    };
    let (mut cs, mut secs) = (0.0, 0.0);
    let mut by: Vec<Champion> = vec![];
    for g in games {
        let sum = get(g, "summary");
        let field = |k: &str| sum.and_then(|s| get(s, k));
        let won = field("result") == Some(&s("win"));
        if won {
            f.wins += 1.0;
        }
        let (k, d, a) = (
            num0(field("kills")),
            num0(field("deaths")),
            num0(field("assists")),
        );
        f.k += k;
        f.d += d;
        f.a += a;
        cs += num0(field("cs"));
        secs += num0(field("durationSecs"));
        let key = string(coalesce(
            coalesce(field("championId"), field("champion")),
            Some(&s("?")),
        ));
        let i = match by.iter().position(|c| c.key == key) {
            Some(i) => i,
            None => {
                by.push(Champion {
                    key,
                    name: coalesce(field("champion"), Some(&s("—")))
                        .cloned()
                        .unwrap_or(J::Null),
                    games: 0.0,
                    wins: 0.0,
                    k: 0.0,
                    d: 0.0,
                    a: 0.0,
                });
                by.len() - 1
            }
        };
        let c = &mut by[i];
        c.games += 1.0;
        if won {
            c.wins += 1.0;
        }
        c.k += k;
        c.d += d;
        c.a += a;
    }
    f.cs_per_min = (secs != 0.0).then(|| cs / (secs / 60.0));
    by.sort_by(|x, y| {
        (y.games - x.games)
            .total_cmp(&0.0)
            .then((y.wins - x.wins).total_cmp(&0.0))
    });
    by.truncate(champions);
    f.champions = by;
    f
}

/// The form as `status()` and `history()` tell it.
fn form_of(f: &Form) -> J {
    obj(vec![
        ("games", J::Num(f.games)),
        (
            "record",
            s(&format!(
                "{}W {}L",
                reports::number(f.wins),
                reports::number(f.games - f.wins)
            )),
        ),
        ("kda", s(&kda(Some(f.k), Some(f.d), Some(f.a)))),
        (
            "csPerMin",
            f.cs_per_min.map_or(J::Null, |x| {
                J::Num(to_fixed(x, 1).parse().unwrap_or(f64::NAN))
            }),
        ),
        (
            "mostPlayed",
            J::Arr(
                f.champions
                    .iter()
                    .map(|c| {
                        obj(vec![
                            ("champion", c.name.clone()),
                            ("games", J::Num(c.games)),
                            ("wins", J::Num(c.wins)),
                            ("kda", s(&kda(Some(c.k), Some(c.d), Some(c.a)))),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

/// `league.history` (`assist.ts` `history`).
pub(super) fn history<'a>(ctx: &'a Context, args: J, _write: bool) -> Run<'a> {
    Box::pin(async move {
        let limit = match get(&args, "limit") {
            Some(J::Num(n)) => *n,
            _ => 10.0,
        };
        let read = value(ctx, "league.history", serde_json::Value::Null).await?;
        history_of(&read, limit).map(|data| compact(&data))
    })
}
fn history_of(read: &J, limit: f64) -> Result<J, OpError> {
    let Some(J::Arr(all)) = get(read, "games") else {
        return Err(OpError::Failed);
    };
    // readGames(Math.max(limit, 20)): the operation's list is the newest 50.
    let limit = if limit.is_finite() {
        limit.max(0.0) as usize
    } else {
        0
    };
    let games = finished(&all[..all.len().min(limit.max(20))]);
    let f = form(&games[..games.len().min(20)], 5);
    let rows = games
        .iter()
        .take(limit)
        .map(|g| {
            let sum = get(g, "summary");
            let field = |k: &str| sum.and_then(|s| get(s, k));
            let frames = matches!(get(g, "frames"), Some(J::Num(n)) if *n > 0.0);
            some(vec![
                ("gameId", get(g, "gameId").cloned()),
                ("when", get(g, "startedAt").cloned()),
                ("queue", coalesce(field("queue"), field("mode")).cloned()),
                ("champion", field("champion").cloned()),
                ("result", field("result").cloned()),
                (
                    "kda",
                    Some(s(&format!(
                        "{}/{}/{}",
                        string(field("kills")),
                        string(field("deaths")),
                        string(field("assists"))
                    ))),
                ),
                ("cs", field("cs").cloned()),
                ("gold", field("gold").cloned()),
                ("minutes", Some(minutes(field("durationSecs")))),
                ("secondBySecond", frames.then_some(J::Bool(true))),
            ])
        })
        .collect();
    Ok(obj(vec![("form", form_of(&f)), ("games", J::Arr(rows))]))
}

/// `league.match` (`assist.ts` `match`).
pub(super) fn game<'a>(ctx: &'a Context, args: J, _write: bool) -> Run<'a> {
    Box::pin(async move {
        let id = match get(&args, "gameId") {
            Some(J::Num(n)) => *n,
            _ => return Err(OpError::Invalid),
        };
        let detail = value(ctx, "league.match", serde_json::json!({ "gameId": id })).await?;
        let m = league_mcp::machine().await?;
        Ok(match match_of(id, &detail, m.as_ref()) {
            Ok(data) => compact(&data),
            Err(message) => Outcome::refuse(message),
        })
    })
}
fn match_of(id: f64, g: &J, m: Option<&Machine>) -> Result<J, String> {
    if *g == J::Null {
        return Err(format!(
            "No game {} is kept. league.history lists them.",
            reports::number(id)
        ));
    }
    let sum = get(g, "summary");
    let field = |k: &str| sum.and_then(|s| get(s, k));
    let mine = get(g, "final")
        .filter(|f| **f != J::Null)
        .and_then(|f| get(f, "me"))
        .and_then(|me| get(me, "team"))
        .filter(|t| **t != J::Null);
    let series: &[J] = match get(g, "series") {
        Some(J::Arr(points)) => points,
        _ => &[],
    };
    let step = (series.len() / 12).max(1);
    let lead: Vec<J> = series
        .iter()
        .enumerate()
        .filter(|(i, _)| i % step == 0)
        .map(|(_, p)| {
            let mut teams: Vec<(&Vec<u16>, &J)> = match get(p, "teams") {
                Some(J::Obj(t)) => t.iter().map(|(k, v)| (k, v)).collect(),
                _ => vec![],
            };
            // Stable: the player's team first.
            teams.sort_by_key(|(k, _)| match mine {
                Some(J::Str(t)) if t == *k => 0,
                _ => 1,
            });
            let side = |i: usize, k: &str| num0(teams.get(i).and_then(|(_, t)| get(t, k)));
            some(vec![
                ("minute", Some(J::Num(round(num0(get(p, "t")) / 60.0)))),
                (
                    "itemValueLead",
                    Some(J::Num(side(0, "itemGold") - side(1, "itemGold"))),
                ),
                (
                    "kills",
                    Some(s(&format!(
                        "{}-{}",
                        reports::number(side(0, "kills")),
                        reports::number(side(1, "kills"))
                    ))),
                ),
                ("yourCs", get(p, "me").and_then(|me| get(me, "cs")).cloned()),
            ])
        })
        .collect();
    let teams = match get(g, "board").filter(|b| **b != J::Null) {
        None => J::Null,
        Some(board) => {
            let list: &[J] = match get(board, "teams") {
                Some(J::Arr(t)) => t,
                _ => &[],
            };
            J::Arr(
                list.iter()
                    .enumerate()
                    .map(|(i, t)| {
                        let players: &[J] = match get(t, "players") {
                            Some(J::Arr(p)) => p,
                            _ => &[],
                        };
                        some(vec![
                            ("team", Some(s(if i == 0 { "yours" } else { "theirs" }))),
                            ("won", get(t, "win").cloned()),
                            ("kills", get(t, "kills").cloned()),
                            ("gold", get(t, "gold").cloned()),
                            ("towers", get(t, "towers").cloned()),
                            ("dragons", get(t, "dragons").cloned()),
                            ("barons", get(t, "barons").cloned()),
                            (
                                "players",
                                Some(J::Arr(players.iter().map(|p| player(p, m)).collect())),
                            ),
                        ])
                    })
                    .collect(),
            )
        }
    };
    let mut out = vec![
        ("gameId", get(g, "gameId").cloned()),
        ("when", get(g, "startedAt").cloned()),
        ("queue", coalesce(field("queue"), field("mode")).cloned()),
        ("result", field("result").cloned()),
        ("minutes", Some(minutes(field("durationSecs")))),
        ("teams", Some(teams)),
    ];
    if lead.len() > 1 {
        out.push(("howItWent", Some(J::Arr(lead))));
    }
    Ok(some(out))
}
fn player(p: &J, m: Option<&Machine>) -> J {
    let you = matches!(get(p, "me"), Some(J::Bool(true)));
    let champion = match get(p, "championId") {
        Some(J::Null) => J::Null,
        id => {
            let named = match id {
                Some(J::Num(n)) => m.and_then(|m| m.name(*n)),
                _ => None,
            };
            match named {
                Some(name) => J::Str(name.to_vec()),
                None => s(&format!("#{}", string(id))),
            }
        }
    };
    some(vec![
        ("you", you.then_some(J::Bool(true))),
        ("champion", Some(champion)),
        ("level", get(p, "level").cloned()),
        (
            "kda",
            Some(s(&format!(
                "{}/{}/{}",
                string(get(p, "kills")),
                string(get(p, "deaths")),
                string(get(p, "assists"))
            ))),
        ),
        ("cs", get(p, "cs").cloned()),
        ("gold", get(p, "gold").cloned()),
        ("damage", get(p, "damage").cloned()),
        ("vision", get(p, "vision").cloned()),
    ])
}

// ── between games: status() and draft() ─────────────────────────────────────

const MASTERY: &str = "/lol-champion-mastery/v1/local-player/champion-mastery";

/// `PHASE`: the client's phase in words.
fn phase_words(phase: &[u16]) -> Option<&'static str> {
    let p = String::from_utf16_lossy(phase);
    Some(match p.as_str() {
        "None" => "in the client",
        "Lobby" => "in a lobby",
        "Matchmaking" => "in queue",
        "ReadyCheck" => "match found",
        "ChampSelect" => "champion select",
        "GameStart" => "loading into the game",
        "InProgress" => "in game",
        "Reconnect" => "reconnecting",
        "WaitingForStats" => "game over, waiting for stats",
        "PreEndOfGame" | "EndOfGame" => "game over",
        _ => return None,
    })
}

/// `NOT_SEEN`.
pub(super) fn not_seen() -> J {
    obj(vec![
        ("state", s("no machine has reported League of Legends yet")),
        (
            "hint",
            s("The Daedalus agent reads the client once it is open on a machine."),
        ),
    ])
}

/// The frames/league helpers' reads, over a `J`.
fn fo(v: &J) -> &J {
    match v {
        J::Obj(_) => v,
        _ => &J::Null,
    }
}
fn fn_(v: Option<&J>) -> Option<f64> {
    match v {
        Some(J::Num(x)) if x.is_finite() => Some(*x),
        _ => None,
    }
}
fn fs(v: Option<&J>) -> Option<&[u16]> {
    match v {
        Some(J::Str(t)) if !t.is_empty() => Some(t),
        _ => None,
    }
}
fn fa(v: Option<&J>) -> &[J] {
    match v {
        Some(J::Arr(items)) => items,
        _ => &[],
    }
}
fn num_or_null(x: Option<f64>) -> J {
    x.map_or(J::Null, J::Num)
}
fn str_or_null(t: Option<&[u16]>) -> J {
    t.map_or(J::Null, |t| J::Str(t.to_vec()))
}
/// `queueName(id)`.
fn queue_name(id: Option<f64>) -> J {
    let Some(id) = id.filter(|id| *id > 0.0) else {
        return J::Null;
    };
    let known = [
        (400.0, "Normal Draft"),
        (420.0, "Ranked Solo/Duo"),
        (430.0, "Normal Blind"),
        (440.0, "Ranked Flex"),
        (450.0, "ARAM"),
        (480.0, "Swiftplay"),
        (490.0, "Quickplay"),
        (700.0, "Clash"),
        (830.0, "Co-op vs AI (Intro)"),
        (840.0, "Co-op vs AI (Beginner)"),
        (850.0, "Co-op vs AI (Intermediate)"),
        (900.0, "ARURF"),
        (1700.0, "Arena"),
        (1900.0, "URF"),
    ];
    match known.iter().find(|(k, _)| *k == id) {
        Some((_, name)) => s(name),
        None => s(&format!("Queue {}", reports::number(id))),
    }
}
/// `rankedQueues(ranked)` (lib/league/board.ts), as `status()` tells them.
fn ranked(body: &J) -> J {
    let mut out = vec![];
    for q in fa(get(fo(body), "queues")) {
        let q = fo(q);
        let kind = fs(get(q, "queueType")).map(String::from_utf16_lossy);
        let name = match kind.as_deref() {
            Some("RANKED_SOLO_5x5") => "Solo/Duo",
            Some("RANKED_FLEX_SR") => "Flex",
            Some("RANKED_TFT") => "TFT",
            Some("RANKED_TFT_DOUBLE_UP") => "TFT Double Up",
            Some("RANKED_TFT_TURBO") => "TFT Hyper Roll",
            _ => continue,
        };
        let wins = fn_(get(q, "wins")).unwrap_or(0.0);
        let losses = fn_(get(q, "losses")).unwrap_or(0.0);
        let tier = fs(get(q, "tier"));
        let placed = tier.is_some_and(|t| t != s16("NONE").as_slice());
        let core = matches!(kind.as_deref(), Some("RANKED_SOLO_5x5" | "RANKED_FLEX_SR"));
        if !core && !placed && wins + losses == 0.0 {
            continue;
        }
        let division = fs(get(q, "division"))
            .filter(|d| placed && *d != s16("NA").as_slice())
            .map(String::from_utf16_lossy);
        let lp = fn_(get(q, "leaguePoints")).unwrap_or(0.0);
        let rank = match tier.filter(|_| placed) {
            None => "unranked".to_owned(),
            Some(tier) => format!(
                "{} {} {} LP",
                String::from_utf16_lossy(tier),
                division.unwrap_or_default(),
                reports::number(lp)
            )
            .trim_matches(super::super::machines::js_space)
            .to_owned(),
        };
        out.push(obj(vec![
            ("queue", s(name)),
            ("rank", s(&rank)),
            ("wins", J::Num(wins)),
            ("losses", J::Num(losses)),
        ]));
    }
    J::Arr(out)
}
fn phase_key(name: &str) -> &'static str {
    match name {
        "summoner" => "/lol-summoner/v1/current-summoner",
        "region" => "/riotclient/region-locale",
        "ranked" => "/lol-ranked/v1/current-ranked-stats",
        "lobby" => "/lol-lobby/v2/lobby",
        "search" => "/lol-matchmaking/v1/search",
        "champSelect" => "/lol-champ-select/v1/session",
        _ => "",
    }
}
fn is(phase: Option<&[u16]>, want: &str) -> bool {
    phase.is_some_and(|p| p == s16(want).as_slice())
}

/// `status()`: where things stand. `games` is `readGames` newest first.
fn status(m: &Machine, games: &[J], now: f64) -> J {
    let lcu = |name: &str| fo(m.body("lcu", phase_key(name)));
    let sum = lcu("summoner");
    let lobby = lcu("lobby");
    let search = lcu("search");
    let list = finished(&games[..games.len().min(50)]);
    let f = form(&list[..list.len().min(20)], 5);
    let phase = m.phase.as_deref();
    let queueing = is(phase, "Lobby") || is(phase, "Matchmaking") || is(phase, "ReadyCheck");
    let state = if m.running {
        match phase {
            Some(p) => phase_words(p).map_or_else(|| J::Str(p.to_vec()), s),
            None => s("running"),
        }
    } else {
        s("the client is closed")
    };
    let mut out = vec![
        ("state", state),
        ("patch", m.patch.as_deref().map_or(J::Null, s)),
        (
            "account",
            obj(vec![
                (
                    "riotId",
                    s(&format!(
                        "{}#{}",
                        fs(get(sum, "gameName")).map_or("?".into(), String::from_utf16_lossy),
                        fs(get(sum, "tagLine")).map_or(String::new(), String::from_utf16_lossy)
                    )),
                ),
                ("level", num_or_null(fn_(get(sum, "summonerLevel")))),
                ("region", str_or_null(fs(get(lcu("region"), "region")))),
                ("ranked", ranked(lcu("ranked"))),
            ]),
        ),
    ];
    if queueing {
        out.push((
            "queue",
            obj(vec![
                (
                    "name",
                    queue_name(fn_(get(
                        fo(get(lobby, "gameConfig").unwrap_or(&J::Null)),
                        "queueId",
                    ))),
                ),
                ("waitedSecs", num_or_null(fn_(get(search, "timeInQueue")))),
                (
                    "usualSecs",
                    num_or_null(fn_(get(search, "estimatedQueueTime"))),
                ),
            ]),
        ));
    }
    out.push(("form", if f.games == 0.0 { J::Null } else { form_of(&f) }));
    out.push((
        "picture",
        match &m.screen {
            None => J::Null,
            Some((at, w, h)) => obj(vec![
                (
                    "ageSecs",
                    J::Num(round(
                        (now - reports::date_parse(at).unwrap_or(f64::NAN)) / 1000.0,
                    )),
                ),
                (
                    "size",
                    s(&format!("{}x{}", reports::number(*w), reports::number(*h))),
                ),
            ]),
        },
    ));
    obj(out)
}

/// `draft()`: champion select. `games` is `readGames(200)`.
fn draft(m: &Machine, games: &[J], now: f64) -> J {
    let b = fo(m.body("lcu", phase_key("champSelect")));
    if !is(m.phase.as_deref(), "ChampSelect") || fa(get(b, "myTeam")).is_empty() {
        return obj(vec![
            (
                "state",
                s(m.phase
                    .as_deref()
                    .and_then(phase_words)
                    .unwrap_or("the client is closed")),
            ),
            ("hint", s("Not in champion select.")),
        ]);
    }
    let me = fn_(get(b, "localPlayerCellId"));
    let name = |id: Option<&J>| -> Option<Vec<u16>> {
        let x = fn_(id).filter(|x| *x > 0.0)?;
        Some(match m.name(x) {
            Some(n) => n.to_vec(),
            None => s16(&format!("#{}", reports::number(x))),
        })
    };
    let kinds = |champion: &[u16]| match m.kinds(champion) {
        None => J::Null,
        Some(k) => s(&k
            .iter()
            .map(|r| String::from_utf16_lossy(r))
            .collect::<Vec<_>>()
            .join("/")),
    };
    let seat = |x: &J| {
        let p = fo(x);
        let picked = name(get(p, "championId"));
        let hover = name(get(p, "championPickIntent"));
        let champion = picked.clone().or_else(|| hover.clone());
        let mut f = vec![];
        if fn_(get(p, "cellId")) == me {
            f.push(("you", J::Bool(true)));
        }
        f.push(("role", str_or_null(fs(get(p, "assignedPosition")))));
        f.push(("champion", champion.clone().map_or(J::Null, J::Str)));
        if let Some(c) = &champion {
            f.push(("type", kinds(c)));
        }
        if picked.is_none() && hover.is_some() {
            f.push(("hovering", J::Bool(true)));
        }
        obj(f)
    };
    let turns: Vec<&J> = fa(get(b, "actions"))
        .iter()
        .flat_map(|round| fa(Some(round)).iter().map(fo))
        .filter(|x| get(x, "isInProgress") == Some(&J::Bool(true)))
        .collect();
    let timer = fo(get(b, "timer").unwrap_or(&J::Null));
    let bans = fo(get(b, "bans").unwrap_or(&J::Null));
    let list = |v: Option<&J>| {
        J::Arr(
            fa(v)
                .iter()
                .filter_map(|id| name(Some(id)))
                .map(J::Str)
                .collect(),
        )
    };
    let all = finished(games);
    let played = form(&all, 50).champions;
    let mut mastery: Vec<&J> = fa(Some(m.body("lcu", MASTERY))).iter().map(fo).collect();
    let points = |c: &J| fn_(get(c, "championPoints")).unwrap_or(0.0);
    mastery.sort_by(|x, y| (points(y) - points(x)).total_cmp(&0.0));
    let yours = mastery
        .into_iter()
        .take(15)
        .map(|c| {
            let champion = name(get(c, "championId"));
            let rec = played
                .iter()
                .find(|p| matches!((&p.name, &champion), (J::Str(n), Some(c)) if n == c));
            let last = fn_(get(c, "lastPlayTime"));
            let mut f = vec![
                ("champion", champion.clone().map_or(J::Null, J::Str)),
                ("mastery", num_or_null(fn_(get(c, "championLevel")))),
                ("points", num_or_null(fn_(get(c, "championPoints")))),
                (
                    "lastPlayedDaysAgo",
                    last.map_or(J::Null, |l| J::Num(round((now - l) / 86_400_000.0))),
                ),
            ];
            if let Some(r) = rec {
                f.push((
                    "kept",
                    s(&format!(
                        "{}W {}L, {} KDA",
                        reports::number(r.wins),
                        reports::number(r.games - r.wins),
                        kda(Some(r.k), Some(r.d), Some(r.a))
                    )),
                ));
            }
            obj(f)
        })
        .collect();
    let mine = turns.iter().find(|x| fn_(get(x, "actorCellId")) == me);
    obj(vec![
        ("phase", str_or_null(fs(get(timer, "phase")))),
        (
            "secondsLeft",
            J::Num(round(
                fn_(get(timer, "adjustedTimeLeftInPhase")).unwrap_or(0.0) / 1000.0,
            )),
        ),
        (
            "yourTurn",
            mine.map_or(J::Null, |x| str_or_null(fs(get(x, "type")))),
        ),
        (
            "yourTeam",
            J::Arr(fa(get(b, "myTeam")).iter().map(seat).collect()),
        ),
        (
            "theirTeam",
            J::Arr(fa(get(b, "theirTeam")).iter().map(seat).collect()),
        ),
        (
            "bans",
            obj(vec![
                ("yours", list(get(bans, "myTeamBans"))),
                ("theirs", list(get(bans, "theirTeamBans"))),
            ]),
        ),
        ("yourChampions", J::Arr(yours)),
    ])
}

/// `now()` away from a game: the draft in champion select, else the status.
/// `games` is `readGames(200)`, newest first.
pub(super) fn quiet(m: Option<&Machine>, games: &[J], now: f64) -> J {
    let Some(m) = m else { return not_seen() };
    if is(m.phase.as_deref(), "ChampSelect") {
        return obj(vec![
            ("state", s("champion select")),
            ("draft", draft(m, games, now)),
        ]);
    }
    status(m, games, now)
}

// ── league.now ──────────────────────────────────────────────────────────────

/// `notInGame(m)`.
fn not_in_game(m: &Machine) -> Vec<(&'static str, J)> {
    let state = if m.running {
        s(m.phase
            .as_deref()
            .and_then(phase_words)
            .unwrap_or("running"))
    } else {
        s("the client is closed")
    };
    vec![
        ("state", state),
        (
            "hint",
            s("No game is being played. league.now says what is."),
        ),
    ]
}

/// `now()` in a game: the brief with the shop's sums folded in. `cat` is the
/// catalogue in the client's language, `english` in English (prices and
/// `worthOf` read that one).
fn playing(
    m: &Machine,
    cat: Option<&league_mcp::Catalogue>,
    english: Option<&league_mcp::Catalogue>,
    since: Option<f64>,
    window: Option<f64>,
    ask: &[String],
) -> Result<J, String> {
    let raw = m.body("live", league_mcp::LIVE);
    let worth = english.map(league_mcp::Catalogue::worth);
    let summary = super::super::frames::live_summary(raw, worth.as_ref());
    let (game, sums): (Fields, Vec<(&str, J)>) = match &summary {
        None => {
            let n = not_in_game(m);
            (n.iter().map(|(k, v)| (s16(k), v.clone())).collect(), n)
        }
        Some(summary) => {
            let live = live::Live::of(summary);
            let since = since.filter(|t| *t <= live.game_time);
            let game = live::brief(&live, raw, Some(m), cat, &m.changes, since, window)?;
            (game, shop::shop(&live, Some(m), cat, english, ask))
        }
    };
    let mut out = vec![(s16("state"), s("in game"))];
    for (k, v) in game {
        match out.iter_mut().find(|(key, _)| *key == k) {
            Some(slot) => slot.1 = v,
            None => out.push((k, v)),
        }
    }
    let shop = match sums.iter().find(|(k, _)| *k == "state") {
        Some((_, state)) => obj(vec![("unavailable", state.clone())]),
        None => obj(sums
            .into_iter()
            .filter(|(k, _)| !matches!(*k, "gold" | "bag" | "note"))
            .collect()),
    };
    out.push((s16("shop"), shop));
    Ok(J::Obj(out))
}

/// `league.now` (`assist.ts` `now`).
pub(super) fn now<'a>(ctx: &'a Context, args: J, _write: bool) -> Run<'a> {
    Box::pin(async move {
        let num = |k: &str| match get(&args, k) {
            Some(J::Num(n)) => Some(*n),
            _ => None,
        };
        let ask: Vec<String> = match get(&args, "ask") {
            Some(J::Arr(items)) => items.iter().filter_map(|q| super::text(Some(q))).collect(),
            _ => vec![],
        };
        let Some(m) = league_mcp::machine().await? else {
            return Ok(compact(&not_seen()));
        };
        if m.live() {
            let feeds = ctx.feeds.as_deref();
            let patch = m.patch.as_deref();
            let english = league_mcp::catalogue(feeds, patch, "en_US").await;
            let own = if m.locale == "en_US" {
                None
            } else {
                league_mcp::catalogue(feeds, patch, &m.locale).await
            };
            let cat = if m.locale == "en_US" {
                english.as_ref()
            } else {
                own.as_ref()
            };
            let data = match playing(&m, cat, english.as_ref(), num("since"), num("window"), &ask) {
                Ok(data) => data,
                Err(message) => return Ok(Outcome::refuse(message)),
            };
            // assist.ts: a picture that cannot be cut is left out (`.catch(() => null)`).
            let shot = match super::text(get(&args, "picture")) {
                Some(view) => super::pictures::league_shot(&m, &view, None)
                    .await
                    .ok()
                    .flatten(),
                None => None,
            };
            return Ok(super::super::frames::picture::reply(&data, shot.as_ref()));
        }
        let raw = super::super::machines::league_games_up_to(200).await?;
        let read = reports::parse(raw.get()).ok_or(OpError::Failed)?;
        let Some(J::Arr(games)) = get(&read, "games") else {
            return Err(OpError::Failed);
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_millis() as f64);
        Ok(compact(&quiet(Some(&m), games, now)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use league_mcp::{latest, machine_of, pick};

    fn fixture() -> J {
        reports::parse(include_str!("league.json")).unwrap()
    }
    fn arr(v: Option<&J>) -> &[J] {
        match v {
            Some(J::Arr(a)) => a,
            _ => panic!("not an array"),
        }
    }
    fn txt(v: Option<&J>) -> String {
        match v {
            Some(J::Str(t)) => String::from_utf16_lossy(t),
            _ => panic!("not a string"),
        }
    }
    /// The fixture's machines, by name, as frames/league/mcp.rs reads them.
    fn machines(fx: &J, names: &[J]) -> Option<Machine> {
        let all = names
            .iter()
            .map(|n| {
                let m = get(get(fx, "latest").unwrap(), &txt(Some(n))).unwrap();
                let [id, frames] = arr(Some(m)) else { panic!() };
                let frames = arr(Some(frames))
                    .iter()
                    .map(|f| {
                        latest(
                            &txt(get(f, "kind")),
                            &txt(get(f, "key")),
                            &txt(get(f, "at")),
                            num0(get(f, "seq")),
                            get(f, "body").unwrap(),
                        )
                    })
                    .collect();
                machine_of(txt(Some(id)), frames).unwrap()
            })
            .collect();
        pick(all)
    }

    /// One in-game case: the scenario's frames through the tracker, its last
    /// one as the machine's live body, the catalogues the case names.
    fn in_game(fx: &J, args: &J) -> Result<J, String> {
        let scenario = txt(get(args, "scenario"));
        let locale = txt(get(args, "locale"));
        let frames = arr(get(get(fx, "gameFrames").unwrap(), &scenario));
        let node = format!("m-{scenario}");
        let mut tracks = std::collections::HashMap::new();
        for f in frames {
            league_mcp::observe(&mut tracks, &node, &reports::stringify(Some(f)));
        }
        let roster = {
            let running = get(get(fx, "latest").unwrap(), "running").unwrap();
            let [_, frames] = arr(Some(running)) else {
                panic!()
            };
            arr(Some(frames))
                .iter()
                .find(|f| txt(get(f, "kind")) == "lcu")
                .and_then(|f| get(f, "body"))
                .unwrap()
                .clone()
        };
        let at = "2026-12-18T10:00:00.000Z";
        let body = |kind: &str, key: &str, b: J| latest(kind, key, at, 1.0, &b);
        let parsed = |t: &str| reports::parse(t).unwrap();
        let mut m = machine_of(
            node.clone(),
            vec![
                body(
                    "client",
                    "",
                    parsed(r#"{"running":true,"phase":"InProgress"}"#),
                ),
                body("lcu", "/lol-champions/v1/owned-champions-minimal", roster),
                body(
                    "lcu",
                    "/riotclient/region-locale",
                    parsed(&format!(r#"{{"region":"EUW","locale":"{locale}"}}"#)),
                ),
                body(
                    "lcu",
                    "/system/v1/builds",
                    parsed(r#"{"version":"16.24.1"}"#),
                ),
                body(
                    "live",
                    "/liveclientdata/allgamedata",
                    frames.last().unwrap().clone(),
                ),
            ],
        )
        .unwrap();
        m.changes = tracks.get(&node).map_or(vec![], league_mcp::Track::log);
        let catalogue = |l: &str| {
            let rows = get(get(fx, "catalogues").unwrap(), l).unwrap();
            let v: serde_json::Value = serde_json::from_str(&format!(
                r#"{{"items":{}}}"#,
                reports::stringify(Some(rows))
            ))
            .unwrap();
            league_mcp::Catalogue::of(&v).unwrap()
        };
        let (en, own) = (catalogue("en_US"), catalogue(&locale));
        let (cat, english) = match txt(get(args, "catSet")).as_str() {
            "both" => (Some(&own), Some(&en)),
            "english" => ((locale == "en_US").then_some(&en), Some(&en)),
            _ => (None, None),
        };
        let num = |k: &str| match get(args, k) {
            Some(J::Num(n)) => Some(*n),
            _ => None,
        };
        let ask: Vec<String> = match get(args, "ask") {
            Some(J::Arr(a)) => a.iter().map(|q| txt(Some(q))).collect(),
            _ => vec![],
        };
        playing(&m, cat, english, num("since"), num("window"), &ask)
    }

    #[test]
    fn the_tools_answer_as_the_app_does() {
        let fx = fixture();
        let mut seen = 0;
        for case in arr(get(&fx, "cases")) {
            let tool = txt(get(case, "tool"));
            let args = get(case, "args").unwrap();
            let ours = match tool.as_str() {
                "league.history" => {
                    let set = txt(get(args, "set"));
                    let games = match set.as_str() {
                        "none" => J::Arr(vec![]),
                        set => get(&fx, set).unwrap().clone(),
                    };
                    let read = obj(vec![("games", games)]);
                    Ok(history_of(&read, num0(get(args, "limit"))).unwrap())
                }
                "league.match" => {
                    let id = num0(get(args, "gameId"));
                    let detail = get(get(&fx, "details").unwrap(), &reports::number(id))
                        .cloned()
                        .unwrap_or(J::Null);
                    let m = machines(&fx, arr(get(args, "machines")));
                    match_of(id, &detail, m.as_ref())
                }
                "league.now" if get(args, "scenario").is_some() => in_game(&fx, args),
                "league.now" => {
                    let set = txt(get(args, "set"));
                    let J::Arr(games) = get(&fx, &set).unwrap().clone() else {
                        panic!()
                    };
                    let m = machines(&fx, arr(get(args, "machines"))).map(|mut m| {
                        m.screen = get(get(&fx, "screens").unwrap(), &m.id).map(|s| {
                            (
                                txt(get(s, "at")),
                                num0(get(s, "width")),
                                num0(get(s, "height")),
                            )
                        });
                        m
                    });
                    Ok(quiet(m.as_ref(), &games, num0(get(&fx, "now"))))
                }
                other => panic!("{other}"),
            };
            let label = reports::stringify(Some(args));
            match (ours, get(case, "text"), get(case, "error")) {
                (Ok(data), Some(text), None) => {
                    assert_eq!(
                        reports::stringify(Some(&data)),
                        txt(Some(text)),
                        "{tool} {label}"
                    )
                }
                (Err(message), None, Some(error)) => {
                    assert_eq!(message, txt(Some(error)), "{tool} {label}")
                }
                (ours, _, _) => panic!("{tool} {label}: {}", ours.is_ok()),
            }
            seen += 1;
        }
        assert_eq!(seen, 145);
    }

    #[test]
    fn to_fixed_rounds_as_javascript_does() {
        for (x, d, want) in [
            (1.005, 2, "1.00"),
            (0.125, 2, "0.13"),
            (0.5, 0, "1"),
            (2.5, 0, "3"),
            (-0.001, 2, "-0.00"),
            (-0.0, 1, "0.0"),
            (9.995, 2, "9.99"),
            (99.96, 1, "100.0"),
            (6.75, 1, "6.8"),
            (1e21, 2, "1e+21"),
            (123.0, 0, "123"),
            (f64::NAN, 2, "NaN"),
        ] {
            assert_eq!(to_fixed(x, d), want, "{x}.toFixed({d})");
        }
    }

    #[test]
    fn kda_reads_as_the_app_reads_it() {
        assert_eq!(kda(Some(3.0), Some(0.0), Some(1.0)), "Perfect");
        assert_eq!(kda(Some(3.0), Some(2.0), Some(1.0)), "2.00");
        assert_eq!(kda(None, Some(2.0), Some(1.0)), "—");
    }
}
