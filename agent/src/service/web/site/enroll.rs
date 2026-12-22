//! The browser's enrollment doors (stream G, 2026-12-21). New joins go through
//! `/api/agent/enroll/{challenge,redeem}`; these three answer the way the app
//! did once enrollment was no longer its own:
//!
//! - `enroll.enroll_page` answers only the document load of `/agent/enroll`.
//!   Every request the operation route sees is a fetch, refused as `invalid`
//!   before anything is read.
//! - `enroll.confirm_enroll` and `nodes.add_phone`: where no phone's tunnel can
//!   be made (`DAEDALUS_CONTROLLER_CAN_PAIR`, which wg-easy.nix sets) the box
//!   cannot make tunnels; elsewhere enrollment is paused.
use super::super::operations::{ignored, Context, OpError};
use super::{raw_text, Boxed};
use serde_json::Value;

// ── enroll.enroll_page ──────────────────────────────────────────────────────

/// `enrollPage` for a request whose path is not `/agent/enroll`.
pub(in crate::service::web) fn enroll_page_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(input);
        raw_text(PAGE_ELSEWHERE.into())
    })
}
const PAGE_ELSEWHERE: &str =
    r#"{"kind":"invalid","reason":"this page loads only as a page of its own"}"#;

// ── enroll.confirm_enroll, nodes.add_phone ──────────────────────────────────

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

/// `confirmEnrollFn`: `{ token }` of at most 64 UTF-16 units (an object,
/// other members ignored), or the app's 500, before anything else.
pub(in crate::service::web) fn confirm_enroll_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        match input.as_object().and_then(|o| o.get("token")) {
            Some(Value::String(s)) if s.encode_utf16().count() <= 64 => {}
            _ => return Err(OpError::Invalid),
        }
        raw_text(confirm_answer(configured()).into())
    })
}
fn confirm_answer(tunnels: bool) -> &'static str {
    if tunnels {
        PAUSED
    } else {
        r#"{"ok":false,"reason":"This box cannot make tunnels yet.","retry":true}"#
    }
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
    use serde_json::json;

    fn ctx() -> Context {
        Context {
            export: None,
            zoneinfo: "/etc/zoneinfo".into(),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        }
    }

    #[tokio::test]
    async fn the_page_is_refused_to_a_fetch() {
        for input in [Value::Null, json!({"a": 1})] {
            assert_eq!(
                enroll_page_entry(&ctx(), input).await.unwrap().get(),
                r#"{"kind":"invalid","reason":"this page loads only as a page of its own"}"#
            );
        }
    }

    #[test]
    fn a_box_with_tunnels_says_paused_and_one_without_says_so() {
        assert!(tunnels(Some("1")));
        assert!(!tunnels(Some("0")) && !tunnels(None));
        for answer in [confirm_answer(true), add_phone_answer(true)] {
            assert_eq!(answer, r#"{"ok":false,"reason":"Enrollment is paused"}"#);
        }
        assert_eq!(
            confirm_answer(false),
            r#"{"ok":false,"reason":"This box cannot make tunnels yet.","retry":true}"#
        );
        assert_eq!(
            add_phone_answer(false),
            r#"{"ok":false,"reason":"This box cannot make tunnels yet."}"#
        );
    }

    #[tokio::test]
    async fn a_token_that_is_no_text_is_the_apps_500() {
        for input in [
            Value::Null,
            json!([]),
            json!({}),
            json!({"token": 1}),
            json!({"token": "x".repeat(65)}),
        ] {
            assert_eq!(
                confirm_enroll_entry(&ctx(), input).await.unwrap_err(),
                OpError::Invalid
            );
        }
    }
}
