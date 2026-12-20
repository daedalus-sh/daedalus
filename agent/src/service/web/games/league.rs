//! core/league/ingest.ts, written into the copy: a League frame of a
//! machine into `league_latest`, the current game's row and its frames.
//! Which game a frame belongs to, the diffs against the key's last body
//! with a full one every `FULL_EVERY`, the live game written at most every
//! `LIVE_WRITE_MS`, and the pruning after a game: all as Node does them.
use super::super::reports::J;
use super::diff::diff;
use super::jsonb;
use super::stored;
use super::summary::{game_id_of, game_summary, Sources, CHAMP_SELECT, EOG, GAMEFLOW, SUMMONER};
use super::{at, s16, set, Tables, Write};
use anyhow::{Context, Result};
use daedalus_store::history::Table;
use std::collections::HashMap;

pub(super) const FRAME_GAMES: usize = 3;
pub(super) const GAMES_KEPT: usize = 200;
const FULL_EVERY: u32 = 60;
const LIVE_WRITE_MS: f64 = 10_000.0;

const GAME_PHASES: [&str; 7] = [
    "ChampSelect",
    "GameStart",
    "InProgress",
    "Reconnect",
    "WaitingForStats",
    "PreEndOfGame",
    "EndOfGame",
];

/// One frame as the bus carries it.
pub(super) struct Frame {
    pub kind: String,
    pub key: String,
    pub seq: f64,
    pub at: String,
    pub body: J,
}

struct NodeState {
    /// The keys heard since this process started, with the summoner's body.
    heard: HashMap<(String, String), ()>,
    summoner: Option<J>,
    phase: Option<String>,
    game_id: Option<f64>,
    n: Option<f64>,
    prev: HashMap<(String, String), (J, u32)>,
    live_written_at: f64,
    summary: J,
}

#[derive(Default)]
pub(super) struct League {
    nodes: HashMap<String, NodeState>,
}

/// `/lol-match-history/v1/games/<id>` and `…/game-timelines/<id>`.
fn history_key(key: &str) -> Option<(bool, f64)> {
    let (detail, rest) = if let Some(r) = key.strip_prefix("/lol-match-history/v1/games/") {
        (true, r)
    } else {
        (
            false,
            key.strip_prefix("/lol-match-history/v1/game-timelines/")?,
        )
    };
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((detail, rest.parse().ok()?))
}

fn game_time_of(body: &J) -> Option<f64> {
    match at_path(body, &["gameData", "gameTime"]) {
        Some(J::Num(t)) => Some(*t),
        _ => None,
    }
}

fn at_path<'a>(v: &'a J, path: &[&str]) -> Option<&'a J> {
    let mut here = v;
    for k in path {
        let J::Obj(f) = here else { return None };
        here = at(f, k)?;
    }
    Some(here)
}

fn num(x: f64) -> J {
    J::Num(x)
}

impl League {
    /// `handle(id, f)`, `now` in milliseconds since the epoch.
    pub(super) fn handle(
        &mut self,
        t: &mut dyn Tables,
        id: &str,
        f: Frame,
        now: f64,
    ) -> Result<()> {
        let at_ms = super::super::reports::date_parse(&f.at).context("a frame's time")?;
        let at_ts = jsonb::timestamp(at_ms).context("a frame's time")?;
        let st = self
            .nodes
            .entry(id.to_owned())
            .or_insert_with(|| NodeState {
                heard: HashMap::new(),
                summoner: None,
                phase: None,
                game_id: None,
                n: None,
                prev: HashMap::new(),
                live_written_at: 0.0,
                summary: J::Obj(vec![]),
            });
        let k = (f.kind.clone(), f.key.clone());
        let prev_latest = st.heard.insert(k.clone(), ()).is_some();
        if f.kind == "lcu" && f.key == SUMMONER {
            st.summoner = Some(f.body.clone());
        }

        let live = f.kind == "live";
        if !live || f.body == J::Null || now - st.live_written_at >= LIVE_WRITE_MS {
            let row = J::Obj(vec![
                (s16("node_id"), J::Str(s16(id))),
                (s16("kind"), J::Str(s16(&f.kind))),
                (s16("key"), J::Str(s16(&f.key))),
                (s16("seq"), num(f.seq)),
                (s16("at"), at_ts.clone()),
                (s16("body"), f.body.clone()),
            ]);
            t.write(vec![Write::put(Table::LeagueLatest, row)])?;
        }

        if f.kind == "client" {
            st.phase = match at_path(&f.body, &["phase"]) {
                Some(J::Str(p)) => Some(String::from_utf16_lossy(p)),
                _ => None,
            };
            return Ok(());
        }

        // A game's full record or timeline from the match history.
        if let Some((detail, game_id)) = (f.kind == "lcu")
            .then(|| history_key(&f.key))
            .flatten()
            .filter(|_| f.body != J::Null)
        {
            let row = ensure_game(t, game_id, Some(id), None)?;
            let mut cols = vec![];
            if detail {
                let puuid = match st.summoner.as_ref().and_then(|b| at_path(b, &["puuid"])) {
                    Some(J::Str(p)) => Some(p.clone()),
                    _ => None,
                };
                let summary = game_summary(
                    field(&row, "summary"),
                    Sources {
                        detail: Some(&f.body),
                        puuid: puuid.as_deref(),
                        ..Default::default()
                    },
                );
                cols.push(("detail", f.body.clone()));
                cols.push(("summary", summary));
                if *field(&row, "started_at") == J::Null {
                    if let Some(J::Num(c)) = at_path(&f.body, &["gameCreation"]) {
                        if let Some(ts) = jsonb::timestamp(*c) {
                            cols.push(("started_at", ts));
                        }
                    }
                }
            } else {
                cols.push(("timeline", f.body.clone()));
            }
            return update_game(t, game_id, cols);
        }

        // A newly named game becomes the current one.
        let named = (f.kind == "lcu")
            .then(|| game_id_of(&f.key, &f.body))
            .flatten();
        if let Some(named) = named {
            if Some(named) != st.game_id && (f.key != EOG || st.game_id.is_none()) {
                switch_game(t, st, id, named, &at_ts)?;
            }
            if f.key == EOG && Some(named) != st.game_id {
                // The end of a game that is not the current one.
                let row = ensure_game(t, named, Some(id), None)?;
                let summary = game_summary(
                    field(&row, "summary"),
                    Sources {
                        eog: Some(&f.body),
                        ..Default::default()
                    },
                );
                return update_game(
                    t,
                    named,
                    vec![("eog", f.body.clone()), ("summary", summary)],
                );
            }
        }

        let in_game = st
            .phase
            .as_deref()
            .is_some_and(|p| GAME_PHASES.contains(&p));
        let Some(game_id) = st.game_id else {
            return Ok(());
        };
        if !(in_game || live) {
            return Ok(());
        }

        // The frame, as a diff against the key's last one.
        let n = match st.n {
            Some(n) => n,
            None => t.next_frame(game_id)?,
        };
        st.n = Some(n);
        let before = st.prev.get(&k).cloned();
        let full = before.as_ref().is_none_or(|b| b.1 + 1 >= FULL_EVERY);
        let d = (!full).then(|| diff(&before.as_ref().expect("not full").0, &f.body));
        if d.as_ref().is_some_and(|d| d.is_empty()) && prev_latest {
            return Ok(());
        }
        let game_time = if live {
            game_time_of(&f.body).map_or(J::Null, jsonb::real)
        } else {
            J::Null
        };
        let mut frame = J::Obj(vec![
            (s16("game_id"), num(game_id)),
            (s16("n"), num(n)),
            (s16("at"), at_ts.clone()),
            (s16("kind"), J::Str(s16(&f.kind))),
            (s16("key"), J::Str(s16(&f.key))),
            (s16("game_time"), game_time),
            (s16("full"), J::Bool(full)),
            (
                s16("body"),
                match &d {
                    Some(d) => d.to_j(),
                    None => f.body.clone(),
                },
            ),
        ]);
        // Its stored size, as Postgres would report it (stored.rs): kept
        // with the row, so `league.match` has it while nothing is sent.
        if let Some(bytes) = stored::frame_body_size(&frame) {
            set(&mut frame, "body_bytes", num(bytes));
        }
        // `onConflictDoNothing`: a frame number already kept stays.
        if !t.frame_exists(game_id, n)? {
            t.write(vec![Write::put(Table::LeagueFrames, frame)])?;
        }
        st.n = Some(n + 1.0);
        let since = if full {
            0
        } else {
            before.as_ref().map_or(0, |b| b.1) + 1
        };
        st.prev.insert(k, (f.body.clone(), since));

        // The game's own columns, and what the list shows.
        let mut cols = vec![("frames", num(n + 1.0))];
        if f.key == CHAMP_SELECT && f.body != J::Null {
            cols.push(("champ_select", f.body.clone()));
        }
        if f.key == GAMEFLOW && f.body != J::Null {
            cols.push(("session", f.body.clone()));
            st.summary = game_summary(
                &st.summary,
                Sources {
                    session: Some(&f.body),
                    ..Default::default()
                },
            );
            cols.push(("summary", st.summary.clone()));
        }
        if f.key == EOG && f.body != J::Null {
            cols.push(("eog", f.body.clone()));
            cols.push(("ended_at", at_ts.clone()));
            st.summary = game_summary(
                &st.summary,
                Sources {
                    eog: Some(&f.body),
                    ..Default::default()
                },
            );
            cols.push(("summary", st.summary.clone()));
        }
        if live {
            if f.body != J::Null {
                if now - st.live_written_at >= LIVE_WRITE_MS {
                    st.live_written_at = now;
                    cols.push(("live", f.body.clone()));
                    st.summary = game_summary(
                        &st.summary,
                        Sources {
                            live: Some(&f.body),
                            ..Default::default()
                        },
                    );
                    cols.push(("summary", st.summary.clone()));
                    if before.is_none() {
                        if let Some(gt) = game_time_of(&f.body) {
                            if let Some(ts) = jsonb::timestamp(at_ms - gt * 1000.0) {
                                cols.push(("started_at", ts));
                            }
                        }
                    }
                }
            } else if let Some((last, _)) = before.as_ref().filter(|b| b.0 != J::Null) {
                // The game ended: what it said last is its final state.
                cols.push(("live", last.clone()));
                cols.push(("ended_at", at_ts.clone()));
                st.summary = game_summary(
                    &st.summary,
                    Sources {
                        live: Some(last),
                        ..Default::default()
                    },
                );
                cols.push(("summary", st.summary.clone()));
            }
        }
        update_game(t, game_id, cols)
    }
}

fn field<'a>(row: &'a J, k: &str) -> &'a J {
    match row {
        J::Obj(f) => at(f, k).unwrap_or(&J::Null),
        _ => &J::Null,
    }
}

/// `switchGame`: the game's row made if new, the state reset, and the
/// tables pruned when a game came before it.
fn switch_game(
    t: &mut dyn Tables,
    st: &mut NodeState,
    id: &str,
    game_id: f64,
    at_ts: &J,
) -> Result<()> {
    let previous = st.game_id;
    let row = ensure_game(t, game_id, Some(id), Some(at_ts.clone()))?;
    st.game_id = Some(game_id);
    st.n = None;
    st.prev.clear();
    st.live_written_at = 0.0;
    st.summary = match field(&row, "summary") {
        J::Null => J::Obj(vec![]),
        s => s.clone(),
    };
    if previous.is_some() {
        let (frames, games) = prune(t, FRAME_GAMES, GAMES_KEPT)?;
        if frames > 0 || games > 0 {
            tracing::info!(
                frames,
                games,
                "league: kept the newest {FRAME_GAMES} games' frames"
            );
        }
    }
    Ok(())
}

/// `ensureGame`: the game's row, made with `node_id` (and `started_at`)
/// when there is none.
fn ensure_game(
    t: &mut dyn Tables,
    game_id: f64,
    node: Option<&str>,
    started: Option<J>,
) -> Result<J> {
    if let Some(row) = t.row(Table::LeagueGames, &key_of_game(game_id))? {
        return Ok(row);
    }
    let row = J::Obj(vec![
        (s16("game_id"), num(game_id)),
        (s16("node_id"), node.map_or(J::Null, |n| J::Str(s16(n)))),
        (s16("started_at"), started.unwrap_or(J::Null)),
        (s16("ended_at"), J::Null),
        (s16("updated_at"), jsonb::now()),
        (s16("summary"), J::Obj(vec![])),
        (s16("champ_select"), J::Null),
        (s16("session"), J::Null),
        (s16("live"), J::Null),
        (s16("eog"), J::Null),
        (s16("detail"), J::Null),
        (s16("timeline"), J::Null),
        (s16("frames"), num(0.0)),
    ]);
    t.write(vec![Write::put(Table::LeagueGames, row.clone())])?;
    Ok(row)
}

pub(super) fn key_of_game(game_id: f64) -> J {
    J::Obj(vec![(s16("game_id"), num(game_id))])
}

/// `updateGame`: the columns and `updated_at` set; a row already pruned
/// stays gone, as an UPDATE of no row.
fn update_game(t: &mut dyn Tables, game_id: f64, cols: Vec<(&str, J)>) -> Result<()> {
    let Some(mut row) = t.row(Table::LeagueGames, &key_of_game(game_id))? else {
        return Ok(());
    };
    for (k, v) in cols {
        set(&mut row, k, v);
    }
    set(&mut row, "updated_at", jsonb::now());
    t.write(vec![Write::put(Table::LeagueGames, row)])
}

/// `prune(frameGames, games)`: frames for the newest `frame_games` games
/// that have any, rows for the newest `games`; answers what went.
pub(super) fn prune(
    t: &mut dyn Tables,
    frame_games: usize,
    games: usize,
) -> Result<(usize, usize)> {
    // (game_id, coalesce(started_at, updated_at), frames), newest first.
    let mut all = t.league_games()?;
    all.sort_by(|a, b| b.1.cmp(&a.1));
    let drop_frames: Vec<f64> = all
        .iter()
        .filter(|g| g.2 > 0.0)
        .skip(frame_games)
        .map(|g| g.0)
        .collect();
    let mut frames = 0;
    let mut writes = vec![];
    if !drop_frames.is_empty() {
        for (game, n) in t.league_frame_keys()? {
            if drop_frames.contains(&game) {
                writes.push(Write::delete(
                    Table::LeagueFrames,
                    J::Obj(vec![(s16("game_id"), num(game)), (s16("n"), num(n))]),
                ));
                frames += 1;
            }
        }
        for game in &drop_frames {
            if let Some(mut row) = t.row(Table::LeagueGames, &key_of_game(*game))? {
                set(&mut row, "frames", num(0.0));
                writes.push(Write::put(Table::LeagueGames, row));
            }
        }
    }
    let mut gone = 0;
    if all.len() >= games {
        let doomed: Vec<f64> = all.iter().skip(games).map(|g| g.0).collect();
        if !doomed.is_empty() {
            // The frames go with their game (ON DELETE CASCADE).
            for (game, n) in t.league_frame_keys()? {
                if doomed.contains(&game) && !drop_frames.contains(&game) {
                    writes.push(Write::delete(
                        Table::LeagueFrames,
                        J::Obj(vec![(s16("game_id"), num(game)), (s16("n"), num(n))]),
                    ));
                }
            }
            for game in doomed {
                writes.push(Write::delete(Table::LeagueGames, key_of_game(game)));
                gone += 1;
            }
        }
    }
    if !writes.is_empty() {
        t.write(writes)?;
    }
    Ok((frames, gone))
}
