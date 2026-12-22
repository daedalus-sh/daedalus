//! Its tools (`/mcp/aoe`): each is the app's tool body (host/mcp/aoe.ts and
//! core/aoe/assist.ts) over the operation the page reads: the same value,
//! projected as the tool projects it, in the same key order.
use super::reads::brief;
use crate::service::web::integrations::*;

pub(super) const TOOLS: &[(&str, Tool)] = &[
    ("aoe.history", history),
    ("aoe.match", one),
    ("aoe.name", name),
    ("aoe.now", now),
    ("aoe.screen", screen),
];

/// `brief.ts` `resultOf`.
fn result_of(players: &[(bool, bool)]) -> J {
    let Some(me) = players.iter().find(|p| p.0) else {
        return J::Null;
    };
    if me.1 {
        return s("loss");
    }
    let others: Vec<_> = players.iter().filter(|p| !p.0).collect();
    if !others.is_empty() && others.iter().all(|p| p.1) {
        s("win")
    } else {
        J::Null
    }
}

/// `aoe.history` (`assist.ts` `history`): the kept games (the `aoe.history`
/// operation's value), as rows and the form over the last 20.
fn history<'a>(ctx: &'a Context, args: J, _write: bool) -> Run<'a> {
    Box::pin(async move {
        let limit = match get(&args, "limit") {
            Some(J::Num(n)) => *n,
            _ => 10.0,
        };
        let read = value(ctx, "aoe.history", serde_json::Value::Null).await?;
        history_of(&read, limit).map(|data| compact(&data))
    })
}
struct Row {
    fields: Vec<(&'static str, J)>,
    result: J,
    civ: J,
    against: J,
    ages: J,
}
fn history_of(read: &J, limit: f64) -> Result<J, OpError> {
    let Some(J::Arr(games)) = get(read, "games") else {
        return Err(OpError::Failed);
    };
    let mut rows = vec![];
    for g in games {
        let summary = get(g, "summary");
        let players = match summary.and_then(|s| get(s, "players")) {
            None | Some(J::Null) => vec![],
            Some(J::Arr(players)) => players.iter().collect(),
            Some(_) => return Err(OpError::Failed),
        };
        let me = players.iter().find(|p| truthy(get(p, "me")));
        let result = result_of(
            &players
                .iter()
                .map(|p| (truthy(get(p, "me")), truthy(get(p, "resigned"))))
                .collect::<Vec<_>>(),
        );
        let civ = me.map_or(J::Null, |m| or_null(get(m, "civ")));
        let against = J::Arr(
            players
                .iter()
                .filter(|p| !truthy(get(p, "me")))
                .map(|p| {
                    s(&format!(
                        "{} ({})",
                        string(get(p, "name")),
                        string(get(p, "civ"))
                    ))
                })
                .collect(),
        );
        let ages = match me.and_then(|m| get(m, "ages")) {
            None | Some(J::Null) => J::Obj(vec![]),
            Some(a) => a.clone(),
        };
        let length = match summary.and_then(|s| get(s, "duration")) {
            None => J::Null,
            d => J::Num(round(to_number(d) / 60_000.0)),
        };
        rows.push(Row {
            fields: vec![
                ("key", get(g, "key").cloned().unwrap_or(J::Null)),
                ("started", get(g, "startedAt").cloned().unwrap_or(J::Null)),
                ("map", or_null(summary.and_then(|s| get(s, "map")))),
                ("length", length),
            ],
            result,
            civ,
            against,
            ages,
        });
    }
    let recent = &rows[..rows.len().min(20)];
    let finished: Vec<&Row> = rows
        .iter()
        .filter(|r| r.result != J::Null)
        .take(20)
        .collect();
    let wins = finished.iter().filter(|r| r.result == s("win")).count();
    let mean = |age: &str| {
        let xs: Vec<f64> = recent
            .iter()
            .filter_map(|r| match get(&r.ages, age) {
                Some(J::Num(v)) if *v > 0.0 => Some(*v),
                _ => None,
            })
            .collect();
        if xs.is_empty() {
            return J::Null;
        }
        let ms = xs.iter().sum::<f64>() / xs.len() as f64;
        s(&minutes(round(ms / 1000.0)))
    };
    let mut civs: Vec<(J, f64)> = vec![];
    for r in recent {
        if r.civ == J::Null {
            continue;
        }
        match civs.iter_mut().find(|(c, _)| *c == r.civ) {
            Some(slot) => slot.1 += 1.0,
            None => civs.push((r.civ.clone(), 1.0)),
        }
    }
    civs.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut civ_fields = vec![];
    for (civ, n) in civs {
        put(
            &mut civ_fields,
            string(Some(&civ)).encode_utf16().collect(),
            J::Num(n),
        );
    }
    let shown = rows.len().min(if limit.is_finite() {
        limit.max(0.0) as usize
    } else {
        0
    });
    let games = rows[..shown]
        .iter()
        .map(|r| {
            let mut f: Vec<(Vec<u16>, J)> = r
                .fields
                .iter()
                .map(|(k, v)| (k.encode_utf16().collect(), v.clone()))
                .collect();
            f.push(("result".encode_utf16().collect(), r.result.clone()));
            f.push(("civ".encode_utf16().collect(), r.civ.clone()));
            f.push(("against".encode_utf16().collect(), r.against.clone()));
            let mut ages = vec![];
            if let J::Obj(entries) = &r.ages {
                for (k, v) in entries {
                    let sec = round(to_number(Some(v)) / 1000.0);
                    put(&mut ages, k.clone(), s(&minutes(sec)));
                }
            }
            f.push(("ages".encode_utf16().collect(), J::Obj(ages)));
            J::Obj(f)
        })
        .collect();
    Ok(obj(vec![
        ("games", J::Arr(games)),
        (
            "form",
            obj(vec![
                ("record", s(&format!("{wins}W {}L", finished.len() - wins))),
                ("over", J::Num(finished.len() as f64)),
                (
                    "meanAges",
                    obj(vec![
                        ("feudal", mean("feudal")),
                        ("castle", mean("castle")),
                        ("imperial", mean("imperial")),
                    ]),
                ),
                ("civs", J::Obj(civ_fields)),
            ]),
        ),
    ]))
}

/// `aoe.now` (`assist.ts` `now`): the reader and the game the `aoe.now`
/// operation reads; in a game the brief (reads/brief.rs), between games
/// the reader and the last three games. With `picture`, the
/// newest picture of the game after the text.
fn now<'a>(ctx: &'a Context, args: J, _write: bool) -> Run<'a> {
    Box::pin(async move {
        let since = match get(&args, "since") {
            Some(J::Num(n)) => Some(*n),
            _ => None,
        };
        let window = match get(&args, "window") {
            Some(J::Num(n)) => *n,
            _ => 60.0,
        };
        let live = value(ctx, "aoe.now", serde_json::Value::Null).await?;
        let m = reader(&live)?;
        // assist.ts takes the picture first, and a failed cut fails the call.
        let shot = match (text(get(&args, "picture")), m.and_then(id_of)) {
            (Some(view), Some(id)) => shot(&id, &view, None).await?,
            _ => None,
        };
        let Some(m) = m else {
            return Ok(picture::reply(&obj(vec![(
                "state",
                s("No machine has reported Age of Empires. The agent (0.35 or later) on the Mac or Windows PC finds the game by itself."),
            )]), shot.as_ref()));
        };
        let game = get(&live, "game").filter(|g| **g != J::Null);
        let data = match game {
            Some(game) if truthy(get(game, "live")) => {
                let J::Obj(mut f) = brief::now(ctx.feeds.as_deref(), game, since, window).await?
                else {
                    return Err(OpError::Failed);
                };
                if let Some(name) = get(m, "name") {
                    put(&mut f, s16("machine"), name.clone());
                }
                J::Obj(f)
            }
            _ => {
                let read = value(ctx, "aoe.history", serde_json::Value::Null).await?;
                let h = history_of(&read, 3.0)?;
                let mut reader = vec![];
                for (key, from) in [
                    ("machine", "name"),
                    ("recordingsFound", "found"),
                    ("recordings", "recordings"),
                ] {
                    if let Some(v) = get(m, from) {
                        put(&mut reader, s16(key), v.clone());
                    }
                }
                if let Some(error) = get(m, "error").filter(|e| **e != J::Null) {
                    put(&mut reader, s16("error"), error.clone());
                }
                obj(vec![
                    ("state", s("not in a game")),
                    ("reader", J::Obj(reader)),
                    ("lastGames", get(&h, "games").cloned().unwrap_or(J::Null)),
                    ("form", get(&h, "form").cloned().unwrap_or(J::Null)),
                ])
            }
        };
        Ok(picture::reply(&data, shot.as_ref()))
    })
}

/// `aoe.match` (`assist.ts` `match`): one kept game's review, or the app's
/// error for a game it does not keep.
fn one<'a>(ctx: &'a Context, args: J, _write: bool) -> Run<'a> {
    Box::pin(async move {
        let key = text(get(&args, "key")).ok_or(OpError::Invalid)?;
        Ok(match brief::review_of(ctx.feeds.as_deref(), key).await? {
            Ok(review) => compact(&review),
            Err(message) => Outcome::refuse(message),
        })
    })
}

/// `aoe.name` (`aoe.ts`): the operation the Gaming page's button runs, then
/// what was saved or forgotten, under its label.
fn name<'a>(ctx: &'a Context, args: J, _write: bool) -> Run<'a> {
    Box::pin(async move {
        let kind = text(get(&args, "kind")).ok_or(OpError::Invalid)?;
        let id = match get(&args, "id") {
            Some(J::Num(n)) => *n,
            _ => return Err(OpError::Invalid),
        };
        let name = text(get(&args, "name")).ok_or(OpError::Invalid)?;
        value(ctx, "aoe.name", input(&args)?).await?;
        let label = format!("{kind} {}", number(id));
        let trimmed = name.trim();
        Ok(compact(&if trimmed.is_empty() {
            obj(vec![("forgot", s(&label))])
        } else {
            obj(vec![("saved", obj(vec![(label.as_str(), s(trimmed))]))])
        }))
    })
}

// ── the pictures ────────────────────────────────────────────────────────────

/// `CUTS` (core/aoe/assist.ts): the minimap and the resource bar of the
/// game's default interface; none for `full`.
fn cut(view: &str, w: f64, h: f64) -> Option<Region> {
    match view {
        "minimap" => {
            let side = 0.24 * h;
            Some([1.0 - side / w, 1.0 - side / h, 1.0, 1.0])
        }
        "resources" => Some([0.0, 0.0, (0.8 * h / w).min(1.0), 0.06]),
        _ => None,
    }
}

/// `screen({ view, region })` for the machine `node`.
async fn shot(node: &str, view: &str, region: Option<Region>) -> Result<Option<Shot>, OpError> {
    let Some(shot) = newest(node, "aoe").await else {
        return Ok(None);
    };
    let asked = region.is_some();
    let region = region.or_else(|| cut(view, shot.width, shot.height));
    picture::shot(&shot, region, view, asked).await.map(Some)
}

/// The machine `aoe.now` and `aoe.screen` answer about (assist.ts
/// `reader`): the one playing, else the first.
fn reader(live: &J) -> Result<Option<&J>, OpError> {
    let Some(J::Arr(machines)) = get(live, "machines") else {
        return Err(OpError::Failed);
    };
    Ok(machines
        .iter()
        .find(|x| !matches!(get(x, "playing"), Some(J::Null)))
        .or_else(|| machines.first()))
}

/// The machine's id, as the live read names it.
fn id_of(m: &J) -> Option<String> {
    text(get(m, "id"))
}

/// `aoe.screen`.
fn screen<'a>(ctx: &'a Context, args: J, _write: bool) -> Run<'a> {
    Box::pin(async move {
        let view = view_arg(&args, "view");
        let region = region_arg(&args);
        let live = value(ctx, "aoe.now", serde_json::Value::Null).await?;
        let shot = match reader(&live)?.and_then(id_of) {
            None => None,
            Some(id) => shot(&id, &view, region).await?,
        };
        Ok(match shot {
            None => none_kept(
                "No picture is kept. The agent takes one every 5 seconds while the game is on screen (on a Mac, once Screen Recording is allowed for it).",
            ),
            Some(shot) => picture::reply(&J::Obj(vec![]), Some(&shot)),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `fixtures/history.json`: a kept-games value and what `assist.ts`
    /// `history` answers for it, at three limits, recorded from the app.
    #[test]
    fn history_projects_as_the_app_does() {
        let fixture = parse(include_str!("fixtures/history.json")).unwrap();
        let read = get(&fixture, "read").unwrap();
        let Some(J::Obj(texts)) = get(&fixture, "texts") else {
            panic!()
        };
        for (limit, text) in texts {
            let limit: f64 = String::from_utf16_lossy(limit).parse().unwrap();
            let J::Str(text) = text else { panic!() };
            assert_eq!(
                stringify(Some(&history_of(read, limit).unwrap())),
                String::from_utf16_lossy(text),
                "limit {limit}"
            );
        }
    }

    /// `CUTS` as Node computes them (recorded in node 24).
    #[test]
    fn cuts_are_the_apps() {
        let cases: &[(&str, f64, f64, Region)] = &[
            ("minimap", 1920.0, 1080.0, [0.865, 0.76, 1.0, 1.0]),
            ("resources", 1920.0, 1080.0, [0.0, 0.0, 0.45, 0.06]),
            (
                "minimap",
                3440.0,
                1440.0,
                [0.8995348837209303, 0.76, 1.0, 1.0],
            ),
            (
                "resources",
                3440.0,
                1440.0,
                [0.0, 0.0, 0.33488372093023255, 0.06],
            ),
            ("minimap", 2560.0, 1600.0, [0.85, 0.76, 1.0, 1.0]),
            ("resources", 2560.0, 1600.0, [0.0, 0.0, 0.5, 0.06]),
            ("minimap", 1280.0, 720.0, [0.865, 0.76, 1.0, 1.0]),
            ("resources", 1280.0, 720.0, [0.0, 0.0, 0.45, 0.06]),
            ("minimap", 800.0, 1200.0, [0.64, 0.76, 1.0, 1.0]),
            ("resources", 800.0, 1200.0, [0.0, 0.0, 1.0, 0.06]),
        ];
        for (view, w, h, want) in cases {
            assert_eq!(cut(view, *w, *h).unwrap(), *want, "{view} {w}x{h}");
        }
    }
}
