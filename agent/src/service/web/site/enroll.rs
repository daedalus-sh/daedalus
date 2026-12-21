//! The browser's enrollment doors (stream G, 2026-12-21), as the app answers
//! them once enrollment is no longer its own:
//!
//! - `enroll.enroll_page` (server/enroll.ts `fetchEnrollPageFn` →
//!   host/enroll.ts `enrollPage`): the page answers only the document load of
//!   `/agent/enroll`. Every request the dispatch sees is a fetch of
//!   `/api/controller/enroll.enroll_page`, which the app refuses as `invalid`
//!   before anything is read. The page's own load stays the app's server
//!   render, which never goes through the dispatch.
//! - `enroll.confirm_enroll` (`confirmEnrollFn`) and `nodes.add_phone`
//!   (server/nodes.ts `addPhoneFn`): with no wg-easy bound (`WG_EASY_URL` or
//!   `WG_EASY_CREDENTIALS` unset in the app), the box cannot make tunnels;
//!   with it bound, the app's flows run behind the enrollment handoff
//!   (lib/repo/enrollment-handoff.ts `legacy`), which answers `paused` for
//!   any owner but `legacy` (host/legacy-enrollment.ts `enrollmentOwner`).
//!   The controller is handed the app's three settings
//!   (`DAEDALUS_CONTROLLER_WG_EASY_URL`, `…_WG_EASY_CREDENTIALS`,
//!   `…_ENROLLMENT_OWNER`, dispatch.nix) while it serves these. Under the
//!   legacy owner the app's flow writes its own tables: the controller cannot
//!   serve that, refuses (the empty 500), and dispatch.nix refuses `rust` for
//!   these two on such a host.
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

/// The app's view of its enrollment settings.
#[derive(Debug, PartialEq)]
enum Enrollment {
    /// `wgEasy()` is null: no tunnel to make.
    NoTunnels,
    /// A writer other than the app: the handoff answers `paused`.
    Paused,
    /// The app's own flow would run.
    Legacy,
}
/// `env.get` of the app's settings, as the controller was handed them.
fn enrollment(env: impl Fn(&str) -> Option<String>) -> Enrollment {
    // Empty is absent (host/env.ts `inspect`), and a value of the wrong kind
    // reads as unset.
    let bound = |name: &str| env(name).filter(|v| !v.is_empty());
    let url = bound("DAEDALUS_CONTROLLER_WG_EASY_URL").filter(|u| http_url(u));
    let credentials =
        bound("DAEDALUS_CONTROLLER_WG_EASY_CREDENTIALS").filter(|p| p.starts_with('/'));
    if url.is_none() || credentials.is_none() {
        return Enrollment::NoTunnels;
    }
    match bound("DAEDALUS_CONTROLLER_ENROLLMENT_OWNER").as_deref() {
        None | Some("legacy" | "legacy-returned") => Enrollment::Legacy,
        Some(_) => Enrollment::Paused,
    }
}
/// The `url` kind (host/env.ts `urlWith`): an http(s) URL with a host.
fn http_url(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"));
    rest.and_then(|r| r.split(['/', '?', '#']).next())
        .is_some_and(|authority| !authority.is_empty() && !authority.contains(' '))
}
fn configured() -> Enrollment {
    enrollment(|name| std::env::var(name).ok())
}

/// `confirmEnrollFn`: `{ token }` of at most 64 UTF-16 units (an object,
/// other members ignored), or the app's 500, before anything else.
pub(in crate::service::web) fn confirm_enroll_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        match input.as_object().and_then(|o| o.get("token")) {
            Some(Value::String(s)) if s.encode_utf16().count() <= 64 => {}
            _ => return Err(OpError::Invalid),
        }
        raw_text(confirm_answer(configured())?.into())
    })
}
fn confirm_answer(e: Enrollment) -> Result<&'static str, OpError> {
    match e {
        Enrollment::NoTunnels => {
            Ok(r#"{"ok":false,"reason":"This box cannot make tunnels yet.","retry":true}"#)
        }
        Enrollment::Paused => Ok(r#"{"ok":false,"reason":"Enrollment is paused"}"#),
        Enrollment::Legacy => Err(OpError::Failed),
    }
}

/// `addPhoneFn`: no input read.
pub(in crate::service::web) fn add_phone_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(input);
        raw_text(add_phone_answer(configured())?.into())
    })
}
fn add_phone_answer(e: Enrollment) -> Result<&'static str, OpError> {
    match e {
        Enrollment::NoTunnels => Ok(r#"{"ok":false,"reason":"This box cannot make tunnels yet."}"#),
        Enrollment::Paused => Ok(r#"{"ok":false,"reason":"Enrollment is paused"}"#),
        Enrollment::Legacy => Err(OpError::Failed),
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
    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v).to_owned())
        }
    }
    const URL: (&str, &str) = ("DAEDALUS_CONTROLLER_WG_EASY_URL", "http://wg-easy:51821");
    const CREDS: (&str, &str) = (
        "DAEDALUS_CONTROLLER_WG_EASY_CREDENTIALS",
        "/wg-easy/credentials",
    );
    const OWNER: &str = "DAEDALUS_CONTROLLER_ENROLLMENT_OWNER";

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
    fn the_apps_settings_decide_the_answer() {
        assert_eq!(enrollment(env(&[])), Enrollment::NoTunnels);
        assert_eq!(enrollment(env(&[URL])), Enrollment::NoTunnels);
        assert_eq!(
            enrollment(env(&[CREDS, ("DAEDALUS_CONTROLLER_WG_EASY_URL", "")])),
            Enrollment::NoTunnels
        );
        // A value of the wrong kind is unset to the app.
        assert_eq!(
            enrollment(env(&[
                CREDS,
                ("DAEDALUS_CONTROLLER_WG_EASY_URL", "ftp://x")
            ])),
            Enrollment::NoTunnels
        );
        assert_eq!(
            enrollment(env(&[
                URL,
                ("DAEDALUS_CONTROLLER_WG_EASY_CREDENTIALS", "rel/path")
            ])),
            Enrollment::NoTunnels
        );
        assert_eq!(enrollment(env(&[URL, CREDS])), Enrollment::Legacy);
        for owner in ["", "legacy", "legacy-returned"] {
            assert_eq!(
                enrollment(env(&[URL, CREDS, (OWNER, owner)])),
                Enrollment::Legacy
            );
        }
        for owner in ["rust", "paused", "anything"] {
            assert_eq!(
                enrollment(env(&[URL, CREDS, (OWNER, owner)])),
                Enrollment::Paused
            );
        }
    }

    #[test]
    fn confirm_and_add_phone_answer_in_the_apps_words() {
        assert_eq!(
            confirm_answer(Enrollment::NoTunnels).unwrap(),
            r#"{"ok":false,"reason":"This box cannot make tunnels yet.","retry":true}"#
        );
        assert_eq!(
            confirm_answer(Enrollment::Paused).unwrap(),
            r#"{"ok":false,"reason":"Enrollment is paused"}"#
        );
        assert_eq!(
            add_phone_answer(Enrollment::NoTunnels).unwrap(),
            r#"{"ok":false,"reason":"This box cannot make tunnels yet."}"#
        );
        assert_eq!(
            add_phone_answer(Enrollment::Paused).unwrap(),
            r#"{"ok":false,"reason":"Enrollment is paused"}"#
        );
        // The app's own flow is not the controller's to run.
        assert_eq!(confirm_answer(Enrollment::Legacy), Err(OpError::Failed));
        assert_eq!(add_phone_answer(Enrollment::Legacy), Err(OpError::Failed));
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
