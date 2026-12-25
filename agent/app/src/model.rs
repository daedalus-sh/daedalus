//! What the menu says, as pure rows: the header, the switches and the note
//! under them, the updates row.
use daedalus_agent::claude::{ClaudeState, Report};
use daedalus_agent::core::status::StatusDocument;
use daedalus_agent::link::{LinkState, LinkStatus};
use daedalus_agent::node::settings::{Key, Via, View};
use daedalus_agent::DISPLAY_NAME;

/// The hour and minute of a timestamp.
fn clock(ts: &str) -> &str {
    ts.get(11..16).unwrap_or(ts)
}

/// At most `max` characters of `s`, an ellipsis when cut.
fn brief(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The header's dot : AppKit's own status images on a Mac, and
/// a grey one drawn here (`grey_dot`); none on Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Green,
    Amber,
    Red,
    Grey,
}

/// The header: its dot and its line, and whether a click opens Login Items
/// (the service switched off there) rather than Daedalus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub dot: Dot,
    pub text: String,
    pub login_items: bool,
}

/// A session older than this without a new handshake is gone (WireGuard's
/// REJECT_AFTER_TIME); the tunnel's keepalive handshakes every two minutes.
const HANDSHAKE_STALE_SECS: u64 = 180;

/// Whether the machine trusts no box yet.
pub fn logged_out(p: &StatusDocument) -> bool {
    p.controller
        .as_ref()
        .is_some_and(|l| l.state == Some(LinkState::Unpaired))
}

/// A waiting machine's words, with the six digits the owner compares.
fn waiting(l: &LinkStatus) -> String {
    match &l.pairing_code {
        Some(code) => format!("Waiting for approval — {code}"),
        None => "Waiting for approval in Daedalus".into(),
    }
}

/// The header for one read of the page (None: the service did not answer),
/// `switched_off` when Login Items has the service off, and Claude as the
/// session last saw it. Red when the box cannot be reached or refuses this
/// machine, grey when nothing is joined, amber when something wants a look,
/// green otherwise.
pub fn header(
    page: Option<&StatusDocument>,
    switched_off: bool,
    claude: &Report,
    claude_wanted: bool,
) -> Header {
    let h = |dot, text: &str| Header {
        dot,
        text: text.to_string(),
        login_items: false,
    };
    let Some(p) = page else {
        return if switched_off {
            Header {
                login_items: true,
                ..h(Dot::Grey, "The service is off in Login Items")
            }
        } else {
            h(Dot::Red, "The service is not answering")
        };
    };
    if logged_out(p) {
        return h(Dot::Grey, UNJOINED_HEADER);
    }
    if let Some(l) = &p.controller {
        match l.state {
            Some(LinkState::KeyChanged) => return h(Dot::Red, "Your home's key changed — refused"),
            Some(LinkState::Revoked) => return h(Dot::Red, "Revoked by your home"),
            Some(LinkState::Pending) => return h(Dot::Amber, &waiting(l)),
            _ if !l.connected => {
                return match &l.error {
                    Some(e) => h(Dot::Red, &format!("Disconnected — {}", brief(e, 40))),
                    None => h(Dot::Amber, "Connecting…"),
                }
            }
            _ => {}
        }
        if let Some(t) = &l.tunnel {
            if t.error.is_some()
                || t.last_handshake_secs
                    .is_none_or(|s| s >= HANDSHAKE_STALE_SECS)
            {
                return h(Dot::Amber, "VPN handshake is stale");
            }
        }
    }
    if p.restart_pending {
        return h(Dot::Amber, "Update installed — restarting");
    }
    if p.policy.awake_hold && !p.awake_hold {
        return h(Dot::Amber, "Keep awake is not holding");
    }
    if claude_wanted && !matches!(claude.state, ClaudeState::Running | ClaudeState::Starting) {
        return h(Dot::Amber, "Claude remote control is not running");
    }
    if !p.settings.failed.is_empty() {
        return h(Dot::Amber, "A setting was not applied");
    }
    h(Dot::Green, &format!("{DISPLAY_NAME} is connected"))
}

/// The header for a machine that has not joined the box.
const UNJOINED_HEADER: &str = "Not paired — open Daedalus to join";

/// The release kept ready here, for a click to install.
pub fn ready(p: &StatusDocument) -> Option<String> {
    p.update_ready.clone().filter(|_| !p.restart_pending)
}

/// The top-level Updates row: a click installs the release kept ready, where
/// this user may (`may`), and else looks for one.
pub fn update_line(p: &StatusDocument, may: bool) -> String {
    let called = |v: &str| p.state.called(v).to_string();
    if p.restart_pending {
        return "Update installed — restarting".to_string();
    }
    match (
        &p.update_available,
        &p.state.last_update_result,
        &p.state.last_update_check,
    ) {
        (Some(v), _, _) if p.update_ready.as_ref() == Some(v) => {
            if may {
                format!("Update to {}", called(v))
            } else {
                format!("Update {} ready", called(v))
            }
        }
        (Some(v), _, _) => format!("Update {} available", called(v)),
        (None, Some(r), Some(t)) => format!("Updates: {} · {}", brief(r, 32), clock(t)),
        (None, Some(r), None) => format!("Updates: {}", brief(r, 32)),
        _ => "Updates: not checked yet".to_string(),
    }
}

/// One of the switches, as the menu draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    pub text: String,
    pub checked: bool,
    pub enabled: bool,
}

/// `key`'s switch from the settings block : the box's value, or
/// the one on its way; why one did not take; enabled for the operator while
/// the box can be asked.
pub fn switch(key: Key, s: &View, may_change: bool) -> Switch {
    let kept = match key {
        Key::AwakeHold => s.awake_hold,
        Key::ClaudeRemoteControl => s.claude_remote_control,
        Key::Santree => s.santree,
    };
    let label = key.label();
    let pending = s.pending.iter().find(|p| p.key == key);
    let failed = s.failed.iter().find(|f| f.key == key);
    let (text, checked) = match (pending, failed) {
        (Some(p), _) if p.via == Via::Browser => {
            (format!("{label} — confirm in the browser…"), p.want)
        }
        (Some(p), _) => (format!("{label} — sending…"), p.want),
        (None, Some(f)) => (
            format!("{label} — not changed: {}", brief(&f.why, 40)),
            kept,
        ),
        (None, None) => (label.to_string(), kept),
    };
    Switch {
        text,
        checked,
        enabled: may_change && s.linked,
    }
}

/// The row under the switches: who may change them, or why they cannot be
/// changed now; None — no row — when they can, or before the service has
/// answered (the switches are greyed then, and the header says why).
pub fn switches_note(s: Option<&View>, may_change: bool) -> Option<String> {
    let s = s?;
    if !may_change {
        return Some(match &s.operator {
            Some(name) => format!("Only {name} can change these"),
            None => "Only the user who installed the agent can change these".into(),
        });
    }
    if !s.linked {
        return Some("Changes need your home: not connected".into());
    }
    None
}

/// The value a click on `key`'s switch asks for: the other one — except
/// santree while its page waits, which is opened again (santree ON).
pub fn next_value(key: Key, s: &View) -> bool {
    if let Some(p) = s.pending.iter().find(|p| p.key == key) {
        return if p.via == Via::Browser { true } else { !p.want };
    }
    !match key {
        Key::AwakeHold => s.awake_hold,
        Key::ClaudeRemoteControl => s.claude_remote_control,
        Key::Santree => s.santree,
    }
}

/// Whether this user may change the settings: on macOS and Linux the
/// operator the service names (or root); on Windows anyone at the desktop.
pub fn may_change_here(s: &View) -> bool {
    #[cfg(unix)]
    {
        // SAFETY: no arguments; cannot fail.
        let me = unsafe { libc::getuid() };
        me == 0 || s.operator_uid == Some(me)
    }
    #[cfg(windows)]
    {
        let _ = s;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_agent::core::state::State;
    use daedalus_agent::link::wire::Policy;
    use daedalus_agent::link::TunnelStatus;
    use daedalus_agent::node::settings::{FailedView, PendingView};

    #[test]
    fn the_updates_row_says_what_the_updater_is_doing() {
        let checked = StatusDocument {
            state: State {
                last_update_result: Some("up to date".into()),
                last_update_check: Some("2026-09-30T10:00:00Z".into()),
                ..Default::default()
            },
            ..StatusDocument::default()
        };
        assert_eq!(update_line(&checked, true), "Updates: up to date · 10:00");
        let offered = StatusDocument {
            update_available: Some("0.25.1".into()),
            ..StatusDocument::default()
        };
        assert_eq!(update_line(&offered, true), "Update 0.25.1 available");
        let ready = StatusDocument {
            update_available: Some("0.25.1".into()),
            update_ready: Some("0.25.1".into()),
            ..StatusDocument::default()
        };
        assert_eq!(update_line(&ready, true), "Update to 0.25.1");
        // A release that says what people call it is called that; the click
        // still asks for the build.
        let mut named = ready.clone();
        named.state.name_release("0.25.1", Some("0.6"));
        assert_eq!(update_line(&named, true), "Update to 0.6");
        assert_eq!(super::ready(&named).as_deref(), Some("0.25.1"));
        let restarting = StatusDocument {
            restart_pending: true,
            ..StatusDocument::default()
        };
        assert_eq!(
            update_line(&restarting, true),
            "Update installed — restarting"
        );
        assert_eq!(
            update_line(&StatusDocument::default(), true),
            "Updates: not checked yet"
        );
    }

    fn linked_page() -> StatusDocument {
        StatusDocument {
        awake_hold: true,
        policy: Policy {
            awake_hold: true,
            claude_remote_control: true,
            ..Default::default()
        },
        controller: Some(LinkStatus {
            pairing_code: None,
            address: Some("box.lan:7788".into()),
            found_via: None,
            way: None,
            state: Some(LinkState::Approved),
            connected: true,
            since: Some("2026-09-30T09:12:00Z".into()),
            fingerprint:
                "f876:e2c7:1a0b:2c3d:4e5f:6a7b:8c9d:0e1f:2a3b:4c5d:6e7f:8a9b:0c1d:2e3f:4a5b:8029"
                    .into(),
            controller_fingerprint: Some(
                "3a1b:0c9d:1111:2222:3333:4444:5555:6666:7777:8888:9999:aaaa:bbbb:cccc:dddd:77e2"
                    .into(),
            ),
            rotated: None,
            jobs: vec![],
            error: None,
            tunnel: Some(TunnelStatus {
                endpoint: "s2.toscanini.me:51820".into(),
                address: "10.8.0.5".into(),
                last_handshake_secs: Some(42),
                rx_bytes: 12_400_000,
                tx_bytes: 2_200_000,
                ..Default::default()
            }),
        }),
        settings: View {
            linked: true,
            awake_hold: true,
            claude_remote_control: true,
            operator_uid: Some(501),
            operator: Some("santiago".into()),
            ..Default::default()
        },
        ..StatusDocument::default()
    }
    }

    fn running() -> Report {
        Report {
            state: ClaudeState::Running,
            ..Default::default()
        }
    }

    /// One test per header state (module doc), in the order they win.
    #[test]
    fn the_header_has_one_state_for_every_way_things_stand() {
        let ok = linked_page();
        let r = running();
        let h = |p: Option<&StatusDocument>, off: bool, claude: &Report, wanted: bool| {
            let h = header(p, off, claude, wanted);
            (h.dot, h.text)
        };
        assert_eq!(
            h(Some(&ok), false, &r, true),
            (Dot::Green, "Daedalus Agent is connected".into())
        );
        // The service is silent: switched off in Login Items, or not answering.
        let off = header(None, true, &r, true);
        assert_eq!((off.dot, off.login_items), (Dot::Grey, true));
        assert_eq!(off.text, "The service is off in Login Items");
        assert_eq!(
            h(None, false, &r, true),
            (Dot::Red, "The service is not answering".into())
        );
        // Not joined.
        let mut out = linked_page();
        out.controller.as_mut().unwrap().state = Some(LinkState::Unpaired);
        let (dot, text) = h(Some(&out), false, &r, true);
        assert_eq!(dot, Dot::Grey);
        assert_eq!(text, UNJOINED_HEADER);
        // The link's states.
        let with = |f: &dyn Fn(&mut LinkStatus)| {
            let mut p = linked_page();
            f(p.controller.as_mut().unwrap());
            p
        };
        let changed = with(&|l| l.state = Some(LinkState::KeyChanged));
        assert_eq!(
            h(Some(&changed), false, &r, true),
            (Dot::Red, "Your home's key changed — refused".into())
        );
        let revoked = with(&|l| l.state = Some(LinkState::Revoked));
        assert_eq!(h(Some(&revoked), false, &r, true).1, "Revoked by your home");
        let pending = with(&|l| l.state = Some(LinkState::Pending));
        assert_eq!(
            h(Some(&pending), false, &r, true),
            (Dot::Amber, "Waiting for approval in Daedalus".into())
        );
        let digits = with(&|l| {
            l.state = Some(LinkState::Pending);
            l.pairing_code = Some("123 456".into());
        });
        assert_eq!(
            h(Some(&digits), false, &r, true),
            (Dot::Amber, "Waiting for approval — 123 456".into())
        );
        let down = with(&|l| {
            l.connected = false;
            l.state = Some(LinkState::Connecting);
            l.error = Some("connection refused by box.lan:7788 after three tries in a row".into());
        });
        let (dot, text) = h(Some(&down), false, &r, true);
        assert_eq!(dot, Dot::Red);
        assert!(
            text.starts_with("Disconnected — connection refused"),
            "{text}"
        );
        assert!(text.chars().count() <= "Disconnected — ".chars().count() + 40);
        let connecting = with(&|l| {
            l.connected = false;
            l.state = Some(LinkState::Connecting);
        });
        assert_eq!(
            h(Some(&connecting), false, &r, true),
            (Dot::Amber, "Connecting…".into())
        );
        let stale = with(&|l| l.tunnel.as_mut().unwrap().last_handshake_secs = Some(600));
        assert_eq!(h(Some(&stale), false, &r, true).1, "VPN handshake is stale");
        // The machine's own.
        let restarting = StatusDocument {
            restart_pending: true,
            ..linked_page()
        };
        assert_eq!(
            h(Some(&restarting), false, &r, true).1,
            "Update installed — restarting"
        );
        let unheld = StatusDocument {
            awake_hold: false,
            ..linked_page()
        };
        assert_eq!(
            h(Some(&unheld), false, &r, true),
            (Dot::Amber, "Keep awake is not holding".into())
        );
        // Not holding because the box lets it sleep: fine.
        let mut sleeps = unheld;
        sleeps.policy.awake_hold = false;
        assert_eq!(h(Some(&sleeps), false, &r, true).0, Dot::Green);
        let exited = Report {
            state: ClaudeState::Waiting,
            ..Default::default()
        };
        assert_eq!(
            h(Some(&ok), false, &exited, true).1,
            "Claude remote control is not running"
        );
        assert_eq!(h(Some(&ok), false, &exited, false).0, Dot::Green);
        let mut failed = linked_page();
        failed.settings.failed = vec![FailedView {
            key: Key::AwakeHold,
            want: false,
            why: "Daedalus did not apply it".into(),
        }];
        assert_eq!(
            h(Some(&failed), false, &r, true),
            (Dot::Amber, "A setting was not applied".into())
        );
    }

    #[test]
    fn a_switch_shows_the_box_s_value_or_the_one_on_its_way() {
        let base = linked_page().settings;
        let sw = switch(Key::AwakeHold, &base, true);
        assert_eq!(
            sw,
            Switch {
                text: "Keep awake".into(),
                checked: true,
                enabled: true
            }
        );
        assert_eq!(switches_note(Some(&base), true), None);
        assert_eq!(switches_note(None, true), None);
        // On its way: the value asked for.
        let mut s = base.clone();
        s.pending = vec![PendingView {
            key: Key::AwakeHold,
            want: false,
            via: Via::Box,
        }];
        let sw = switch(Key::AwakeHold, &s, true);
        assert_eq!(
            (sw.text.as_str(), sw.checked),
            ("Keep awake — sending…", false)
        );
        // A click while it is on its way asks for the other value again.
        assert!(next_value(Key::AwakeHold, &s));
        // Not taken: the box's value, and why.
        let mut s = base.clone();
        s.failed = vec![FailedView {
            key: Key::ClaudeRemoteControl,
            want: false,
            why: "Daedalus is not listening (the app is down) and more words past forty".into(),
        }];
        let sw = switch(Key::ClaudeRemoteControl, &s, true);
        assert!(sw.checked);
        assert!(
            sw.text
                .starts_with("Claude Remote Control — not changed: Daedalus is not listening"),
            "{}",
            sw.text
        );
        assert!(sw.text.ends_with('…'));
        // santree ON waits on the browser; a click opens the page again.
        let mut s = base.clone();
        s.pending = vec![PendingView {
            key: Key::Santree,
            want: true,
            via: Via::Browser,
        }];
        let sw = switch(Key::Santree, &s, true);
        assert_eq!(
            (sw.text.as_str(), sw.checked),
            (
                "santree on the home computer — confirm in the browser…",
                true
            )
        );
        assert!(next_value(Key::Santree, &s));
        // On: a click sends OFF.
        let on = View {
            santree: true,
            ..base.clone()
        };
        assert!(!next_value(Key::Santree, &on));
        // Someone else at this Mac: read-only, and says whose they are.
        let sw = switch(Key::AwakeHold, &base, false);
        assert!(!sw.enabled);
        assert_eq!(
            switches_note(Some(&base), false).as_deref(),
            Some("Only santiago can change these")
        );
        let nobody = View {
            operator: None,
            ..base.clone()
        };
        assert_eq!(
            switches_note(Some(&nobody), false).as_deref(),
            Some("Only the user who installed the agent can change these")
        );
        // Not linked: disabled, and why.
        let unlinked = View {
            linked: false,
            ..base
        };
        assert!(!switch(Key::AwakeHold, &unlinked, true).enabled);
        assert_eq!(
            switches_note(Some(&unlinked), true).as_deref(),
            Some("Changes need your home: not connected")
        );
    }
}
