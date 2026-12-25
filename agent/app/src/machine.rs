//! This computer, for its page: one read of the service's own document, and
//! the fixed list of what the page may ask here.
use daedalus_agent::core::allow::Entry;
use daedalus_agent::core::dashboard::DashboardParams;
use daedalus_agent::core::logring;
use daedalus_agent::ipc::local::{
    call, call_within, AllowParams, ApplyParams, LocalRequest, SwitchParams, DEADLINE,
};
use daedalus_agent::node::settings::{Key, View};
use daedalus_agent::VERSION;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::backing::Ask;
use crate::{os, prefs, App};

const PLATFORM: &str = if cfg!(windows) {
    "windows"
} else if cfg!(target_os = "macos") {
    "macos"
} else {
    "linux"
};

/// The log lines after the ones the page holds; a service that restarted
/// (another `dashboard.service.pid`) counts from 1 again, which the page sees.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct After {
    service: u64,
    own: u64,
}

/// Matches `Computer` in ui/src/lib/client/computer.ts.
pub fn read(app: &App, after: &After) -> Value {
    let asked = LocalRequest::Dashboard(DashboardParams {
        log_after: after.service,
    });
    let answer = if app.smoke {
        serde_json::to_value(daedalus_agent::core::dashboard::sample()).map_err(|e| e.to_string())
    } else {
        call::<Value>(&asked).map_err(|e| e.to_string())
    };
    let (error, dashboard) = match answer {
        Ok(d) => (None, d),
        Err(e) => (Some(e), Value::Null),
    };
    let may_change = serde_json::from_value::<View>(dashboard["status"]["settings"].clone())
        .is_ok_and(|s| crate::model::may_change_here(&s));
    json!({
        "platform": PLATFORM,
        "error": error,
        "switchedOff": error.is_some() && os::service_switched_off(),
        "dashboard": dashboard,
        "mayChange": may_change,
        "controller": app.is_controller(),
        "app": {
            "version": VERSION,
            "usage": daedalus_agent::core::usage::now(),
            "log": logring::after(after.own, logring::KEPT),
        },
        "prefs": app.prefs(),
        "device": app.device.way().map(|w| json!({"host": w.origin.host_str()})),
        "joining": app.device.joining(),
        "boxUrl": app.box_url(),
    })
}

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Asked {
    Set {
        key: Key,
        value: bool,
    },
    CheckUpdates,
    /// Install the release the page showed as ready.
    Update {
        version: String,
    },
    /// "Update automatically", kept on this machine.
    AutoUpdate {
        on: bool,
    },
    /// What the server may have here: one switch of `allow`.
    Allow {
        entry: Entry,
        on: bool,
    },
    UpdateClaude,
    RestartClaude,
    Prefs {
        change: prefs::Change,
    },
    OpenLogs,
    OpenClaudeLog,
    /// The service's document as a file, opened.
    ShowStatus,
    OpenBox {
        path: String,
    },
    OpenUrl {
        url: String,
    },
    /// The report the page put together, saved with the downloads.
    SaveReport {
        data: String,
    },
    OpenLoginItems,
    /// "Reach the box away from home."
    Tunnel,
    /// The machine leaves the box.
    LogOut,
    /// The app and its service leave the machine (a Mac).
    Uninstall,
    /// The box's screens leave this app.
    ForgetDevice,
    /// The box's page that lets this app in, in the browser.
    LetIn {
        tunnel: bool,
    },
    CancelJoin,
    Quit,
}

/// The words to show, if any.
pub fn ask(handle: &tauri::AppHandle, app: &App, a: Asked) -> Result<Option<String>, String> {
    let said = |r: Result<String, _>, not: &str| {
        r.map(Some)
            .map_err(|e: daedalus_agent::ipc::local::CallError| format!("{not}: {e}"))
    };
    match a {
        Asked::Set { key, value } => app.ask(Ask::Set(key, value)),
        Asked::CheckUpdates => app.ask(Ask::CheckUpdates),
        Asked::Update { version } => {
            return said(
                call(&LocalRequest::UpdateApply(ApplyParams { version })),
                "Not updated",
            )
        }
        Asked::AutoUpdate { on } => return switch(&LocalRequest::UpdateAuto(SwitchParams { on })),
        Asked::Allow { entry, on } => {
            // The service of a PC talks to every signed-in user, so there an
            // administrator switches it on (ipc/local/mod.rs).
            #[cfg(windows)]
            if on {
                return crate::elevate::allow_on(entry).map(|()| None);
            }
            return switch(&LocalRequest::AllowSet(AllowParams { entry, on }));
        }
        Asked::UpdateClaude => app.ask(Ask::UpdateClaude),
        Asked::RestartClaude => app.ask(Ask::RestartClaude),
        Asked::Prefs { change } => crate::set_prefs(handle, app, &change)?,
        Asked::OpenLogs => os::open(&logs().to_string_lossy()),
        Asked::OpenClaudeLog => os::open(&logs().join("claude-rc.log").to_string_lossy()),
        Asked::ShowStatus => show_status()?,
        Asked::OpenBox { path } => app.open_box(&path),
        Asked::OpenUrl { url } => os::open_web(&url),
        Asked::SaveReport { data } => {
            return crate::report::save(handle, &data)
                .map(Some)
                .map_err(|e| format!("Not saved: {e:#}"))
        }
        Asked::OpenLoginItems => os::open_login_items(),
        Asked::Tunnel => {
            return said(
                call_within(&LocalRequest::LinkTunnel, DEADLINE),
                "No tunnel",
            )
        }
        Asked::LogOut => {
            return said(
                call_within(&LocalRequest::LinkLeave, DEADLINE),
                "Not logged out",
            )
        }
        Asked::Uninstall => return os::uninstall(),
        Asked::ForgetDevice => app.device.forget()?,
        Asked::LetIn { tunnel } => {
            app.device.expect(tunnel && cfg!(unix));
            let mut to =
                tauri::Url::parse("https://box/computers/manage").expect("a fixed address");
            to.query_pairs_mut()
                .append_pair("app", &daedalus_agent::core::facts::hostname());
            app.open_box(&format!("{}?{}", to.path(), to.query().unwrap_or_default()));
        }
        Asked::CancelJoin => app.device.cancel(),
        Asked::Quit => crate::quit(handle),
    }
    Ok(None)
}

fn switch(asked: &LocalRequest) -> Result<Option<String>, String> {
    call::<Value>(asked)
        .map(|_| None)
        .map_err(|e| format!("Not changed: {e}"))
}

fn logs() -> std::path::PathBuf {
    daedalus_agent::core::paths::user_log_dir()
}

fn show_status() -> Result<(), String> {
    let status = call::<Value>(&LocalRequest::Status).map_err(|e| e.to_string())?;
    let text = serde_json::to_vec_pretty(&status).map_err(|e| e.to_string())?;
    let path = logs().join("status.json");
    std::fs::create_dir_all(logs())
        .map_err(anyhow::Error::from)
        .and_then(|()| {
            Ok(daedalus_agent::util::write_atomic(
                &path,
                &text,
                daedalus_agent::util::Access::Inherit,
            )?)
        })
        .map_err(|e| format!("{e:#}"))?;
    os::open(&path.to_string_lossy());
    Ok(())
}

/// The one box to join, in either of the two texts the box gives: a device's
/// link lets this app in, a pairing line joins the computer itself.
pub fn join(app: &App, text: &str, tunnel: bool) -> Result<Option<String>, String> {
    let text = text.trim();
    if text.starts_with("daedalus://") {
        return app.device.join(text, tunnel && cfg!(unix)).map(|()| None);
    }
    crate::elevate::pair(text).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The release's one version is the agent's; this crate is bumped with it.
    #[test]
    fn the_app_has_the_agents_version() {
        assert_eq!(env!("CARGO_PKG_VERSION"), VERSION);
    }

    #[test]
    fn the_page_asks_from_a_fixed_list() {
        let read = |s: &str| serde_json::from_str::<Asked>(s);
        assert!(matches!(
            read(r#"{"do":"set","key":"awake_hold","value":true}"#),
            Ok(Asked::Set {
                key: Key::AwakeHold,
                value: true
            })
        ));
        assert!(matches!(
            read(r#"{"do":"prefs","change":{"theme":"dark"}}"#),
            Ok(Asked::Prefs { .. })
        ));
        assert!(matches!(
            read(r#"{"do":"allow","entry":"runners","on":true}"#),
            Ok(Asked::Allow {
                entry: Entry::Runners,
                on: true
            })
        ));
        assert!(matches!(read(r#"{"do":"log_out"}"#), Ok(Asked::LogOut)));
        assert!(read(r#"{"do":"allow","entry":"everything","on":true}"#).is_err());
        assert!(read(r#"{"do":"run","path":"/bin/sh"}"#).is_err());
        assert!(read(r#"{"do":"open_box","path":"/","url":"x"}"#).is_err());
    }
}
