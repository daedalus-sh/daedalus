//! Decode the legacy machine and session operations into the controller's
//! existing typed IPC requests for offline comparison. No transport here.
//! Roles, ownership and machine-local consent must still be checked at
//! execution. An IPC request is neither a grant nor an idempotency key.
use crate::{
    api::wire::{
        valid_node_id, ActionQuery, ApiRequest, ClaudeSession, ControllerRotate, NodeClaudeSession,
        NodeCommand,
    },
    claude::{sessions::check_selector, SessionAction},
};
use serde::Deserialize;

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

/// Looked up by the caller from its approved registry. An offline node may
/// take a queued command. A session verb requires a live agent.
pub struct Target<'a> {
    pub id: &'a str,
    pub approved: bool,
    pub light: bool,
    pub connected: bool,
}

impl Operation {
    pub fn plan(self, target: Option<&Target<'_>>) -> Result<ApiRequest, String> {
        let check = |id: &str, live: bool| {
            if valid_node_id(id)
                && target
                    .is_some_and(|t| t.id == id && t.approved && !t.light && (!live || t.connected))
            {
                Ok(())
            } else {
                Err("machine unavailable".to_string())
            }
        };
        Ok(match self {
            Self::Command(c) => {
                check(&c.id, false)?;
                ApiRequest::NodesCommand(c)
            }
            Self::Action(q) => {
                if !valid_node_id(&q.request) {
                    return Err("invalid request id".into());
                }
                if let Some(id) = &q.node {
                    check(id, false)?;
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
                    Some(id) => {
                        check(&id, true)?;
                        ApiRequest::NodesClaudeSession(NodeClaudeSession {
                            id,
                            action,
                            session,
                        })
                    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    const ID: &str = "0123456789abcdef";
    fn parse(id: &str, input: Value) -> Operation {
        serde_json::from_value(json!({"id":id,"input":input})).unwrap()
    }
    #[test]
    fn command_can_wait_but_an_offline_session_never_runs_locally() {
        let mut t = Target {
            id: ID,
            approved: true,
            light: false,
            connected: false,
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
        assert!(verb().plan(Some(&t)).is_err());
        t.connected = true;
        assert!(
            matches!(verb().plan(Some(&t)),Ok(ApiRequest::NodesClaudeSession(v)) if v.id==ID && v.session=="0a1b2c3d")
        );
        t.light = true;
        assert!(cmd().plan(Some(&t)).is_err());
        t.light = false;
        t.approved = false;
        assert!(verb().plan(Some(&t)).is_err());
        t.approved = true;
        t.id = "1111111111111111";
        assert!(cmd().plan(Some(&t)).is_err());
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
