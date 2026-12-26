//! This computer, for its page: one read of the service's own document, and
//! the fixed list of what the page may ask here.
use daedalus_agent::core::allow::Entry;
use daedalus_agent::core::dashboard::DashboardParams;
use daedalus_agent::core::home::HomeDoor;
use daedalus_agent::core::logring;
use daedalus_agent::core::status::StatusDocument;
use daedalus_agent::ipc::local::{
    call, call_within, AllowParams, AppParams, ApplyParams, LocalRequest, NetworkParams,
    SwitchParams, DEADLINE,
};
use daedalus_agent::meeting::{
    join::{is_code, AnswerParams, CodeParams, Stage, View as Meet},
    ShowParams,
};
use daedalus_agent::node::containers::RemoveAsk;
use daedalus_agent::node::settings::{Key, View};
use daedalus_agent::remove::Choice;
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
    // Null while it joins nothing.
    let meet = if app.smoke || error.is_some() {
        None
    } else {
        call::<Option<Meet>>(&LocalRequest::JoinView).unwrap_or_default()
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
        "removable": !daedalus_agent::remove::of_the_system(),
        "app": {
            "version": VERSION,
            "usage": daedalus_agent::core::usage::now(),
            "log": logring::after(after.own, logring::KEPT),
        },
        "prefs": app.prefs(),
        "device": app.device.way().map(|w| json!({"host": w.origin.host_str()})),
        "joining": app.device.joining(),
        "meet": meet,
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
    /// One of its apps is open to the home network, or not.
    AppNetwork(NetworkParams),
    /// One of its apps moves to its newer tested version.
    AppUpdate(AppParams),
    /// Which file a tool is here; none forgets the one picked.
    PickTool {
        tool: String,
        #[serde(default)]
        file: Option<std::path::PathBuf>,
    },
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
    /// This computer keeps a home of its own from now on.
    StartHome,
    /// That home's page, in the browser.
    OpenHome,
    /// The machine leaves the box.
    LogOut,
    /// Daedalus leaves this computer: its page showed what goes and asked twice.
    Uninstall {
        choice: Choice,
    },
    /// One of its apps leaves it, or only what that would do (`data` null).
    AppRemove(RemoveAsk),
    /// The box's screens leave this app.
    ForgetDevice,
    /// The box's page that lets this app in, in the browser.
    LetIn {
        tunnel: bool,
    },
    CancelJoin,
    /// Whether the home a code led to is theirs.
    Answer {
        mine: bool,
    },
    /// Both said yes: an administrator makes this computer trust that home.
    FinishJoin,
    /// Stop meeting a home, or put away how it came out.
    EndMeet,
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
        Asked::AppNetwork(p) => return switch(&LocalRequest::FrontNetwork(p)),
        Asked::AppUpdate(p) => return switch(&LocalRequest::ContainersUpdate(p)),
        // The person's own file, in the person's own process.
        Asked::PickTool { tool, file } => {
            use daedalus_agent::tools;
            return tools::pick(&tools::root(), &tool, file.as_deref()).map(|()| None);
        }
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
        Asked::StartHome => {
            return call_within::<Value>(&LocalRequest::HomeStart, DEADLINE)
                .map(|_| None)
                .map_err(|e| format!("Not started: {e}"))
        }
        Asked::OpenHome => {
            let door: HomeDoor = call(&LocalRequest::HomeDoor).map_err(|e| e.to_string())?;
            os::open_home(&door.url);
        }
        Asked::LogOut => {
            return said(
                call_within(&LocalRequest::LinkLeave, DEADLINE),
                "Not logged out",
            )
        }
        Asked::Uninstall { choice } => return crate::elevate::uninstall(choice),
        Asked::AppRemove(a) => return remove_app(a).map(Some),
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
        Asked::Answer { mine } => {
            return switch(&LocalRequest::JoinAnswer(AnswerParams { mine }));
        }
        Asked::FinishJoin => return finish().map(Some),
        Asked::EndMeet => return switch(&LocalRequest::JoinEnd),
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

/// The home's code, to type on another computer or scan with a phone; with no
/// `show`, only whether there can be one. Matches `Shown` in computer.ts.
pub fn code(show: bool) -> Result<Value, String> {
    call_within(&LocalRequest::Code(ShowParams { show }), DEADLINE).map_err(|e| e.to_string())
}

/// What this computer has set up, ours or not, as its service tells it.
pub fn inventory() -> Result<Value, String> {
    call_within(&LocalRequest::Inventory, DEADLINE).map_err(|e| e.to_string())
}

/// What removing Daedalus here would do. `Preview` in the generated types.
pub fn removal(app: &App) -> Result<Value, String> {
    if app.smoke {
        return serde_json::to_value(daedalus_agent::remove::Preview::default())
            .map_err(|e| e.to_string());
    }
    call_within(&LocalRequest::Removal, DEADLINE).map_err(|e| e.to_string())
}

/// Asked, then waited for: a lot of data takes its time.
fn remove_app(a: RemoveAsk) -> Result<String, String> {
    let id: u32 = call(&LocalRequest::ContainersApp(a)).map_err(|e| e.to_string())?;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let status: StatusDocument = call(&LocalRequest::Status).map_err(|e| e.to_string())?;
        let apps = status.containers.ok_or("apps were switched off")?;
        match apps.last.filter(|l| l.id == id && apps.doing.is_none()) {
            Some(l) if l.ok => return Ok(l.said),
            Some(l) => return Err(l.said),
            None if !apps.on => return Err("apps were switched off".into()),
            None => {}
        }
    }
}

/// What the meeting left: the home's key and address, as `pair` takes them.
fn finish() -> Result<String, String> {
    let view: Option<Meet> = call(&LocalRequest::JoinView).map_err(|e| e.to_string())?;
    let home = view
        .filter(|v| v.stage == Stage::Joined)
        .and_then(|v| v.home)
        .ok_or("nothing to finish: enter a new code")?;
    let said = crate::elevate::trust(&home.key, &home.at)?;
    // The service may be starting again under its new key.
    let _ = call::<()>(&LocalRequest::JoinEnd);
    Ok(said)
}

/// The one field, for each text a home gives: its code joins this computer, a
/// device's link lets this app in, a line with a key joins the computer too.
pub fn join(app: &App, text: &str, tunnel: bool) -> Result<Option<String>, String> {
    let text = text.trim();
    if text.starts_with("daedalus://") {
        return app.device.join(text, tunnel && cfg!(unix)).map(|()| None);
    }
    if is_code(text) {
        let code = text.to_string();
        return call::<()>(&LocalRequest::JoinBegin(CodeParams { code }))
            .map(|()| None)
            .map_err(|e| format!("Not joined: {e}"));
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
        assert!(matches!(
            read(r#"{"do":"uninstall","choice":"keep-data"}"#),
            Ok(Asked::Uninstall {
                choice: Choice::KeepData
            })
        ));
        assert!(read(r#"{"do":"uninstall"}"#).is_err());
        assert!(matches!(
            read(r#"{"do":"app_remove","app":"photos","data":true}"#),
            Ok(Asked::AppRemove(RemoveAsk {
                data: Some(true),
                ..
            }))
        ));
        assert!(matches!(
            read(r#"{"do":"answer","mine":true}"#),
            Ok(Asked::Answer { mine: true })
        ));
        assert!(matches!(
            read(r#"{"do":"finish_join"}"#),
            Ok(Asked::FinishJoin)
        ));
        assert!(matches!(read(r#"{"do":"end_meet"}"#), Ok(Asked::EndMeet)));
        assert!(matches!(
            read(r#"{"do":"start_home"}"#),
            Ok(Asked::StartHome)
        ));
        assert!(read(r#"{"do":"allow","entry":"everything","on":true}"#).is_err());
        assert!(read(r#"{"do":"run","path":"/bin/sh"}"#).is_err());
        assert!(read(r#"{"do":"open_box","path":"/","url":"x"}"#).is_err());
    }
}
