//! `nodes.add_phone` from before the phone's own join: where no phone's tunnel
//! can be made (`DAEDALUS_CONTROLLER_CAN_PAIR`, which wg-easy.nix sets) the box
//! cannot make tunnels; elsewhere it is paused.
use super::super::operations::{ignored, Context};
use super::{raw_text, Boxed};
use serde_json::Value;

/// Whether a tunnel can be made on this box.
fn tunnels(can_pair: Option<&str>) -> bool {
    can_pair == Some("1")
}
fn configured() -> bool {
    tunnels(
        std::env::var("DAEDALUS_CONTROLLER_CAN_PAIR")
            .ok()
            .as_deref(),
    )
}

const PAUSED: &str = r#"{"ok":false,"reason":"Enrollment is paused"}"#;

/// `addPhoneFn`: no input read.
pub(in crate::service::web) fn add_phone_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(input);
        raw_text(add_phone_answer(configured()).into())
    })
}
fn add_phone_answer(tunnels: bool) -> &'static str {
    if tunnels {
        PAUSED
    } else {
        r#"{"ok":false,"reason":"This box cannot make tunnels yet."}"#
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_with_tunnels_says_paused_and_one_without_says_so() {
        assert!(tunnels(Some("1")));
        assert!(!tunnels(Some("0")) && !tunnels(None));
        assert_eq!(
            add_phone_answer(true),
            r#"{"ok":false,"reason":"Enrollment is paused"}"#
        );
        assert_eq!(
            add_phone_answer(false),
            r#"{"ok":false,"reason":"This box cannot make tunnels yet."}"#
        );
    }
}
