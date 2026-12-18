//! What the Age of Empires MCP tools answer with in a game and for a review
//! (`app/src/lib/aoe/brief.ts` `brief` and `review`, through
//! `core/aoe/assist.ts` `now` and `match`), over this module's analysis and
//! names. Line for line: the figures, the words and the key order are the
//! app's, so the tool's text is the same byte for byte.
use super::super::super::operations::OpError;
use super::super::super::reports::number;
use super::{
    analyse, at, ends_ci, find_ci, jstr, names, put, read_copy, strict_eq, terminator, trim,
    with_reader, Fields, Names, J,
};
use crate::service::web::machines::s16;
use std::path::Path;

const AGES: [&str; 3] = ["feudal", "castle", "imperial"];
/// `AGE_TECH`, and `AGE_SECONDS` for a tree without the tech.
const AGE_TECH: [f64; 3] = [101.0, 102.0, 103.0];
const AGE_SECONDS: [f64; 3] = [130.0, 160.0, 190.0];
/// `TELLING`.
const TELLING: [&str; 10] = [
    "Stable",
    "Archery Range",
    "Siege Workshop",
    "Castle",
    "Monastery",
    "Town Center",
    "Dock",
    "Barracks",
    "Krepost",
    "Donjon",
];
const LATELY: f64 = 180_000.0;
const IDLE: f64 = 25_000.0;

/// An age's index in `AGES`, -1 for the Dark Age (`AGES.indexOf`).
type Age = i32;

fn age_word(age: Age) -> &'static str {
    match age {
        0 => "Feudal Age",
        1 => "Castle Age",
        2 => "Imperial Age",
        _ => "Dark Age",
    }
}
fn banked(age: Age) -> f64 {
    match age {
        0 => 1200.0,
        1 => 2000.0,
        2 => 3000.0,
        _ => 800.0,
    }
}

// ── JavaScript, as brief.ts reads its values ────────────────────────────────

/// `Number(v)`, for the values the analysis holds (numbers, or nothing).
fn num(v: Option<&J>) -> f64 {
    match v {
        None => f64::NAN,
        Some(J::Null) => 0.0,
        Some(J::Bool(b)) => f64::from(u8::from(*b)),
        Some(J::Num(n)) => *n,
        Some(J::Str(s)) => {
            let t = String::from_utf16_lossy(trim(s));
            if t.is_empty() {
                0.0
            } else if t
                .bytes()
                .all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b))
            {
                t.parse().unwrap_or(f64::NAN)
            } else {
                f64::NAN
            }
        }
        Some(_) => f64::NAN,
    }
}
/// `String(v)` in a template literal.
fn string(v: Option<&J>) -> String {
    super::js_string(v)
}
fn text(s: &str) -> J {
    jstr(s)
}
/// `a.b ?? null`.
fn or_null(v: Option<&J>) -> J {
    match v {
        None | Some(J::Null) => J::Null,
        Some(v) => v.clone(),
    }
}
/// A member as `{ key: v.key }` writes it: left out when undefined.
fn keep(fields: &mut Fields, key: &str, v: Option<&J>) {
    if let Some(v) = v {
        put(fields, key, v.clone());
    }
}
fn items(v: Option<&J>) -> &[J] {
    match v {
        Some(J::Arr(items)) => items,
        _ => &[],
    }
}
/// `Math.round`.
fn round(x: f64) -> f64 {
    (x + 0.5).floor()
}
/// `lib/aoe/analysis.ts` `clockText`.
fn clock_text(ms: f64) -> String {
    let s = (ms / 1000.0).floor();
    let rest = number(s % 60.0);
    format!("{}:{rest:0>2}", number((s / 60.0).floor()))
}
/// An object's entries in JavaScript's order: index keys first, ascending.
fn entries(fields: &Fields) -> Vec<&(Vec<u16>, J)> {
    use super::super::super::reports::index_key;
    let mut indices: Vec<_> = fields
        .iter()
        .filter_map(|f| index_key(&f.0).map(|n| (n, f)))
        .collect();
    indices.sort_by_key(|(n, _)| *n);
    let rest = fields.iter().filter(|f| index_key(&f.0).is_none());
    indices.into_iter().map(|(_, f)| f).chain(rest).collect()
}
/// `Object.fromEntries` of `[String(k), v]` pairs.
fn from_entries(pairs: impl IntoIterator<Item = (String, J)>) -> J {
    let mut fields = vec![];
    for (k, v) in pairs {
        put(&mut fields, &k, v);
    }
    J::Obj(fields)
}
/// `(1234.5).toLocaleString('en-US')`: grouped, at most three decimals,
/// rounded half away from zero on the shortest decimal form.
fn locale(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "∞" } else { "-∞" }.into();
    }
    let negative = x < 0.0;
    let digits = format!("{}", x.abs());
    let (int, frac) = digits.split_once('.').unwrap_or((&digits, ""));
    let mut int: Vec<u8> = int.bytes().collect();
    let mut frac: Vec<u8> = frac.bytes().collect();
    if frac.len() > 3 {
        let up = frac[3] >= b'5';
        frac.truncate(3);
        if up {
            let mut carry = true;
            for d in frac.iter_mut().rev().chain(int.iter_mut().rev()) {
                if *d == b'9' {
                    *d = b'0';
                } else {
                    *d += 1;
                    carry = false;
                    break;
                }
            }
            if carry {
                int.insert(0, b'1');
            }
        }
    }
    while frac.last() == Some(&b'0') {
        frac.pop();
    }
    let mut out = String::new();
    let zero = int.iter().all(|d| *d == b'0') && frac.is_empty();
    if negative && !zero {
        out.push('-');
    }
    for (i, d) in int.iter().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*d as char);
    }
    if !frac.is_empty() {
        out.push('.');
        out.extend(frac.iter().map(|d| *d as char));
    }
    out
}
/// `/^(villager|aldeano|aldeana)\b.*(created|cread)/i`.
fn villager_notice(t: &[u16]) -> bool {
    let word =
        |c: u16| char::from_u32(c as u32).is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    ["villager", "aldeano", "aldeana"].iter().any(|head| {
        let n = head.len();
        if t.len() < n || !super::eq_ci(&t[..n], head) || t.get(n).is_some_and(|c| word(*c)) {
            return false;
        }
        let end = t[n..]
            .iter()
            .position(|c| terminator(*c))
            .map_or(t.len(), |i| n + i);
        let line = &t[..end];
        find_ci(line, "created", n).is_some() || find_ci(line, "cread", n).is_some()
    })
}
fn has_ci(t: &[u16], pats: &[&str]) -> bool {
    pats.iter().any(|p| find_ci(t, p, 0).is_some())
}

// ── brief.ts ────────────────────────────────────────────────────────────────

fn mark<'a>(p: &'a J, age: &str) -> Option<&'a J> {
    at(at(Some(p), "ages"), age)
}
fn age_of(p: &J) -> Age {
    (0..3)
        .rev()
        .find(|i| at(mark(p, AGES[*i as usize]), "reached").is_some())
        .unwrap_or(-1)
}
/// `ageComing`: the age clicked and not reached, when it was and when it lands.
fn age_coming(p: &J, names: &Names) -> Option<(Age, f64, f64)> {
    for (i, age) in AGES.iter().enumerate() {
        let m = mark(p, age);
        if let (Some(clicked), None) = (at(m, "clicked"), at(m, "reached")) {
            let seconds = match names.cost_seconds("tech", AGE_TECH[i]) {
                Some(s) if s != 0.0 && !s.is_nan() => s,
                _ => AGE_SECONDS[i],
            };
            let clicked = num(Some(clicked));
            return Some((i as Age, clicked, clicked + seconds * 1000.0));
        }
    }
    None
}
fn figure_ago(p: &J, clock: f64, ms: f64) -> Option<&J> {
    let target = clock - ms;
    let mut best = None;
    for s in items(at(Some(p), "series")) {
        if num(at(Some(s), "t")) <= target {
            best = Some(s);
        } else {
            break;
        }
    }
    best
}
/// `queuedLately`: each player's units queued in the last three minutes.
fn queued_lately(ops: &[J], clock: f64, names: &Names) -> Vec<(J, Fields)> {
    let mut out: Vec<(J, Vec<(String, f64)>)> = vec![];
    for op in ops {
        if !strict_eq(at(Some(op), "k"), Some(&text("queue"))) {
            continue;
        }
        if let Some(t) = at(Some(op), "t") {
            if num(Some(t)) < clock - LATELY {
                continue;
            }
        }
        let Some(p) = at(Some(op), "p") else { continue };
        let id = match at(Some(op), "unit") {
            Some(J::Num(n)) => *n,
            _ => -1.0,
        };
        let name = names
            .get("unit", &number(id))
            .unwrap_or_else(|| format!("unit {}", number(id)));
        let n = match at(Some(op), "amount") {
            Some(J::Num(n)) => *n,
            _ => 1.0,
        };
        let slot = match out.iter().position(|(k, _)| strict_eq(Some(k), Some(p))) {
            Some(i) => i,
            None => {
                out.push((p.clone(), vec![]));
                out.len() - 1
            }
        };
        let mine = &mut out[slot].1;
        match mine.iter_mut().find(|(k, _)| *k == name) {
            Some(row) => row.1 += n,
            None => mine.push((name, n)),
        }
    }
    out.into_iter()
        .map(|(p, mut m)| {
            m.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            let mut f = vec![];
            for (k, v) in m {
                put(&mut f, &k, J::Num(v));
            }
            (p, f)
        })
        .collect()
}
fn lately_of<'a>(lately: &'a [(J, Fields)], p: Option<&J>) -> Option<&'a Fields> {
    lately
        .iter()
        .find(|(k, _)| strict_eq(Some(k), p))
        .map(|(_, f)| f)
}
fn ages(p: &J, names: &Names) -> J {
    let mut out = vec![];
    for age in AGES {
        if let Some(reached) = at(mark(p, age), "reached") {
            put(&mut out, age, text(&clock_text(num(Some(reached)))));
        }
    }
    if let Some((age, clicked, arrives)) = age_coming(p, names) {
        put(
            &mut out,
            AGES[age as usize],
            text(&format!(
                "clicked {}, arrives about {}",
                clock_text(clicked),
                clock_text(arrives)
            )),
        );
    }
    J::Obj(out)
}
/// `placed`: buildings placed by player `p`, by name.
fn placed(a: &J, p: Option<&J>) -> J {
    let mut out: Vec<(String, f64)> = vec![];
    for s in items(at(Some(a), "sites")) {
        if strict_eq(at(Some(s), "p"), p) {
            let name = string(at(Some(s), "name"));
            match out.iter_mut().find(|(k, _)| *k == name) {
                Some(row) => row.1 += 1.0,
                None => out.push((name, 1.0)),
            }
        }
    }
    from_entries(out.into_iter().map(|(k, n)| (k, J::Num(n))))
}
/// `Object.fromEntries(list.slice(0, 12).map((q) => [q.name, q.count]))`.
fn tally(list: Option<&J>, key: &str, value: &str, strip: fn(&[u16]) -> String) -> J {
    from_entries(items(list).iter().take(12).map(|q| {
        let k = match at(Some(q), key) {
            Some(J::Str(s)) => strip(s),
            other => string(other),
        };
        (k, at(Some(q), value).cloned().unwrap_or(J::Null))
    }))
}
fn as_is(s: &[u16]) -> String {
    String::from_utf16_lossy(s)
}
/// `t.replace(/ (Created|Built)$/i, '')`.
fn strip_made(s: &[u16]) -> String {
    for tail in [" created", " built"] {
        if ends_ci(s, tail) {
            return String::from_utf16_lossy(&s[..s.len() - tail.len()]);
        }
    }
    as_is(s)
}
fn resigned(fields: &mut Fields, p: &J) {
    if let Some(t) = at(Some(p), "resignedAt") {
        put(fields, "resigned", text(&clock_text(num(Some(t)))));
    }
}
fn player(a: &J, p: &J, lately: Option<&Fields>, names: &Names) -> J {
    let clock = num(at(Some(a), "clock"));
    let before = figure_ago(p, clock, 120_000.0);
    let state = at(Some(p), "state");
    let mut f = vec![];
    keep(&mut f, "name", at(Some(p), "name"));
    keep(&mut f, "civ", at(Some(p), "civ"));
    put(&mut f, "age", text(age_word(age_of(p))));
    put(&mut f, "ages", ages(p, names));
    put(&mut f, "objects", or_null(at(state, "objects")));
    put(&mut f, "resources", or_null(at(state, "resources")));
    put(
        &mut f,
        "objectsTwoMinutesAgo",
        or_null(at(before, "objects")),
    );
    keep(&mut f, "villagersQueued", at(Some(p), "villagersQueued"));
    keep(&mut f, "militaryQueued", at(Some(p), "militaryQueued"));
    put(
        &mut f,
        "queuedLately",
        J::Obj(lately.cloned().unwrap_or_default()),
    );
    put(
        &mut f,
        "queuedAll",
        tally(at(Some(p), "queued"), "name", "count", as_is),
    );
    put(&mut f, "placed", placed(a, at(Some(p), "number")));
    let researched = items(at(Some(p), "researched"));
    let from = researched.len().saturating_sub(12);
    put(
        &mut f,
        "researched",
        J::Arr(
            researched[from..]
                .iter()
                .map(|r| {
                    text(&format!(
                        "{} {}",
                        clock_text(num(at(Some(r), "t"))),
                        string(at(Some(r), "name"))
                    ))
                })
                .collect(),
        ),
    );
    keep(&mut f, "market", at(Some(p), "market"));
    keep(&mut f, "apm", at(Some(p), "apm"));
    resigned(&mut f, p);
    J::Obj(f)
}
/// `resultOf` over the analysis' players.
fn result(a: &J) -> J {
    let players = items(at(Some(a), "players"));
    let truthy = |v: Option<&J>| match v {
        None | Some(J::Null) => false,
        Some(J::Bool(b)) => *b,
        Some(J::Num(n)) => *n != 0.0 && !n.is_nan(),
        Some(J::Str(s)) => !s.is_empty(),
        Some(_) => true,
    };
    let Some(me) = players.iter().find(|p| truthy(at(Some(p), "me"))) else {
        return J::Null;
    };
    if at(Some(me), "resignedAt").is_some() {
        return text("loss");
    }
    let others: Vec<&J> = players
        .iter()
        .filter(|p| !truthy(at(Some(p), "me")))
        .collect();
    if !others.is_empty() && others.iter().all(|p| at(Some(p), "resignedAt").is_some()) {
        text("win")
    } else {
        J::Null
    }
}
fn made_by(a: &J) -> J {
    let own = at(Some(a), "own");
    let mut f = vec![];
    keep(&mut f, "villagersCreated", at(own, "villagersCreated"));
    put(
        &mut f,
        "unitsCreated",
        tally(at(own, "created"), "text", "count", strip_made),
    );
    put(
        &mut f,
        "buildingsFinished",
        tally(at(own, "built"), "text", "count", strip_made),
    );
    put(
        &mut f,
        "researchFinished",
        J::Arr(
            items(at(own, "completed"))
                .iter()
                .map(|c| {
                    let t = match at(Some(c), "text") {
                        Some(J::Str(s)) if ends_ci(s, " research complete") => {
                            String::from_utf16_lossy(&s[..s.len() - 18])
                        }
                        other => string(other),
                    };
                    text(&format!("{} {t}", clock_text(num(at(Some(c), "t")))))
                })
                .collect(),
        ),
    );
    J::Obj(f)
}
fn unnamed(f: &mut Fields, a: &J) {
    let list = items(at(Some(a), "unnamed"));
    if !list.is_empty() {
        put(
            f,
            "unnamed",
            J::Arr(
                list.iter()
                    .map(|u| or_undefined(at(Some(u), "label")))
                    .collect(),
            ),
        );
    }
}
/// An array element: `undefined` is written `null`.
fn or_undefined(v: Option<&J>) -> J {
    v.cloned().unwrap_or(J::Null)
}
fn who(a: &J, p: Option<&J>) -> String {
    items(at(Some(a), "players"))
        .iter()
        .find(|q| strict_eq(at(Some(q), "number"), p))
        .and_then(|q| at(Some(q), "name"))
        .map_or(String::new(), |n| string(Some(n)))
}
/// `` `${clockText(e.t)} ${name ?? ''} ${e.text}`.trim() ``.
fn event_line(a: &J, e: &J) -> J {
    let line = s16(&format!(
        "{} {} {}",
        clock_text(num(at(Some(e), "t"))),
        who(a, at(Some(e), "p")),
        string(at(Some(e), "text"))
    ));
    J::Str(trim(&line).to_vec())
}
fn military(q: Option<&Fields>) -> f64 {
    q.map_or(0.0, |q| {
        entries(q)
            .into_iter()
            .filter(|(k, _)| !has_ci(k, &["villager", "fishing ship", "trade"]))
            .map(|(_, n)| num(Some(n)))
            .sum()
    })
}

/// `brief(x)` for the game `aoe.now` reads: its lobby, its analysis, the
/// copy's operations and the names.
#[allow(clippy::too_many_arguments)]
fn brief(
    lobby: &J,
    a: &J,
    ops: &[J],
    names: &Names,
    live: bool,
    holding: bool,
    since: Option<f64>,
    window: f64,
) -> J {
    let players = items(at(Some(a), "players"));
    let clock = num(at(Some(a), "clock"));
    let truthy_me = |p: &J| match at(Some(p), "me") {
        None | Some(J::Null) => false,
        Some(J::Bool(b)) => *b,
        Some(J::Num(n)) => *n != 0.0 && !n.is_nan(),
        Some(J::Str(s)) => !s.is_empty(),
        Some(_) => true,
    };
    let me = players.iter().position(truthy_me);
    let team = |n: Option<&J>| -> J {
        items(at(Some(lobby), "players"))
            .iter()
            .find(|p| strict_eq(at(Some(p), "player_number"), n))
            .and_then(|p| match at(Some(p), "resolved_team_id") {
                None | Some(J::Null) => None,
                Some(t) => Some(t.clone()),
            })
            .unwrap_or(J::Num(1.0))
    };
    let my_team = match me {
        None => J::Num(1.0),
        Some(i) => team(at(Some(&players[i]), "number")),
    };
    let allies: Vec<usize> = (0..players.len())
        .filter(|&i| {
            !truthy_me(&players[i])
                && num(Some(&my_team)) > 1.0
                && strict_eq(Some(&team(at(Some(&players[i]), "number"))), Some(&my_team))
        })
        .collect();
    let enemies: Vec<usize> = (0..players.len())
        .filter(|&i| !truthy_me(&players[i]) && !allies.contains(&i))
        .collect();
    let lately = queued_lately(ops, clock, names);
    let describe = |p: &J| player(a, p, lately_of(&lately, at(Some(p), "number")), names);

    let mut alerts: Vec<String> = vec![];
    if let (true, Some(mi)) = (live, me) {
        let me = &players[mi];
        let own = at(Some(a), "own");
        let attack = items(at(own, "attacks"))
            .iter()
            .rev()
            .find(|t| num(at(Some(t), "t")) > clock - 45_000.0);
        if let Some(attack) = attack {
            let by = items(at(Some(a), "players"))
                .iter()
                .find(|p| strict_eq(at(Some(p), "number"), at(Some(attack), "by")))
                .and_then(|p| at(Some(p), "name"))
                .map_or("an enemy".to_owned(), |n| string(Some(n)));
            alerts.push(format!(
                "Under attack by {by} (warned {} s ago).",
                number(round((clock - num(at(Some(attack), "t"))) / 1000.0))
            ));
        }
        let my_age = age_coming(me, names);
        let last_villager = items(at(own, "notices"))
            .iter()
            .rev()
            .find(|n| matches!(at(Some(n), "text"), Some(J::Str(t)) if villager_notice(t)));
        let state = at(Some(me), "state");
        let has_state = !matches!(state, None | Some(J::Null));
        if my_age.is_none() && clock > 60_000.0 && has_state && num(at(state, "objects")) < 200.0 {
            let t = match last_villager.and_then(|n| at(Some(n), "t")) {
                None | Some(J::Null) => 0.0,
                t => num(t),
            };
            let since = clock - t;
            if since > IDLE {
                alerts.push(format!(
                    "No villager created for {} s: is the Town Center idle?",
                    number(round(since / 1000.0))
                ));
            }
        }
        let age = age_of(me);
        if has_state && num(at(state, "resources")) > banked(age) && my_age.is_none() {
            alerts.push(format!(
                "{} resources banked in the {}: spend them.",
                locale(num(at(state, "resources"))),
                age_word(age)
            ));
        }
        for &ei in &enemies {
            let e = &players[ei];
            let name = string(at(Some(e), "name"));
            if let Some((age, clicked, arrives)) = age_coming(e, names) {
                alerts.push(format!(
                    "{name} clicked {} at {}: it lands about {}.",
                    age_word(age),
                    clock_text(clicked),
                    clock_text(arrives)
                ));
            }
            if age_of(e) > age_of(me) {
                alerts.push(format!(
                    "{name} is in the {}, you in the {}.",
                    age_word(age_of(e)),
                    age_word(age_of(me))
                ));
            }
            let mut firsts: Vec<(String, f64)> = vec![];
            for s in items(at(Some(a), "sites")) {
                if strict_eq(at(Some(s), "p"), at(Some(e), "number")) {
                    let n = string(at(Some(s), "name"));
                    if !firsts.iter().any(|(k, _)| *k == n) {
                        firsts.push((n, num(at(Some(s), "t"))));
                    }
                }
            }
            for (n, t) in firsts {
                if TELLING.contains(&n.as_str()) && t > clock - 120_000.0 {
                    alerts.push(format!("{name} placed a first {n} at {}.", clock_text(t)));
                }
            }
            let theirs_q = lately_of(&lately, at(Some(e), "number"));
            let theirs: f64 = theirs_q.map_or(0.0, |q| {
                entries(q).into_iter().map(|(_, n)| num(Some(n))).sum()
            });
            let their_military = military(theirs_q);
            let my_military = military(lately_of(&lately, at(Some(me), "number")));
            if theirs > 0.0 && their_military >= 10.0 && their_military > 2.0 * my_military {
                alerts.push(format!(
                    "{name} queued {} military units in the last 3 minutes, you {}.",
                    number(their_military),
                    number(my_military)
                ));
            }
        }
    }

    let from = since.unwrap_or(clock - window * 1000.0);
    let mut happened: Vec<J> = vec![];
    for e in items(at(Some(a), "events")) {
        if num(at(Some(e), "t")) > from {
            happened.push(event_line(a, e));
        }
    }
    let mut recent: Vec<(J, f64, f64)> = vec![];
    for n in items(at(at(Some(a), "own"), "notices")) {
        let t = num(at(Some(n), "t"));
        let words = at(Some(n), "text");
        let attacked = match words {
            Some(J::Str(s)) => has_ci(s, &["attacked by", "atacad"]),
            other => has_ci(&s16(&string(other)), &["attacked by", "atacad"]),
        };
        if t <= from || attacked {
            continue;
        }
        let key = or_undefined(words);
        match recent
            .iter_mut()
            .find(|(k, _, _)| strict_eq(Some(k), Some(&key)))
        {
            Some(row) => row.2 += 1.0,
            None => recent.push((key, t, 1.0)),
        }
    }
    for (words, t, n) in recent {
        let times = if n > 1.0 {
            format!(" ×{}", number(n))
        } else {
            String::new()
        };
        happened.push(text(&format!(
            "{} {}{times}",
            clock_text(t),
            string(Some(&words))
        )));
    }
    for c in items(at(Some(a), "chat")) {
        let t = num(at(Some(c), "t"));
        if t > from {
            happened.push(text(&format!(
                "{} chat: {}",
                clock_text(t),
                string(at(Some(c), "text"))
            )));
        }
    }

    let map_id = match at(at(Some(lobby), "settings"), "resolved_map_id") {
        Some(J::Num(n)) => *n,
        _ => -1.0,
    };
    let ended = matches!(at(Some(a), "ended"), Some(v) if !matches!(v, J::Null | J::Bool(false)) && *v != J::Num(0.0) && *v != J::Str(vec![]));
    let mut out = vec![];
    put(
        &mut out,
        "state",
        text(if ended {
            "game over"
        } else if live {
            "in game"
        } else {
            "not being played"
        }),
    );
    put(&mut out, "clock", text(&clock_text(clock)));
    keep(&mut out, "cursor", at(Some(a), "clock"));
    put(
        &mut out,
        "map",
        text(
            &names
                .get("map", &number(map_id))
                .unwrap_or_else(|| format!("map {}", number(map_id))),
        ),
    );
    if holding {
        put(&mut out, "held", text("A ranked game: the opponents' commands arrive only when it ends, so their side is the game's figures alone."));
    }
    if ended {
        put(&mut out, "result", result(a));
    }
    put(
        &mut out,
        "alerts",
        J::Arr(alerts.iter().map(|t| text(t)).collect()),
    );
    let me_out = match me {
        None => J::Null,
        Some(i) => {
            let J::Obj(mut f) = describe(&players[i]) else {
                unreachable!()
            };
            put(&mut f, "made", made_by(a));
            J::Obj(f)
        }
    };
    put(&mut out, "me", me_out);
    put(
        &mut out,
        "allies",
        J::Arr(allies.iter().map(|&i| describe(&players[i])).collect()),
    );
    put(
        &mut out,
        "enemies",
        J::Arr(enemies.iter().map(|&i| describe(&players[i])).collect()),
    );
    put(&mut out, "happened", J::Arr(happened));
    unnamed(&mut out, a);
    J::Obj(out)
}

/// `buildOrder(a, p)`.
fn build_order(a: &J, p: &J) -> Vec<J> {
    let number_of = at(Some(p), "number");
    let mut steps: Vec<(f64, String)> = items(at(Some(a), "sites"))
        .iter()
        .filter(|s| strict_eq(at(Some(s), "p"), number_of))
        .map(|s| (num(at(Some(s), "t")), string(at(Some(s), "name"))))
        .chain(
            items(at(Some(p), "researched"))
                .iter()
                .map(|r| (num(at(Some(r), "t")), string(at(Some(r), "name")))),
        )
        .collect();
    steps.sort_by(|x, y| {
        (x.0 - y.0)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut out: Vec<(f64, String, f64)> = vec![];
    for (t, name) in steps {
        match out.last_mut() {
            Some(last) if last.1 == name => last.2 += 1.0,
            _ => out.push((t, name, 1.0)),
        }
    }
    out.into_iter()
        .map(|(t, name, n)| {
            let times = if n > 1.0 {
                format!(" ×{}", number(n))
            } else {
                String::new()
            };
            text(&format!("{} {name}{times}", clock_text(t)))
        })
        .collect()
}

/// `review(lobby, a, names)`.
fn review(lobby: &J, a: &J, names: &Names) -> J {
    let clock = num(at(Some(a), "clock"));
    let marks: Vec<f64> = [5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 40.0, 50.0, 60.0]
        .into_iter()
        .filter(|m| m * 60_000.0 <= clock)
        .collect();
    let map_id = num(at(at(Some(lobby), "settings"), "resolved_map_id"));
    let mut out = vec![];
    put(
        &mut out,
        "map",
        names
            .get("map", &number(map_id))
            .map_or(J::Null, |n| text(&n)),
    );
    put(&mut out, "length", text(&clock_text(clock)));
    unnamed(&mut out, a);
    put(&mut out, "result", result(a));
    let players = items(at(Some(a), "players"))
        .iter()
        .map(|p| {
            let mut f = vec![];
            keep(&mut f, "name", at(Some(p), "name"));
            keep(&mut f, "civ", at(Some(p), "civ"));
            keep(&mut f, "me", at(Some(p), "me"));
            put(&mut f, "ages", ages(p, names));
            resigned(&mut f, p);
            keep(&mut f, "villagersQueued", at(Some(p), "villagersQueued"));
            keep(&mut f, "militaryQueued", at(Some(p), "militaryQueued"));
            put(
                &mut f,
                "queued",
                tally(at(Some(p), "queued"), "name", "count", as_is),
            );
            put(&mut f, "placed", placed(a, at(Some(p), "number")));
            keep(&mut f, "apm", at(Some(p), "apm"));
            keep(&mut f, "market", at(Some(p), "market"));
            let mut order = build_order(a, p);
            order.truncate(40);
            put(&mut f, "buildOrder", J::Arr(order));
            put(
                &mut f,
                "economy",
                from_entries(marks.iter().map(|m| {
                    let figure = figure_ago(p, m * 60_000.0, 0.0).map_or(J::Null, |s| {
                        let mut e = vec![];
                        keep(&mut e, "objects", at(Some(s), "objects"));
                        keep(&mut e, "resources", at(Some(s), "resources"));
                        J::Obj(e)
                    });
                    (format!("{}:00", number(*m)), figure)
                })),
            );
            J::Obj(f)
        })
        .collect();
    put(&mut out, "players", J::Arr(players));
    put(&mut out, "made", made_by(a));
    put(
        &mut out,
        "events",
        J::Arr(
            items(at(Some(a), "events"))
                .iter()
                .map(|e| event_line(a, e))
                .collect(),
        ),
    );
    J::Obj(out)
}

impl Names {
    /// `names.cost(kind, id)?.seconds`: the tree's sixth column.
    fn cost_seconds(&self, kind: &str, id: f64) -> Option<f64> {
        let row = self.tables.get(kind)?.get(number(id))?;
        Some(
            row.get(5)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0),
        )
    }
}

// ── assist.ts ───────────────────────────────────────────────────────────────

/// `now`'s game half: `brief` over the game `aoe.now` read (`game`: its
/// value's `game`, live), the copy's operations for it and the names.
pub(in crate::service::web) async fn now(
    feeds: Option<&Path>,
    game: &J,
    since: Option<f64>,
    window: f64,
) -> Result<J, OpError> {
    let key = match at(Some(game), "key") {
        Some(J::Str(k)) => String::from_utf16_lossy(k),
        _ => return Err(OpError::Failed),
    };
    let copy = with_reader(read_copy(Some(key), false, false)).await?;
    let names = names(feeds, copy.taught.clone()).await;
    let lobby = at(Some(game), "lobby").ok_or(OpError::Failed)?;
    let analysis = at(Some(game), "analysis").ok_or(OpError::Failed)?;
    let holding = at(at(Some(game), "status"), "holding") == Some(&J::Bool(true));
    Ok(brief(
        lobby, analysis, &copy.ops, &names, true, holding, since, window,
    ))
}

/// `match`: one kept game for a review, or the app's error text.
pub(in crate::service::web) async fn review_of(
    feeds: Option<&Path>,
    key: String,
) -> Result<Result<J, String>, OpError> {
    let seen = super::super::seen().await;
    let copy = with_reader(read_copy(Some(key.clone()), false, false)).await?;
    let heard = seen
        .aoe
        .get(&key)
        .and_then(|h| h.lobby.as_deref())
        .map(|t| super::parse(t).ok_or(OpError::Failed))
        .transpose()?;
    let lobby = heard.or_else(|| copy.game.as_ref().map(|(_, l, _)| l.clone()));
    let lobby = match lobby {
        None | Some(J::Null) => return Ok(Err(format!("no game {key} is kept"))),
        Some(l) => l,
    };
    let names = names(feeds, copy.taught.clone()).await;
    let (analysis, _, _) = analyse(&lobby, &copy.ops, &names)?;
    Ok(Ok(review(&lobby, &analysis, &names)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `mcp/aoe.json` (written by `mcp/aoe.sh`): four games and the app's
    /// `brief` and `review` texts for them.
    #[test]
    fn brief_and_review_are_the_apps_byte_for_byte() {
        use super::super::super::super::reports::{parse, stringify};
        let text = include_str!("../../mcp/aoe.json");
        let raw: serde_json::Value = serde_json::from_str(text).unwrap();
        let fixture = parse(text).unwrap();
        let names = Names {
            tables: raw["tables"].clone(),
            taught: raw["taught"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| {
                    (
                        p[0].as_str().unwrap().to_owned(),
                        p[1].as_str().unwrap().to_owned(),
                    )
                })
                .collect(),
        };
        let games = at(Some(&fixture), "games");
        let J::Arr(cases) = at(Some(&fixture), "cases").unwrap() else {
            panic!()
        };
        assert_eq!(cases.len(), 10);
        for case in cases {
            let name = super::super::js_string(at(Some(case), "game"));
            let game = at(games, &name).unwrap();
            let lobby = at(Some(game), "lobby").unwrap();
            let J::Arr(ops) = at(Some(game), "ops").unwrap() else {
                panic!()
            };
            let (analysis, _, _) = analyse(lobby, ops, &names).unwrap();
            let kind = super::super::js_string(at(Some(case), "kind"));
            let got = if kind == "brief" {
                let since = match at(Some(case), "since") {
                    Some(J::Num(n)) => Some(*n),
                    _ => None,
                };
                let window = num(at(Some(case), "window"));
                let holding = at(Some(case), "holding") == Some(&J::Bool(true));
                brief(lobby, &analysis, ops, &names, true, holding, since, window)
            } else {
                review(lobby, &analysis, &names)
            };
            assert_eq!(
                stringify(Some(&got)),
                super::super::js_string(at(Some(case), "text")),
                "{kind} {name}"
            );
        }
    }

    #[test]
    fn javascript_numbers_and_words_are_written_as_the_app_writes_them() {
        assert_eq!(clock_text(0.0), "0:00");
        assert_eq!(clock_text(61_999.0), "1:01");
        assert_eq!(clock_text(3_600_000.0), "60:00");
        assert_eq!(locale(1234.0), "1,234");
        assert_eq!(locale(1_234_567.25), "1,234,567.25");
        assert_eq!(locale(300.5), "300.5");
        assert_eq!(locale(0.0005), "0.001");
        assert_eq!(locale(999.9996), "1,000");
        assert!(villager_notice(&s16("Villager Created")));
        assert!(villager_notice(&s16("ALDEANA creada")));
        assert!(!villager_notice(&s16("Aldeanos creados")));
        assert!(!villager_notice(&s16("Villagers Created")));
        assert!(!villager_notice(&s16("Villager\nCreated")));
        assert_eq!(strip_made(&s16("House Built")), "House");
        assert_eq!(strip_made(&s16("Knight CREATED")), "Knight");
        assert_eq!(strip_made(&s16("Built House")), "Built House");
    }
}
