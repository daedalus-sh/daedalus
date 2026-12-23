//! What the box takes of the integrations' messages (`IntegrationMessage`),
//! in one place: the id is one this build knows, the machine was asked for
//! it (which holds "the module is on" and "this machine is chosen"), the
//! machine is within its rate, the version and the size are the link's, and
//! the body is what the integration says it is. Anything else is dropped.

use std::time::Instant;

use crate::api::wire::{ApiEvent, NodeIntegration, NodeScreen};
use crate::link::wire::{IntegrationMessage, Policy, ScreenPart};

/// Messages one machine may send at once, and each second after that: a
/// reader's whole queue twice, and well over what a game sends.
const BURST: f64 = 2048.0;
const PER_SECOND: f64 = 100.0;

/// One machine's allowance, over all its integrations.
#[derive(Debug)]
pub struct Rate {
    left: f64,
    at: Instant,
}

impl Default for Rate {
    fn default() -> Self {
        Self {
            left: BURST,
            at: Instant::now(),
        }
    }
}

impl Rate {
    fn take(&mut self, now: Instant) -> bool {
        let gone = now.saturating_duration_since(self.at).as_secs_f64();
        self.left = (self.left + gone * PER_SECOND).min(BURST);
        self.at = now;
        let ok = self.left >= 1.0;
        if ok {
            self.left -= 1.0;
        }
        ok
    }
}

/// `m` from machine `node`, which was sent `policy`: the event to publish,
/// or why it is dropped.
pub fn accept(
    node: &str,
    policy: Option<&Policy>,
    rate: &mut Rate,
    now: Instant,
    m: IntegrationMessage,
) -> Result<ApiEvent, String> {
    let i = super::find(&m.integration).ok_or("an integration this controller does not know")?;
    if !policy.is_some_and(|p| p.integrations.iter().any(|id| id == i.id)) {
        return Err(format!("{} is off for this machine", i.id));
    }
    if !rate.take(now) {
        return Err("too many messages".into());
    }
    m.check(i.declared().agent.protocol)?;
    if let Some(part) = m.body.get("picture") {
        let part: ScreenPart = serde_json::from_value(part.clone()).map_err(|e| e.to_string())?;
        part.check()?;
        if i.reader.window.is_none() || part.window != i.id {
            return Err("a picture of another window".into());
        }
        return Ok(ApiEvent::NodesScreen(NodeScreen {
            id: node.to_string(),
            part,
        }));
    }
    (i.controller.check)(&m.body)?;
    Ok(ApiEvent::NodesIntegration(NodeIntegration {
        id: node.to_string(),
        integration: i.id.to_string(),
        body: m.body,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrations::sample::ID;
    use serde_json::{json, Value};

    fn message(id: &str, version: u32, body: Value) -> IntegrationMessage {
        IntegrationMessage {
            integration: id.into(),
            version,
            body,
        }
    }
    fn asked(ids: &[&str]) -> Policy {
        Policy {
            integrations: ids.iter().map(|s| s.to_string()).collect(),
            ..Policy::default()
        }
    }
    fn body() -> Value {
        json!({"key": "k", "n": 1})
    }

    /// The card's proof: off, or not chosen for the machine, nothing of it
    /// is taken; on, it is.
    #[test]
    fn a_message_of_an_integration_that_is_off_is_refused() {
        let now = Instant::now();
        let mut rate = Rate::default();
        let mut take = |p: Option<&Policy>, m| accept("m", p, &mut rate, now, m);
        assert!(take(Some(&asked(&[ID])), message(ID, 1, body())).is_ok());
        for off in [None, Some(&asked(&[])), Some(&asked(&["other"]))] {
            let why = take(off, message(ID, 1, body())).unwrap_err();
            assert_eq!(why, "sample is off for this machine");
        }
        // Whatever the policy says, an id with no folder is unknown.
        assert!(take(Some(&asked(&["x"])), message("x", 1, body())).is_err());
    }

    #[test]
    fn the_version_the_size_and_the_body_are_checked() {
        let now = Instant::now();
        let mut rate = Rate::default();
        let on = asked(&[ID]);
        let mut take = |m| accept("m", Some(&on), &mut rate, now, m);
        assert!(take(message(ID, 2, body())).is_err());
        assert!(take(message(ID, 1, json!({"n": 1}))).is_err());
        let big = "x".repeat(crate::link::wire::MAX_INTEGRATION_BODY);
        assert!(take(message(ID, 1, json!({"key": big}))).is_err());
    }

    #[test]
    fn a_picture_is_of_the_integrations_own_window() {
        let now = Instant::now();
        let mut rate = Rate::default();
        let on = asked(&[ID]);
        let mut take = |window: &str| {
            let part = json!({"id": 1, "part": 0, "parts": 1, "at": "x", "width": 8,
                "height": 8, "window": window, "data": "AAAA"});
            accept(
                "m",
                Some(&on),
                &mut rate,
                now,
                message(ID, 1, json!({"picture": part})),
            )
        };
        assert!(matches!(take(ID), Ok(ApiEvent::NodesScreen(_))));
        assert!(take("other").is_err());
    }

    #[test]
    fn the_rate_is_the_machines() {
        let now = Instant::now();
        let mut rate = Rate {
            left: BURST,
            at: now,
        };
        for _ in 0..BURST as usize {
            assert!(rate.take(now));
        }
        assert!(!rate.take(now));
        assert!(rate.take(now + std::time::Duration::from_secs(1)));
    }
}
