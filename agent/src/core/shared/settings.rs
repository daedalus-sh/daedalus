//! The box's policy for this machine, and the settings its user asked the
//! box to change (settings.rs `Book`): one hub, since a policy that lands
//! settles the requests it carries.
//!
//! The policy is held twice: as the box sent it (`raw_policy`, what is kept
//! on disk, so a restart under another `allow` starts from the box's word),
//! and as this machine takes it — masked by config.toml's `allow`
//! (core/allow.rs) — which is what `policy` answers and every part of the
//! agent reads. The commands the link refused are noted here too.

use std::sync::Mutex;
use std::time::Instant;

use crate::core::allow::{Allow, Entry, Refused, View};
use crate::ipc::rpc::{ApiError, ErrorCode};
use crate::link::wire::{Policy, PolicyRequest};
use crate::node::settings::{Asked, Book, Key};
use crate::util::{LockExt, Shutdown};

pub struct SettingsBook {
    /// What the box wants of this machine, as it sent it and as this
    /// machine takes it under `allow`; the config's defaults until the
    /// controller has approved it.
    policy: Mutex<Held>,
    /// config.toml's `allow`; everything until the service sets it.
    allow: Mutex<Allow>,
    /// Commands from the box that `allow` refused (allow.rs `note`).
    refused: Mutex<Vec<Refused>>,
    /// The settings asked for from this machine, on their way or failed.
    book: Mutex<Book>,
    /// Nudged when a request is to be sent: the link wakes.
    stop: Shutdown,
}

/// The box's policy, as sent and as taken (module doc).
struct Held {
    raw: Policy,
    taken: Policy,
    refused: Vec<String>,
}

impl Held {
    fn of(raw: Policy, allow: &Allow) -> Self {
        let (taken, refused) = allow.mask(&raw);
        Self {
            raw,
            taken,
            refused,
        }
    }
}

/// The `allow` entry a setting the machine's user asks for turns on.
fn entry_of(key: Key) -> Option<Entry> {
    match key {
        Key::AwakeHold => Some(Entry::Awake),
        Key::ClaudeRemoteControl => Some(Entry::RemoteControl),
        Key::Santree => Some(Entry::Santree),
    }
}

impl SettingsBook {
    pub fn new(policy: Policy, stop: Shutdown) -> Self {
        Self {
            policy: Mutex::new(Held::of(policy, &Allow::all())),
            allow: Mutex::new(Allow::all()),
            refused: Mutex::default(),
            book: Mutex::default(),
            stop,
        }
    }

    /// config.toml's `allow`, as the service read it: the policy held is
    /// taken again under it.
    /// Both under the policy's lock, as `set_policy` reads it: a policy that
    /// arrives meanwhile is masked by the new list or not kept before it.
    pub fn set_allow(&self, allow: Allow) {
        let mut held = self.policy.lock_ok();
        *held = Held::of(held.raw.clone(), &allow);
        if !held.refused.is_empty() {
            tracing::warn!(refused = ?held.refused, "allow: the server's policy asks for what this machine refuses");
        }
        *self.allow.lock_ok() = allow;
    }

    pub fn allow(&self) -> Allow {
        self.allow.lock_ok().clone()
    }

    /// The policy as this machine takes it: what every part of it reads.
    pub fn policy(&self) -> Policy {
        self.policy.lock_ok().taken.clone()
    }

    /// The policy as the box sent it: what is kept on disk.
    pub fn raw_policy(&self) -> Policy {
        self.policy.lock_ok().raw.clone()
    }

    /// The box's decision, from the controller. Returns whether it changed
    /// as the box sent it, so a change `allow` hides is still kept.
    pub fn set_policy(&self, p: Policy) -> bool {
        let (changed, taken) = {
            let mut held = self.policy.lock_ok();
            let allow = self.allow();
            let changed = held.raw != p;
            *held = Held::of(p, &allow);
            if changed && !held.refused.is_empty() {
                tracing::warn!(refused = ?held.refused, "allow: the box's policy asks for what this machine refuses");
            }
            (changed, held.taken.clone())
        };
        // A request this policy carries is done (settings.rs).
        self.book.lock_ok().settle(&taken, Instant::now());
        changed
    }

    /// Whether `allow` lets the box have `entry`; when not, the refusal of
    /// `what` (a link method, or a command's instruction) is noted and the
    /// error to answer with is returned.
    pub fn check_allowed(&self, entry: Entry, what: &str) -> Result<(), ApiError> {
        if self.allow.lock_ok().permits(entry) {
            return Ok(());
        }
        tracing::warn!(%entry, what, "allow: refused what the box asked for");
        crate::core::allow::note(
            &mut self.refused.lock_ok(),
            entry,
            what,
            crate::core::state::now_rfc3339(),
        );
        Err(refused_error(entry, what))
    }

    /// `allow` as the status page shows it (allow.rs `View`).
    pub fn allow_view(&self) -> View {
        let allow = self.allow();
        let mut switches = allow.switches();
        if !switches.is_empty() {
            crate::node::checks::on_switches(&mut switches, &crate::os::here());
        }
        View {
            entries: allow.entries(),
            complete: true,
            switches,
            unknown: allow.unknown().to_vec(),
            policy_refused: self.policy.lock_ok().refused.clone(),
            commands_refused: self.refused.lock_ok().clone(),
        }
    }

    /// The machine's user asks for `key` = `value` (`Book::ask`), `linked`
    /// saying whether the box can be asked now; a request to send wakes the
    /// link. Turning on what this machine's `allow` refuses is refused here:
    /// the box could grant it, and the machine would refuse it.
    pub fn ask(&self, key: Key, value: bool, linked: bool) -> Result<Asked, ApiError> {
        if let Some(entry) = entry_of(key).filter(|_| value) {
            if !self.allow.lock_ok().permits(entry) {
                return Err(refused_error(entry, "settings.set"));
            }
        }
        let kept = self.policy();
        let asked = self
            .book
            .lock_ok()
            .ask(key, value, &kept, linked, Instant::now())?;
        if asked == Asked::Sent {
            self.stop.nudge();
        }
        Ok(asked)
    }

    /// The requests to send now, as one, under a fresh id (node/link.rs).
    pub fn take_request(&self) -> Option<(u64, PolicyRequest)> {
        self.book.lock_ok().take_request(Instant::now())
    }

    /// The controller answered settings request `id` (node/link.rs).
    pub fn answered(&self, id: u64, result: Result<(), String>) {
        let kept = self.policy();
        self.book
            .lock_ok()
            .answered(id, result, &kept, Instant::now());
    }

    /// The policy with the requests still pending and the ones that failed,
    /// settled against it first: what the settings view shows.
    pub fn standing(
        &self,
    ) -> (
        Policy,
        Vec<crate::node::settings::PendingView>,
        Vec<crate::node::settings::FailedView>,
    ) {
        let kept = self.policy();
        let mut b = self.book.lock_ok();
        b.settle(&kept, Instant::now());
        (kept, b.pending(), b.failed())
    }
}

fn refused_error(entry: Entry, what: &str) -> ApiError {
    ApiError::new(
        ErrorCode::Refused,
        format!(
            "{what}: not allowed on this computer. Its owner can switch on \"{}\" there: in the \
             Daedalus app under This computer, or with `daedalus-agent allow on {entry}`",
            entry.label()
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> SettingsBook {
        SettingsBook::new(
            Policy {
                runners: crate::link::wire::RunnersPolicy {
                    enabled: true,
                    ..Default::default()
                },
                ..Policy::default()
            },
            Shutdown::new(),
        )
    }

    #[test]
    fn the_policy_is_taken_under_allow_and_kept_as_sent() {
        let b = book();
        assert!(b.policy().runners.enabled && b.policy().claude_remote_control);
        b.set_allow(Allow::of(Some(&["league".to_string()])));
        assert!(!b.policy().runners.enabled && !b.policy().claude_remote_control);
        assert!(b.raw_policy().runners.enabled && b.raw_policy().claude_remote_control);
        assert_eq!(
            b.allow_view().policy_refused,
            ["awake", "remote_control", "runners"]
        );
        // A change only the box sees is still a change: it is kept on disk.
        let mut p = b.raw_policy();
        p.runners.parallel = 3;
        assert!(b.set_policy(p));
        assert!(!b.policy().runners.enabled);
        // And `allow` put back restores the box's word without the link.
        b.set_allow(Allow::all());
        assert_eq!(b.policy().runners.parallel, 3);
        assert!(b.allow_view().policy_refused.is_empty());
    }

    #[test]
    fn a_refused_command_is_answered_and_noted() {
        let b = book();
        assert!(b.check_allowed(Entry::Runners, "runner_start").is_ok());
        b.set_allow(Allow::of(Some(&[])));
        let e = b.check_allowed(Entry::Runners, "runner_start").unwrap_err();
        assert_eq!(e.code, ErrorCode::Refused);
        assert!(e.msg.contains("runners"), "{}", e.msg);
        let v = b.allow_view();
        assert_eq!(v.entries, Some(vec![]));
        assert_eq!(v.commands_refused.len(), 1);
        assert_eq!(v.commands_refused[0].what, "runner_start");
    }

    #[test]
    fn the_machine_cannot_ask_for_what_it_refuses_but_may_turn_it_off() {
        let b = book();
        b.set_allow(Allow::of(Some(&[])));
        let e = b.ask(Key::ClaudeRemoteControl, true, true).unwrap_err();
        assert_eq!(e.code, ErrorCode::Refused);
        assert!(b.ask(Key::Santree, true, true).is_err());
        assert!(b.ask(Key::AwakeHold, true, true).is_err());
        // Off is never refused.
        assert!(b.ask(Key::ClaudeRemoteControl, false, true).is_ok());
        assert!(b.ask(Key::AwakeHold, false, true).is_ok());
    }
}
