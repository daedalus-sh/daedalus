//! The item shop's arithmetic (lib/league/items.ts) and `shop()` of
//! core/league/assist.ts: over Riot's catalogue as the feed reader hands it
//! (frames/league/mcp.rs `Catalogue`), the same sums in the same words.
use super::super::super::frames::league_mcp::{Catalogue, Item as CatItem, Machine};
use super::super::super::reports::{self, J};
use super::super::get;
use super::live::Live;
use super::{obj, round, s, some};

/// `Mix`: where the gold in a set of items went.
pub(super) struct Mix {
    physical: f64,
    magic: f64,
    armor: f64,
    magic_resist: f64,
    health: f64,
}

/// `mix(cat, items)` over (id, count) pairs.
pub(super) fn mix(cat: &Catalogue, items: impl Iterator<Item = (f64, f64)>) -> Mix {
    let mut m = Mix {
        physical: 0.0,
        magic: 0.0,
        armor: 0.0,
        magic_resist: 0.0,
        health: 0.0,
    };
    for (id, count) in items {
        let Some(it) = cat.get(id) else { continue };
        let g = it.total * count;
        let has = |t: &str| it.tags.iter().any(|x| x == t);
        if has("Damage") || has("CriticalStrike") || has("AttackSpeed") {
            m.physical += g;
        }
        if has("SpellDamage") {
            m.magic += g;
        }
        if has("Armor") {
            m.armor += g;
        }
        if has("SpellBlock") {
            m.magic_resist += g;
        }
        if has("Health") {
            m.health += g;
        }
    }
    m
}

/// `damageKind(m)`.
pub(super) fn damage_kind(m: &Mix) -> Option<&'static str> {
    let all = m.physical + m.magic;
    if all == 0.0 {
        return None;
    }
    Some(if m.physical >= all * 0.7 {
        "physical"
    } else if m.magic >= all * 0.7 {
        "magic"
    } else {
        "mixed"
    })
}

/// `remaining(cat, id, owned)`: each held part is spent once.
fn remaining(cat: &Catalogue, id: f64, owned: &[f64]) -> f64 {
    fn cost(cat: &Catalogue, item: f64, pool: &mut Vec<f64>) -> f64 {
        if let Some(at) = pool.iter().position(|p| *p == item) {
            pool.remove(at);
            return 0.0;
        }
        let Some(it) = cat.get(item) else { return 0.0 };
        let parts: Vec<f64> = it
            .from
            .iter()
            .copied()
            .filter(|p| cat.get(*p).is_some())
            .collect();
        let recipe = it.total
            - parts
                .iter()
                .map(|p| cat.get(*p).map_or(0.0, |x| x.total))
                .sum::<f64>();
        let mut t = recipe.max(0.0);
        // `reduce` from the left, the pool spent in that order.
        let mut sum = 0.0;
        for p in parts {
            sum += cost(cat, p, pool);
        }
        t += sum;
        t
    }
    cost(cat, id, &mut owned.to_vec())
}

fn name(it: &CatItem) -> J {
    J::Str(it.name.clone())
}

/// `openPaths(cat, owned, gold)`: the finished items the parts build into.
fn open_paths(cat: &Catalogue, owned: &[f64], gold: f64) -> J {
    fn climb(cat: &Catalogue, id: f64, depth: u32, finals: &mut Vec<f64>) {
        let Some(it) = cat.get(id) else { return };
        if depth > 4 {
            return;
        }
        let up: Vec<f64> = it
            .into
            .iter()
            .copied()
            .filter(|x| cat.get(*x).is_some())
            .collect();
        if up.is_empty() {
            if depth > 0 && !finals.contains(&id) {
                finals.push(id);
            }
            return;
        }
        for x in up {
            climb(cat, x, depth + 1, finals);
        }
    }
    let mut finals = vec![];
    let mut seen = vec![];
    for id in owned {
        if !seen.contains(id) {
            seen.push(*id);
            climb(cat, *id, 0, &mut finals);
        }
    }
    let mut paths: Vec<(&CatItem, f64)> = finals
        .into_iter()
        .filter(|id| !owned.contains(id))
        .filter_map(|id| cat.get(id).map(|it| (it, remaining(cat, id, owned))))
        .filter(|(_, left)| *left > 0.0)
        .collect();
    paths.sort_by(|a, b| (a.1 - b.1).total_cmp(&0.0));
    J::Arr(
        paths
            .into_iter()
            .take(8)
            .map(|(it, left)| {
                obj(vec![
                    ("item", name(it)),
                    ("id", J::Num(it.id)),
                    ("total", J::Num(it.total)),
                    ("left", J::Num(left)),
                    ("affordable", J::Bool(left <= gold)),
                ])
            })
            .collect(),
    )
}

/// `quote(cat, it, owned, gold)`.
fn quote(cat: &Catalogue, it: &CatItem, owned: &[f64], gold: f64) -> J {
    let left = remaining(cat, it.id, owned);
    obj(vec![
        ("item", name(it)),
        ("id", J::Num(it.id)),
        ("total", J::Num(it.total)),
        ("left", J::Num(left)),
        ("affordable", J::Bool(left <= gold)),
        (
            "parts",
            J::Arr(
                it.from
                    .iter()
                    .filter_map(|p| {
                        cat.get(*p).map(|part| {
                            obj(vec![
                                ("item", name(part)),
                                ("total", J::Num(part.total)),
                                ("have", J::Bool(owned.contains(p))),
                            ])
                        })
                    })
                    .collect(),
            ),
        ),
        (
            "buildsInto",
            J::Arr(
                it.into
                    .iter()
                    .filter_map(|p| cat.get(*p).map(name))
                    .collect(),
            ),
        ),
        ("tags", J::Arr(it.tags.iter().map(|t| s(t)).collect())),
    ])
}

/// `Number(query)` for a string: JavaScript's numeric literal grammar.
fn js_number(text: &str) -> f64 {
    let t = text.trim_matches(super::super::super::machines::js_space);
    if t.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(digits) = t.strip_prefix(prefix) {
            if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
                return f64::NAN;
            }
            return digits.chars().fold(0.0, |n, c| {
                n * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0))
            });
        }
    }
    let body = t.strip_prefix(['+', '-']).unwrap_or(t);
    if body == "Infinity" {
        return if t.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    // Rust takes "inf", "nan" and the like, which JavaScript does not.
    if !body
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'))
    {
        return f64::NAN;
    }
    t.parse().unwrap_or(f64::NAN)
}

/// `findItem(cats, query)`: by id, by name, the shortest name holding it.
fn find_item<'c>(cats: &[&'c Catalogue], query: &str) -> Option<&'c CatItem> {
    let as_id = js_number(query);
    let q = query
        .trim_matches(super::super::super::machines::js_space)
        .to_lowercase();
    let q16: Vec<u16> = q.encode_utf16().collect();
    let mut best: Option<&CatItem> = None;
    for cat in cats {
        if as_id.is_finite() {
            if let Some(it) = cat.get(as_id) {
                return Some(it);
            }
        }
        for it in cat.items() {
            let lower: Vec<u16> = String::from_utf16_lossy(&it.name)
                .to_lowercase()
                .encode_utf16()
                .collect();
            if lower == q16 {
                return Some(it);
            }
            let holds = q16.is_empty() || lower.windows(q16.len()).any(|w| w == q16.as_slice());
            if holds && best.is_none_or(|b| it.name.len() < b.name.len()) {
                best = Some(it);
            }
        }
    }
    best
}

/// `shop({ ask })` for a game being played: its members in order, the
/// state alone when the catalogue is missing.
pub(super) fn shop(
    live: &Live,
    m: Option<&Machine>,
    cat: Option<&Catalogue>,
    english: Option<&Catalogue>,
    ask: &[String],
) -> Vec<(&'static str, J)> {
    let Some(cat) = cat else {
        return vec![(
            "state",
            s("Riot's item catalogue could not be fetched; try again in a minute."),
        )];
    };
    let me = live.me();
    let gold = live.gold.unwrap_or(0.0).floor();
    let owned: Vec<f64> = me.map_or(vec![], |me| {
        me.items
            .iter()
            .flat_map(|i| std::iter::repeat_n(i.id, i.count.max(0.0) as usize))
            .collect()
    });
    let enemies: Vec<_> = live
        .players()
        .filter(|p| Some(&p.team) != live.me_team.as_ref())
        .collect();
    let theirs = mix(
        cat,
        enemies
            .iter()
            .flat_map(|p| p.items.iter().map(|i| (i.id, i.count))),
    );
    let damage = theirs.physical + theirs.magic;
    let st = &live.stats;
    let stat = |k: &str| match get(st, k) {
        None | Some(J::Null) => J::Num(0.0),
        Some(J::Num(v)) => J::Num(round(*v)),
        Some(_) => J::Num(f64::NAN),
    };
    let mut out = vec![
        ("gold", J::Num(gold)),
        (
            "bag",
            J::Arr(me.map_or(vec![], |me| {
                me.items
                    .iter()
                    .map(|i| {
                        obj(vec![
                            ("item", J::Str(i.name.clone())),
                            ("worth", J::Num(i.price * i.count)),
                        ])
                    })
                    .collect()
            })),
        ),
        (
            "freeSlots",
            J::Num(
                6.0 - me.map_or(0, |me| me.items.iter().filter(|i| i.slot < 6.0).count()) as f64,
            ),
        ),
        ("finishing", open_paths(cat, &owned, gold)),
    ];
    if !ask.is_empty() {
        let cats: Vec<&Catalogue> = match english {
            None => vec![cat],
            Some(e) => vec![cat, e],
        };
        out.push((
            "asked",
            J::Arr(
                ask.iter()
                    .map(|q| match find_item(&cats, q) {
                        None => obj(vec![("asked", s(q)), ("found", J::Bool(false))]),
                        Some(it) => quote(cat, cat.get(it.id).unwrap_or(it), &owned, gold),
                    })
                    .collect(),
            ),
        ));
    }
    let share = |x: f64| s(&format!("{}%", reports::number(round(x / damage * 100.0))));
    out.push((
        "against",
        obj(vec![
            (
                "damage",
                if damage == 0.0 {
                    J::Null
                } else {
                    obj(vec![
                        ("physical", share(theirs.physical)),
                        ("magic", share(theirs.magic)),
                    ])
                },
            ),
            (
                "yourDefences",
                obj(vec![
                    ("armor", stat("armor")),
                    ("magicResist", stat("magicResist")),
                ]),
            ),
            (
                "enemies",
                J::Arr(
                    enemies
                        .iter()
                        .map(|p| {
                            let mx = mix(cat, p.items.iter().map(|i| (i.id, i.count)));
                            some(vec![
                                ("champion", Some(J::Str(p.champion.clone()))),
                                (
                                    "type",
                                    Some(m.and_then(|m| m.kinds(&p.champion)).map_or(
                                        J::Null,
                                        |k| {
                                            s(&k.iter()
                                                .map(|r| String::from_utf16_lossy(r))
                                                .collect::<Vec<_>>()
                                                .join("/"))
                                        },
                                    )),
                                ),
                                ("builds", Some(damage_kind(&mx).map_or(J::Null, s))),
                                ("armorGold", Some(J::Num(mx.armor))),
                                ("magicResistGold", Some(J::Num(mx.magic_resist))),
                                ("healthGold", Some(J::Num(mx.health))),
                                (
                                    "items",
                                    Some(J::Arr(
                                        p.items
                                            .iter()
                                            .filter(|i| i.price > 0.0)
                                            .map(|i| J::Str(i.name.clone()))
                                            .collect(),
                                    )),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]),
    ));
    out.push((
        "note",
        s("Item names are in the language of the client. `finishing` and `asked` are sums over prices; the choice is the player's."),
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_is_a_number_as_javascript_reads_one() {
        for (q, want) in [
            ("3031", 3031.0),
            (" 3031 ", 3031.0),
            ("0x10", 16.0),
            ("1e3", 1000.0),
            ("-2", -2.0),
        ] {
            assert_eq!(js_number(q), want, "{q}");
        }
        for q in ["inf", "nan", "Zhonya", "0x", "1_0", "infinity"] {
            assert!(js_number(q).is_nan(), "{q}");
        }
    }
}
