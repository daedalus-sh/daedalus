//! track.ts: what changed between two live frames, the purchases and the
//! levels no endpoint lists.
use super::reads::live_summary;
use crate::service::web::integrations::*;

/// One thing the tracker saw happen (lib/league/brief.ts `Change`).
#[derive(Clone, Debug)]
pub(super) struct Change {
    pub(super) t: f64,
    pub(super) text: String,
}
/// A player the tracker has seen: riot id, level and bag.
type Seen = (Vec<u16>, f64, Vec<(f64, f64)>);
/// One machine's game as the tracker follows it.
#[derive(Default)]
pub(super) struct Track {
    t: f64,
    /// By riot id: the level and the bag (id → count, in first-seen order).
    seen: Vec<Seen>,
    log: Vec<Change>,
}
impl Track {
    /// The log, oldest first.
    pub(super) fn log(&self) -> Vec<Change> {
        self.log.clone()
    }
}
const LEVELS: [f64; 3] = [6.0, 11.0, 16.0];
const MAX_LOG: usize = 1_000;

/// `observe(node, body)`: one live frame of a machine. Never fails.
pub(super) fn observe(
    tracks: &mut std::collections::HashMap<String, Track>,
    node: &str,
    body: &str,
) {
    let Some(body) = parse(body).filter(|b| *b != J::Null) else {
        return;
    };
    let Some(live) = live_summary(&body, None) else {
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
                        text: format!("{who} reached level {}", number(level)),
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
