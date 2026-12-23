//! What is going on at home this minute (7.7), for the pictures on Home: a
//! game on a computer, a film, people on a game server, and what Daedalus is
//! building, putting live or updating. Each is read from the part that knows
//! it; one that does not answer shows nothing here, and is a matter for the
//! verdict.
use super::activity::{self, ActivityAsk, Happened, HappenedKind, Went};
use super::operations::{ignored, output, Context, OpError, Reply};
use super::runs::{now, Owner, OwnerKind, Ownership};
use super::{daily, deploy, frames, integrations, mcp, verdict};
use daedalus_queries::{service::reader, summary::Summary};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{future::Future, path::PathBuf, pin::Pin};

/// A picture is taken every five seconds: older than this, the game closed.
const SEEN: i64 = 30;
/// Work nobody has closed for this long is not still going.
const GOING: i64 = 2 * 3600;

#[derive(Serialize, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Playing {
    /// Seconds since 1970.
    pub checked_at: i64,
    /// The game first, then films, game servers and work.
    pub now: Vec<Scene>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Scene {
    pub kind: SceneKind,
    pub name: String,
    pub says: String,
    pub owner: Option<Owner>,
    /// When it began, where that is known.
    pub since: Option<i64>,
    /// How far a film is, from 0 to 1.
    pub done: Option<f64>,
    /// A picture of it, as a data URL.
    pub picture: Option<String>,
    /// The computer whose screen shows it: `integrations.screen` has the
    /// picture.
    pub screen: Option<String>,
    /// The version of the picture of an app's own page
    /// (`/api/deploy-shot/<app>?v=`).
    pub page: Option<String>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum SceneKind {
    Game,
    Film,
    /// People on a game server.
    Players,
    Work,
}

// ── one of each ─────────────────────────────────────────────────────────────

fn game(owner: Owner, node: &str, computer: Option<String>) -> Scene {
    Scene {
        kind: SceneKind::Game,
        name: owner.name.clone(),
        says: computer.map_or("On a computer".into(), |c| format!("On {c}")),
        owner: Some(owner),
        since: None,
        done: None,
        picture: None,
        screen: Some(node.into()),
        page: None,
    }
}

/// A film as the modules' reader answers it (`queries/src/service/library.rs`).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Film {
    title: String,
    part: Option<String>,
    device: Option<String>,
    paused: bool,
    done: Option<f64>,
    left: Option<i64>,
    picture: Option<String>,
}

fn film(f: Film, owner: Option<Owner>) -> Scene {
    let left = f.left.map(|s| match (s + 30) / 60 {
        0 => "about to end".into(),
        m if m < 60 => format!("{m} min left"),
        m => format!("{} h {} min left", m / 60, m % 60),
    });
    let state = if f.paused {
        Some("paused".into())
    } else {
        left
    };
    let says: Vec<String> = [f.part, f.device, state].into_iter().flatten().collect();
    Scene {
        kind: SceneKind::Film,
        name: f.title,
        says: says.join(", "),
        owner,
        since: None,
        done: f.done,
        picture: f.picture,
        screen: None,
        page: None,
    }
}

fn players(owner: Owner, count: f64) -> Option<Scene> {
    let n = count as i64;
    (n > 0).then(|| Scene {
        kind: SceneKind::Players,
        name: owner.name.clone(),
        says: format!("{n} {}", if n == 1 { "player" } else { "players" }),
        owner: Some(owner),
        since: None,
        done: None,
        picture: None,
        screen: None,
        page: None,
    })
}

fn work(e: Happened, now: i64) -> Option<Scene> {
    let says = match e.kind {
        HappenedKind::Build => "Building",
        HappenedKind::Deploy => "Going live",
        HappenedKind::Update => "Updating",
        HappenedKind::Restart => "Restarting",
        HappenedKind::Settings | HappenedKind::Computer => return None,
    };
    if e.went != Went::Going || now - e.at > GOING {
        return None;
    }
    let first = e.about.first()?;
    Some(Scene {
        kind: SceneKind::Work,
        name: match e.about.len() {
            1 => first.name.clone(),
            n => format!("{} and {} more", first.name, n - 1),
        },
        says: says.into(),
        owner: first.owner.clone(),
        since: Some(e.at),
        done: None,
        picture: None,
        screen: None,
        page: None,
    })
}

// ── reading ─────────────────────────────────────────────────────────────────

async fn games(ctx: &Context, own: &Ownership, now: i64) -> Vec<Scene> {
    let on = integrations::on();
    let mut shown: Vec<_> = frames::seen()
        .await
        .screens
        .into_iter()
        .filter(|(_, s)| verdict::seconds(&s.at).is_some_and(|at| now - at <= SEEN))
        .filter_map(|(node, s)| {
            let i = on.iter().find(|i| i.id == s.window)?;
            Some((own.named(&format!("module:{}", i.id))?, node))
        })
        .collect();
    if shown.is_empty() {
        return vec![];
    }
    shown.sort();
    let computers = verdict::names(ctx).await;
    shown
        .into_iter()
        .map(|(owner, node)| {
            let computer = computers.get(&node).cloned();
            game(owner, &node, computer)
        })
        .collect()
}
async fn films(own: &Ownership) -> Vec<Scene> {
    let read = async {
        let socket = PathBuf::from(std::env::var_os("DAEDALUS_MODULES_SOCKET")?);
        let reply = daily::inputs::modules::read(&socket, reader::Read::Playing)
            .await
            .ok()?;
        serde_json::from_value::<Vec<Film>>(reply.pointer("/data")?.clone()).ok()
    };
    let owner = own.container("jellyfin");
    let films = read.await.unwrap_or_default();
    films.into_iter().map(|f| film(f, owner.clone())).collect()
}
async fn servers(own: &Ownership) -> Option<Scene> {
    let owner = own.container("minecraft")?;
    let said = mcp::ops::summary(Summary::minecraft(mcp::ops::time()?)).await?;
    players(owner, said.scalar("players")?)
}

/// An app going live shows its page.
fn page(owner: &Owner) -> Option<String> {
    (owner.kind == OwnerKind::App)
        .then(|| deploy::picture_of(&owner.id))
        .flatten()
}

async fn list(ctx: &Context) -> Result<Playing, OpError> {
    let own = Ownership::read(ctx).await.ok_or(OpError::Unavailable)?;
    let at = now();
    let (mut scenes, films, servers, done) = tokio::join!(
        games(ctx, &own, at),
        films(&own),
        servers(&own),
        activity::list(ctx, ActivityAsk::default()),
    );
    scenes.extend(films);
    scenes.extend(servers);
    let work = done.events.into_iter().filter_map(|e| work(e, at));
    scenes.extend(work.map(|s| Scene {
        page: s.owner.as_ref().and_then(page),
        ..s
    }));
    Ok(Playing {
        checked_at: at,
        now: scenes,
    })
}

pub(super) fn list_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        ignored(input);
        output(&list(ctx).await?)
    })
}

#[cfg(test)]
mod tests {
    use super::super::runs::OwnerKind;
    use super::*;
    use serde_json::json;

    fn owner(id: &str) -> Owner {
        Owner {
            kind: OwnerKind::Module,
            id: id.into(),
            name: id.to_uppercase(),
        }
    }

    #[test]
    fn a_film_says_where_and_how_long() {
        let of = |v: Value| film(serde_json::from_value(v).unwrap(), None);
        let on = of(
            json!({"title":"A Trip","part":null,"device":"Living room","paused":false,
            "done":0.5,"left":389,"picture":null}),
        );
        assert_eq!(on.says, "Living room, 6 min left");
        let part = of(
            json!({"title":"A Show","part":"The first","device":null,"paused":true,
            "done":0.1,"left":5400,"picture":null}),
        );
        assert_eq!(part.says, "The first, paused");
    }

    #[test]
    fn an_empty_server_is_nothing() {
        assert_eq!(players(owner("g"), 0.0), None);
        assert_eq!(players(owner("g"), 1.0).unwrap().says, "1 player");
        assert_eq!(players(owner("g"), 2.0).unwrap().says, "2 players");
    }

    #[test]
    fn only_work_still_going_is_shown() {
        let e = |went, at| Happened {
            kind: HappenedKind::Build,
            at,
            ended_at: None,
            server: None,
            says: String::new(),
            went,
            why: None,
            who: None,
            about: vec![activity::About {
                name: "iris".into(),
                owner: None,
                from: None,
                to: None,
            }],
            id: None,
        };
        let shown = work(e(Went::Going, 9_000), 9_060).unwrap();
        assert_eq!(
            (shown.says.as_str(), shown.since),
            ("Building", Some(9_000))
        );
        assert_eq!(work(e(Went::Done, 9_000), 9_060), None);
        assert_eq!(work(e(Went::Going, 0), 9_060), None);
    }
}
