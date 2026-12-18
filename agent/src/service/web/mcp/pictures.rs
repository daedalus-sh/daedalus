//! The game pictures the tools send: `league.screen` and `aoe.screen`
//! (host/mcp/league.ts and aoe.ts over the assists' `screen`), and the
//! `picture` argument of `league.now` and `aoe.now`, which is the same shot
//! with the answer. The cut and the reply are frames/picture.rs's.
//!
//! The JPEG is this crate's encoder's at the app's quality and sampling, so
//! the image block differs from Node's in its bytes: the same rectangle at
//! the same size, encoded by another encoder. The text beside it is the
//! app's, `ageSecs` read at another instant.
use super::super::frames::league_mcp::{self, Machine};
use super::super::frames::picture::{self, Region, Shot};
use super::super::frames::{seen, Screen};
use super::super::operations::{Context, OpError};
use super::super::reports::J;
use super::tools::{value, Run};
use super::{get, Outcome};

/// core/league/assist.ts `SETTINGS`: the client's game settings, its HUD
/// among them.
const SETTINGS: &str = "/lol-game-settings/v1/game-settings";

/// `screenSince(node, null, game)`: the machine's newest picture of `game`
/// (`game` for League, `aoe`).
async fn newest(node: &str, game: &str) -> Option<Screen> {
    seen()
        .await
        .screens
        .remove(node)
        .filter(|s| s.window == game)
}

/// A `region` argument: four fractions (the schema holds them to 0..1).
fn region_arg(args: &J) -> Option<Region> {
    let Some(J::Arr(items)) = get(args, "region") else {
        return None;
    };
    let nums: Vec<f64> = items
        .iter()
        .filter_map(|v| match v {
            J::Num(n) => Some(*n),
            _ => None,
        })
        .collect();
    <[f64; 4]>::try_from(nums).ok()
}

/// A `view` argument, `full` when absent.
fn view_arg(args: &J, key: &str) -> String {
    super::text(get(args, key)).unwrap_or_else(|| "full".into())
}

/// League's `screen({ view, region })` for the machine `m`: none when no
/// picture is kept.
pub(super) async fn league_shot(
    m: &Machine,
    view: &str,
    region: Option<Region>,
) -> Result<Option<Shot>, OpError> {
    let Some(shot) = newest(&m.id, "game").await else {
        return Ok(None);
    };
    let asked = region.is_some();
    let region = match region {
        Some(r) => Some(r),
        None if view == "full" => None,
        None => {
            let hud = get(m.body("lcu", SETTINGS), "HUD").unwrap_or(&J::Null);
            let scale = match get(hud, "MinimapScale") {
                Some(J::Num(n)) => Some(*n),
                _ => None,
            };
            let flipped = matches!(get(hud, "FlipMiniMap"), Some(J::Bool(true)));
            Some(picture::region_of(
                view,
                shot.width,
                shot.height,
                scale,
                flipped,
            ))
        }
    };
    picture::shot(&shot, region, view, asked).await.map(Some)
}

/// AoE's `screen({ view, region })` for the machine `node`.
pub(super) async fn aoe_shot(
    node: &str,
    view: &str,
    region: Option<Region>,
) -> Result<Option<Shot>, OpError> {
    let Some(shot) = newest(node, "aoe").await else {
        return Ok(None);
    };
    let asked = region.is_some();
    let region = region.or_else(|| picture::aoe_cut(view, shot.width, shot.height));
    picture::shot(&shot, region, view, asked).await.map(Some)
}

fn none_kept(state: &str) -> Outcome {
    let key: Vec<u16> = "state".encode_utf16().collect();
    let data = J::Obj(vec![(key, J::Str(state.encode_utf16().collect()))]);
    picture::reply(&data, None)
}

/// `league.screen`.
pub(super) fn league_screen<'a>(_ctx: &'a Context, args: J, _write: bool) -> Run<'a> {
    Box::pin(async move {
        let view = view_arg(&args, "view");
        let region = region_arg(&args);
        let shot = match league_mcp::machine().await? {
            None => None,
            Some(m) => league_shot(&m, &view, region).await?,
        };
        Ok(match shot {
            None => none_kept(
                "No picture is kept. The agent takes one every 5 seconds while a game is on screen.",
            ),
            Some(shot) => picture::reply(&J::Obj(vec![]), Some(&shot)),
        })
    })
}

/// The machine `aoe.now` and `aoe.screen` answer about (assist.ts
/// `reader`): the one playing, else the first.
pub(super) fn aoe_machine(live: &J) -> Result<Option<&J>, OpError> {
    let Some(J::Arr(machines)) = get(live, "machines") else {
        return Err(OpError::Failed);
    };
    Ok(machines
        .iter()
        .find(|x| !matches!(get(x, "playing"), Some(J::Null)))
        .or_else(|| machines.first()))
}

/// The machine's id, as the live read names it.
pub(super) fn aoe_id(m: &J) -> Option<String> {
    super::text(get(m, "id"))
}

/// `aoe.screen`.
pub(super) fn aoe_screen<'a>(ctx: &'a Context, args: J, _write: bool) -> Run<'a> {
    Box::pin(async move {
        let view = view_arg(&args, "view");
        let region = region_arg(&args);
        let live = value(ctx, "aoe.now", serde_json::Value::Null).await?;
        let shot = match aoe_machine(&live)?.and_then(aoe_id) {
            None => None,
            Some(id) => aoe_shot(&id, &view, region).await?,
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
    use crate::service::web::reports::parse;

    #[test]
    fn a_region_is_four_fractions() {
        let args = |t: &str| parse(t).unwrap();
        assert_eq!(
            region_arg(&args(r#"{"region":[0,0.5,1,0.25]}"#)),
            Some([0.0, 0.5, 1.0, 0.25])
        );
        assert_eq!(region_arg(&args(r#"{"view":"hud"}"#)), None);
        assert_eq!(view_arg(&args("{}"), "view"), "full");
        assert_eq!(view_arg(&args(r#"{"view":"hud"}"#), "view"), "hud");
    }

    #[test]
    fn nothing_kept_is_the_apps_state() {
        let out = none_kept("No picture is kept.");
        assert!(!out.error);
        assert!(matches!(
            out.content.as_slice(),
            [super::super::Content::Text(t)] if t == r#"{"state":"No picture is kept."}"#
        ));
    }
}
