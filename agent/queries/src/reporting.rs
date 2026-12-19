//! Only the build reporter can request these GitHub writes. There is no
//! general-purpose HTTP operation or arbitrary JSON body on this socket.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
pub const FRAME: usize = 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub repository: i64,
    pub app: i64,
    pub build: String,
    pub sha: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Action {
    Check {
        id: Option<i64>,
        start: String,
        end: Option<String>,
        conclusion: Option<String>,
        details: Option<String>,
        title: String,
        summary: String,
        text: Option<String>,
    },
    Deployment {
        description: String,
    },
    Status {
        deployment: i64,
        state: String,
        description: String,
        log: Option<String>,
        environment: Option<String>,
    },
}

/// Small durable reconciliation keys. In particular, the ledger never copies
/// the build's log tail or summary to its request journal.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Probe {
    Check {
        id: Option<i64>,
        title_hash: String,
        conclusion: Option<String>,
    },
    Deployment,
    Status {
        deployment: i64,
        state: String,
        description: String,
        log: Option<String>,
    },
}
impl Action {
    pub fn probe(&self) -> Probe {
        match self {
            Self::Check {
                id,
                title,
                conclusion,
                ..
            } => Probe::Check {
                id: *id,
                title_hash: format!("{:x}", Sha256::digest(title)),
                conclusion: conclusion.clone(),
            },
            Self::Deployment { .. } => Probe::Deployment,
            Self::Status {
                deployment,
                state,
                description,
                log,
                ..
            } => Probe::Status {
                deployment: *deployment,
                state: state.clone(),
                description: description.clone(),
                log: log.clone(),
            },
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Ask {
    Send(Target, Action),
    Find(Target, Probe),
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub enum Reply {
    Posted(i64),
    Refused(u16),
    Blocked(u64),
    Unavailable,
    Unknown,
}

fn url(s: &Option<String>) -> bool {
    s.as_deref().is_none_or(|v| {
        v.starts_with("https://")
            && v.len() <= 2048
            && v[8..]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._/".contains(&b))
    })
}
impl Ask {
    pub fn target(&self) -> &Target {
        match self {
            Self::Send(t, _) | Self::Find(t, _) => t,
        }
    }
    pub fn valid(&self) -> bool {
        let t = self.target();
        t.repository > 0
            && t.app > 0
            && t.sha.len() == 40
            && t.sha
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
            && (1..=64).contains(&t.build.len())
            && t.build.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
            && match self {
                Self::Send(
                    _,
                    Action::Check {
                        id,
                        start,
                        end,
                        conclusion,
                        details,
                        title,
                        summary,
                        text,
                    },
                ) => {
                    id.is_none_or(|n| n > 0)
                        && chrono::DateTime::parse_from_rfc3339(start).is_ok()
                        && end.is_some() == conclusion.is_some()
                        && end
                            .as_ref()
                            .is_none_or(|s| chrono::DateTime::parse_from_rfc3339(s).is_ok())
                        && matches!(
                            conclusion.as_deref(),
                            None | Some("success" | "failure" | "cancelled")
                        )
                        && url(details)
                        && (1..=200).contains(&title.encode_utf16().count())
                        && (1..=65535).contains(&summary.len())
                        && text.as_ref().is_none_or(|s| s.len() <= 65535)
                }
                Self::Send(_, Action::Deployment { description }) => {
                    description.encode_utf16().count() <= 140
                }
                Self::Send(
                    _,
                    Action::Status {
                        deployment,
                        state,
                        description,
                        log,
                        environment,
                    },
                ) => {
                    *deployment > 0
                        && matches!(
                            state.as_str(),
                            "in_progress" | "success" | "failure" | "inactive" | "error"
                        )
                        && description.encode_utf16().count() <= 140
                        && url(log)
                        && url(environment)
                }
                Self::Find(_, Probe::Check { id, .. }) => id.is_none_or(|n| n > 0),
                Self::Find(_, Probe::Status { deployment, .. }) => *deployment > 0,
                Self::Find(_, Probe::Deployment) => true,
            }
    }
}

/// Separate, single-use manifest exchange. This request cannot name a URL,
/// set a header, attach a grant or submit an arbitrary body. Never log frames.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestCode {
    pub github_app_code: String,
}
impl ManifestCode {
    pub fn valid(&self) -> bool {
        let code = &self.github_app_code;
        (1..=128).contains(&code.len())
            && code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    }
}

/// Only the transient, newly minted credentials go through this channel,
/// directly to the controller's encrypt-only handler. Never a stored key.
#[derive(Serialize, Deserialize)]
pub enum ManifestReply {
    Converted(serde_json::Value),
    Refused(u16),
    Timeout,
    Unreadable,
}
