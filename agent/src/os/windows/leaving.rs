//! Daedalus taken off a Windows computer (remove/): what Windows holds of it.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::time::Duration;

use windows_service::service::{ServiceAccess, ServiceState};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

use super::service::{system_command, RUN_KEY, RUN_VALUE};
use crate::remove::wipe::Why;
use crate::remove::{list, System};
use crate::{SERVICE_NAME, TRAY_EXE};

#[derive(Default)]
pub struct Leaving;

impl System for Leaving {
    fn gone(&mut self, id: &str, _keep: bool) -> Result<(), Why> {
        match id {
            list::JOBS => service().map_err(|e| format!("{e:#}")),
            "registry" => registry(),
            // The window, then the Claude it started: it would start it again.
            list::WINDOW_OPEN => {
                let _ = system_command("taskkill.exe", &["/IM", TRAY_EXE, "/F"]);
                super::jobs::stop_every_users_jobs();
                Ok(())
            }
            _ => Err(format!("nothing here removes {id}")),
        }
        .map_err(Why::Failed)
    }

    fn program(&mut self, file: &Path) -> Option<Result<(), String>> {
        let me = std::fs::canonicalize(std::env::current_exe().ok()?).ok()?;
        (std::fs::canonicalize(file).ok()? == me).then(|| later(file))
    }
}

/// Stopped and deleted. One that is not registered is that already.
fn service() -> anyhow::Result<()> {
    use anyhow::{bail, Context};
    /// ERROR_SERVICE_DOES_NOT_EXIST.
    const NOT_THERE: i32 = 1060;
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .context("opening the Service Control Manager: run this from an administrator shell")?;
    let access = ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE;
    let service = match manager.open_service(SERVICE_NAME, access) {
        Ok(s) => s,
        Err(windows_service::Error::Winapi(e)) if e.raw_os_error() == Some(NOT_THERE) => {
            return Ok(())
        }
        Err(e) => {
            return Err(e).context("opening the service: run this from an administrator shell")
        }
    };
    let stopped = || -> anyhow::Result<bool> {
        Ok(service.query_status()?.current_state == ServiceState::Stopped)
    };
    if !stopped()? {
        let _ = service.stop();
        for _ in 0..80 {
            if stopped()? {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if !stopped()? {
            bail!("the service did not stop");
        }
    }
    service.delete().context("deleting the service")
}

fn registry() -> Result<(), String> {
    let _ = system_command("reg.exe", &["delete", RUN_KEY, "/v", RUN_VALUE, "/f"]);
    match system_command("reg.exe", &["query", RUN_KEY, "/v", RUN_VALUE]) {
        Ok(_) => Err(format!("{RUN_VALUE} is still in {RUN_KEY}")),
        Err(_) => Ok(()),
    }
}

/// The program that runs this cannot remove its own file: Windows' command
/// line does, once this has ended, and then the folder if nothing is in it.
fn later(file: &Path) -> Result<(), String> {
    /// CREATE_NO_WINDOW.
    const HIDDEN: u32 = 0x0800_0000;
    let line = crate::remove::windows_later(&file.display().to_string())
        .ok_or_else(|| format!("{} has a name that is not safe to hand on", file.display()))?;
    let cmd = super::system_tool("cmd.exe").ok_or("no cmd.exe")?;
    let root = file.ancestors().last().unwrap_or(file);
    std::process::Command::new(cmd)
        .raw_arg(line)
        // Not in the folder that is to go.
        .current_dir(root)
        .creation_flags(HIDDEN)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}
