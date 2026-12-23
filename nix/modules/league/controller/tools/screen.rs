//! The game's picture, cut to what is asked: `league.screen`, and the
//! `picture` argument of `league.now`.
use super::super::reads::machine::{self, Machine};
use crate::service::web::integrations::*;

/// core/league/assist.ts `SETTINGS`: the client's game settings, its HUD
/// among them.
const SETTINGS: &str = "/lol-game-settings/v1/game-settings";

/// Machine `m`'s newest picture, cut to a view or a region; none when none
/// is kept.
pub(super) async fn shot(
    m: &Machine,
    view: &str,
    region: Option<Region>,
) -> Result<Option<Shot>, OpError> {
    let Some(shot) = newest(&m.id, "league").await else {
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
            Some(region_of(view, shot.width, shot.height, scale, flipped))
        }
    };
    picture::shot(&shot, region, view, asked).await.map(Some)
}

/// `league.screen`.
pub(super) fn tool<'a>(_ctx: &'a Context, args: J, _write: bool) -> Run<'a> {
    Box::pin(async move {
        let view = view_arg(&args, "view");
        let region = region_arg(&args);
        let shot = match machine::machine().await? {
            None => None,
            Some(m) => shot(&m, &view, region).await?,
        };
        Ok(match shot {
            None => none_kept(
                "No picture is kept. The agent takes one every 5 seconds while a game is on screen.",
            ),
            Some(shot) => picture::reply(&J::Obj(vec![]), Some(&shot)),
        })
    })
}

/// picture.ts `regionOf`: where a named view of League's default HUD is.
/// `view` is minimap, hud or anything else (scores).
fn region_of(view: &str, w: f64, h: f64, minimap_scale: Option<f64>, flipped: bool) -> Region {
    if view == "minimap" {
        let side = (0.17 * minimap_scale.unwrap_or(1.0) + 0.05).clamp(0.2, 0.6) * h;
        let fx = side / w;
        return if flipped {
            [0.0, 1.0 - side / h, fx, 1.0]
        } else {
            [1.0 - fx, 1.0 - side / h, 1.0, 1.0]
        };
    }
    if view == "hud" {
        let half = w.min(h * 1.15) / w / 2.0;
        return [0.5 - half, 0.78, 0.5 + half, 1.0];
    }
    let fx = w.min(h * 0.75) / w;
    [1.0 - fx, 0.0, 1.0, 0.32]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A view, the window's size, the HUD's minimap scale and flip, and the
    /// region Node computes.
    type Case = (&'static str, f64, f64, Option<f64>, bool, Region);

    /// `regionOf` as Node computes it (recorded in node 24).
    #[test]
    fn regions_are_the_apps() {
        let cases: &[Case] = include!("../fixtures/regions.in");
        for (view, w, h, scale, flipped, want) in cases {
            let got = region_of(view, *w, *h, *scale, *flipped);
            assert_eq!(got, *want, "{view} {w}x{h} {scale:?} {flipped}");
        }
    }
}
