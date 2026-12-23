//! What a tools door says of the pictures a machine sends (`<id>.screen`, a
//! `picture` argument). The cut and the reply are frames/picture.rs's.
//!
//! The JPEG is this crate's encoder's at the app's quality and sampling, so
//! the image block differs from Node's in its bytes: the same rectangle at
//! the same size, encoded by another encoder. The text beside it is the
//! app's, `ageSecs` read at another instant.
use super::super::frames::picture::{self, Region};
use super::super::frames::{seen, Screen};
use super::super::reports::J;
use super::{get, Outcome};

/// The machine's newest picture of `game`, an integration's id.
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

pub(crate) fn none_kept(state: &str) -> Outcome {
    let key: Vec<u16> = "state".encode_utf16().collect();
    let data = J::Obj(vec![(key, J::Str(state.encode_utf16().collect()))]);
    picture::reply(&data, None)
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
