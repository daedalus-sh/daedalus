//! Decode the legacy machine and session operations into the controller's
//! existing typed IPC requests for offline comparison. No transport here.
//! Roles, ownership and machine-local consent must still be checked at
//! execution. An IPC request is neither a grant nor an idempotency key.
//!
//! The app checks what Node checks (server/nodes.ts, server/claude.ts,
//! core/nodes.ts `sendNodeCommand`) and no more: whether the machine is
//! approved, connected and speaks the verb is the registry's to refuse at
//! delivery (link/registry.rs), as it is under Node. The write turns
//! (docs/daedalus-1.0/history/6-rust/check-write-turns.sh) hold the two to
//! the same requests.
use super::decisions::Step;
use crate::{
    api::wire::{
        valid_node_id, ActionQuery, ApiRequest, ClaudeSession, ControllerRotate, NodeClaudeSession,
        NodeCommand,
    },
    claude::{sessions::check_selector, SessionAction},
};
use serde::Deserialize;
use serde_json::{json, Value};

/// The writes of this file, by id (`claude.action` is a read).
pub const OPERATIONS: &[&str] = &[
    "machine.command",
    "claude.session",
    "claude.restart",
    "nodes.rotate_controller_key",
];

#[derive(Deserialize)]
#[serde(tag = "id", content = "input", deny_unknown_fields)]
pub enum Operation {
    #[serde(rename = "machine.command")]
    Command(NodeCommand),
    #[serde(rename = "claude.action")]
    Action(ActionQuery),
    #[serde(rename = "claude.session")]
    Session {
        node: Option<String>,
        action: SessionAction,
        session: String,
    },
    #[serde(rename = "claude.restart")]
    Restart,
    #[serde(rename = "nodes.rotate_controller_key")]
    Rotate { grace: Grace },
}
#[derive(Deserialize)]
pub enum Grace {
    #[serde(rename = "1d")]
    Day,
    #[serde(rename = "7d")]
    Week,
    #[serde(rename = "30d")]
    Month,
}

/// The machine's row, looked up by the caller (`nodeById`): any state.
pub struct Target<'a> {
    pub id: &'a str,
    /// A phone or tablet (`isLightOs`): it takes no commands from the box.
    pub light: bool,
}

impl Operation {
    /// The input of operation `id` as Node's validator reads it; `Err` is
    /// its refusal (the empty 500). A restart reads no input.
    pub fn decode(id: &str, input: &Value) -> Result<Self, String> {
        let input = if id == "claude.restart" {
            &Value::Null
        } else {
            input
        };
        let op: Self =
            serde_json::from_value(json!({"id": id, "input": input})).map_err(|e| e.to_string())?;
        match &op {
            Self::Command(c) if !valid_node_id(&c.id) => Err("expected a node id".into()),
            Self::Session { node: Some(n), .. } if !valid_node_id(n) => {
                Err("expected a session verb".into())
            }
            _ => Ok(op),
        }
    }

    pub fn plan(self, target: Option<&Target<'_>>) -> Result<ApiRequest, String> {
        Ok(match self {
            Self::Command(c) => {
                let t = target.filter(|t| t.id == c.id).ok_or("No such machine.")?;
                if t.light {
                    return Err("A phone or tablet takes no commands from the server.".into());
                }
                ApiRequest::NodesCommand(c)
            }
            Self::Action(q) => {
                if !valid_node_id(&q.request) {
                    return Err("invalid request id".into());
                }
                if q.node.as_deref().is_some_and(|id| !valid_node_id(id)) {
                    return Err("invalid machine id".into());
                }
                ApiRequest::ActionsGet(q)
            }
            Self::Session {
                node,
                action,
                session,
            } => {
                check_selector(action, &session)?;
                match node {
                    Some(id) => ApiRequest::NodesClaudeSession(NodeClaudeSession {
                        id,
                        action,
                        session,
                    }),
                    None => ApiRequest::ClaudeSession(ClaudeSession {
                        action,
                        id: session,
                    }),
                }
            }
            Self::Restart => ApiRequest::ClaudeRestart,
            Self::Rotate { grace } => ApiRequest::ControllerRotate(ControllerRotate {
                grace_secs: Some(
                    86400
                        * match grace {
                            Grace::Day => 1,
                            Grace::Week => 7,
                            Grace::Month => 30,
                        },
                ),
            }),
        })
    }
}

/// The request as the step the executor takes: the controller's own API,
/// as Node's `controller.call` names it.
pub fn step(request: &ApiRequest) -> Step {
    let (method, params) = match request {
        ApiRequest::NodesCommand(c) => ("nodes.command", json!({"id": c.id, "command": c.command})),
        ApiRequest::NodesClaudeSession(s) => (
            "nodes.claude_session",
            json!({"id": s.id, "action": s.action, "session": s.session}),
        ),
        ApiRequest::ClaudeSession(s) => ("claude.session", json!({"action": s.action, "id": s.id})),
        ApiRequest::ClaudeRestart => ("claude.restart", Value::Null),
        ApiRequest::ControllerRotate(r) => {
            ("controller.rotate", json!({"grace_secs": r.grace_secs}))
        }
        ApiRequest::ActionsGet(q) => ("actions.get", json!({"node": q.node, "request": q.request})),
        _ => unreachable!("no machine operation plans it"),
    };
    Step::Forward { method, params }
}

/// What Node answers once the controller answered: the answer itself, but
/// a rotation's, which the page reads as its fingerprint and when the old
/// key retires (server/nodes.ts `rotateControllerKeyFn`).
pub fn answer(request: &ApiRequest, answer: Value) -> Value {
    match request {
        ApiRequest::ControllerRotate(_) => json!({
            "fingerprint": answer["fingerprint"],
            "retiresAt": answer["rotation"]["retires_at"],
        }),
        _ => answer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    const ID: &str = "0123456789abcdef";
    fn parse(id: &str, input: Value) -> Operation {
        serde_json::from_value(json!({"id":id,"input":input})).unwrap()
    }
    #[test]
    fn a_command_needs_a_row_that_takes_one_and_a_session_verb_goes_to_the_registry() {
        let mut t = Target {
            id: ID,
            light: false,
        };
        let cmd = || {
            parse(
                "machine.command",
                json!({"id":ID,"command":"claude_restart"}),
            )
        };
        let verb = || {
            parse(
                "claude.session",
                json!({"node":ID,"action":"stop","session":"0a1b2c3d"}),
            )
        };
        assert!(matches!(
            cmd().plan(Some(&t)),
            Ok(ApiRequest::NodesCommand(_))
        ));
        assert!(cmd().plan(None).is_err());
        // Whether the machine is approved and connected is the registry's.
        assert!(
            matches!(verb().plan(None),Ok(ApiRequest::NodesClaudeSession(v)) if v.id==ID && v.session=="0a1b2c3d")
        );
        t.light = true;
        assert!(cmd().plan(Some(&t)).is_err());
        t.light = false;
        t.id = "1111111111111111";
        assert!(cmd().plan(Some(&t)).is_err());
        assert!(Operation::decode(
            "machine.command",
            &json!({"id":"0123","command":"claude_restart"})
        )
        .is_err());
        assert!(matches!(
            Operation::decode("claude.restart", &json!({"ignored": true})),
            Ok(Operation::Restart)
        ));
    }
    #[test]
    fn fixed_selectors_and_no_transport_parameters() {
        assert!(matches!(
            parse(
                "claude.session",
                json!({"action":"stop","session":"0a1b2c3d"})
            )
            .plan(None),
            Ok(ApiRequest::ClaudeSession(_))
        ));
        assert!(parse(
            "claude.session",
            json!({"action":"resume","session":"0a1b2c3d"})
        )
        .plan(None)
        .is_err());
        assert!(matches!(
            parse("claude.restart", Value::Null).plan(None),
            Ok(ApiRequest::ClaudeRestart)
        ));
        assert!(
            matches!(parse("claude.action",json!({"request":ID})).plan(None),Ok(ApiRequest::ActionsGet(q)) if q.node.is_none())
        );
        assert!(parse("claude.action", json!({"request":"bad"}))
            .plan(None)
            .is_err());
        for (choice, days) in [("1d", 1), ("7d", 7), ("30d", 30)] {
            assert!(
                matches!(parse("nodes.rotate_controller_key",json!({"grace":choice})).plan(None),Ok(ApiRequest::ControllerRotate(r)) if r.grace_secs==Some(days*86400))
            );
        }
        for bad in [
            json!({"id":"nodes.rotate_controller_key","input":{"grace":"90d"}}),
            json!({"id":"machine.command","input":{"id":ID,"command":"run"}}),
            json!({"id":"claude.session","input":{"action":"stop","session":"0a1b2c3d","path":"private"}}),
            json!({"id":"claude.restart","input":{"node":ID}}),
        ] {
            assert!(serde_json::from_value::<Operation>(bad).is_err());
        }
    }
}
