//! The game pictures the tools send: `league.screen` (host/mcp/league.ts over
//! the assist's `screen`), and the `picture` argument of `league.now`, which
//! is the same shot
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
use super::tools::Run;
use super::{get, Outcome};

/// core/league/assist.ts `SETTINGS`: the client's game settings, its HUD
/// among them.
const SETTINGS: &str = "/lol-game-settings/v1/game-settings";

/// `screenSince(node, null, game)`: the machine's newest picture of `game`
/// (`game` for League, an integration's id).
pub(crate) async fn newest(node: &str, game: &str) -> Option<Screen> {
    seen()
        .await
        .screens
        .remove(node)
        .filter(|s| s.window == game)
}

/// A `region` argument: four fractions (the schema holds them to 0..1).
pub(crate) fn region_arg(args: &J) -> Option<Region> {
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
pub(crate) fn view_arg(args: &J, key: &str) -> String {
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

pub(crate) fn none_kept(state: &str) -> Outcome {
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
