//! Windows: one app per session (a named mutex), Explorer as the opener,
//! and UAC's prompt.
use std::time::Duration;

use anyhow::Result;
use tauri::menu::Menu;
use tauri::{AppHandle, Wry};

/// Whether to go on, and with the window: None when another runs. An update
/// starts this one while the old is still leaving, so it is waited out.
pub fn begin() -> Result<Option<bool>> {
    let window = std::env::args().any(|a| a == super::WINDOW_ARG);
    if window && !claim(1) {
        crate::doorbell::ring();
        return Ok(None);
    }
    Ok((window || claim(40)).then_some(window))
}

/// The mutex, for the life of the process, tried `tries` times a quarter
/// second apart.
fn claim(tries: usize) -> bool {
    use windows::core::w;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    for i in 0..tries {
        // SAFETY: plain Win32 calls; on success the handle is intentionally
        // leaked so the mutex outlives this function and is released when
        // the process ends. A losing attempt closes its handle so the
        // winner's mutex is not kept alive by us.
        unsafe {
            let h = CreateMutexW(None, false, w!("Local\\daedalus-agent-tray"));
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return true;
            }
            if let Ok(h) = h {
                let _ = CloseHandle(h);
            }
        }
        if i + 1 < tries {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    false
}

/// The system draws the window's own frame here.
pub fn check_window(_: &AppHandle) -> Result<()> {
    Ok(())
}

pub fn has_tray() -> bool {
    true
}

/// Explorer hands an address to the browser, and needs no console.
pub fn open(target: &str) {
    let _ = std::process::Command::new("explorer.exe")
        .arg(target)
        .spawn();
}

/// This program again from its path: a newer file by then, and nothing else
/// starts it until the next logon.
pub fn relaunch() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).spawn();
    }
}

pub fn quitting() {}
pub fn has_window(_: &AppHandle, _: bool) {}
pub fn open_login_items() {}
pub fn service_switched_off() -> bool {
    false
}

/// No menu bar: the window's page has it all.
pub fn app_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    Menu::new(app)
}

/// The agent's `uninstall` as an administrator, whose words cannot be read
/// from here.
pub fn uninstall(exe: &std::path::Path, args: &[String]) -> Result<Option<String>, String> {
    let by_hand = "In an administrator PowerShell:\n  daedalus-agent uninstall";
    run_elevated(exe, args, by_hand).map(|()| None)
}

/// Run `pair` as an administrator behind UAC: `ShellExecuteExW` with the
/// verb `runas` on the agent binary, its window hidden, waited for, and
/// judged by its exit code (an elevated process's output cannot be read
/// from here). The parameters are the checked arguments, quoted as
/// `CommandLineToArgvW` reads them.
pub fn pair_elevated(
    exe: &std::path::Path,
    args: &[String],
    p: &daedalus_agent::node::pair::Pairing,
) -> Result<String, String> {
    let by_hand = format!(
        "In an administrator PowerShell:\n  {}",
        daedalus_agent::node::pair::command_line(&p.pin, p.controller.as_deref())
    );
    run_elevated(exe, args, &by_hand)?;
    Ok(format!(
        "paired: this computer trusts {} and connects now",
        p.pin
    ))
}

/// One verb of the agent's binary as an administrator (above); `by_hand` says
/// how to run it without this window.
pub fn run_elevated(exe: &std::path::Path, args: &[String], by_hand: &str) -> Result<(), String> {
    let verb = args.first().map_or("", String::as_str);
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
    use windows::Win32::System::Com::{
        CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(crate::elevate::windows_parameters(args));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` is sized and filled as the call documents; the wide
    // strings it points at outlive the call. COM is initialised on this
    // thread (the pairing thread) as ShellExecuteEx asks; a second
    // initialisation is harmless.
    let started = unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        ShellExecuteExW(&mut info)
    };
    if let Err(e) = started {
        if e.code() == ERROR_CANCELLED.to_hresult() {
            return Err("cancelled at the administrator prompt".into());
        }
        return Err(format!(
            "could not run `{verb}` as an administrator: {e}\n{by_hand}"
        ));
    }
    if info.hProcess.is_invalid() {
        return Err(format!(
            "`{verb}` started without a process to wait for\n{by_hand}"
        ));
    }
    let mut code = 1u32;
    // SAFETY: the handle is the started process's, ours to wait on and close.
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
    }
    if code == 0 {
        Ok(())
    } else {
        Err(format!("`{verb}` exited with {code}\n{by_hand}"))
    }
}
