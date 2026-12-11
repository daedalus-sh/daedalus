//! The dashboard's window on Windows (tray/window/): a plain Win32 window of
//! the tray's own, on the tray's thread (its message loop, os/windows/tray.rs,
//! pumps it), with WebView2 in it through wry. The frame is the OS's, dark
//! when the page is; closing it hides it.
//!
//! WebView2 keeps its profile in `webview/` in the user's state directory:
//! its default, beside the executable in Program Files, is not writable.

use std::num::NonZeroIsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;

use anyhow::{bail, Context, Result};
use raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetSystemMetrics, IsIconic, IsWindowVisible, LoadCursorW,
    LoadIconW, RegisterClassExW, SetForegroundWindow, SetWindowPos, ShowWindow, IDC_ARROW,
    MINMAXINFO, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_RESTORE,
    SW_SHOW, WINDOW_EX_STYLE, WM_CLOSE, WM_DPICHANGED, WM_GETMINMAXINFO, WNDCLASSEXW,
    WS_OVERLAPPEDWINDOW,
};
use wry::{
    NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
    WebViewExtWindows,
};

use crate::tray::prefs::{Prefs, Theme};
use crate::tray::window::{
    respond, stays, Action, BACKGROUND_DARK, BACKGROUND_LIGHT, MIN_SIZE, SCHEME, SIZE, START,
};

/// The window's close button was pressed since the last look (`wndproc`).
static CLOSED: AtomicBool = AtomicBool::new(false);

const CLASS: PCWSTR = w!("DaedalusAgentDashboard");

/// The window and its page. The web view drops before the context it was
/// made in.
pub struct View {
    webview: WebView,
    _context: WebContext,
    hwnd: HWND,
}

/// The window, as wry asks to be handed it.
struct Parent(HWND);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = NonZeroIsize::new(self.0 .0 as isize).ok_or(HandleError::Unavailable)?;
        // SAFETY: the window lives as long as the View that holds both.
        Ok(
            unsafe {
                WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(raw)))
            },
        )
    }
}

/// Whether the user's apps are dark (Settings › Personalization › Colors).
fn system_dark() -> bool {
    let mut v = 1u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: a DWORD read into a DWORD, its size given.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut v).cast()),
            Some(&mut size),
        )
    };
    read.is_ok() && v == 0
}

fn dark(t: Theme) -> bool {
    match t {
        Theme::System => system_dark(),
        Theme::Light => false,
        Theme::Dark => true,
    }
}

fn web_theme(t: Theme) -> wry::Theme {
    match t {
        Theme::System => wry::Theme::Auto,
        Theme::Light => wry::Theme::Light,
        Theme::Dark => wry::Theme::Dark,
    }
}

/// The frame dark or light, as the page is.
fn frame(hwnd: HWND, t: Theme) {
    let on = BOOL::from(dark(t));
    // SAFETY: a BOOL attribute of our own window, its size given.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::from_ref(&on).cast(),
            std::mem::size_of::<BOOL>() as u32,
        );
    }
}

fn scaled(points: f64, dpi: u32) -> i32 {
    (points * f64::from(dpi.max(96)) / 96.0).round() as i32
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
            CLOSED.store(true, Ordering::SeqCst);
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            // SAFETY: Windows hands this message a MINMAXINFO to fill.
            unsafe {
                let dpi = GetDpiForWindow(hwnd);
                let info = &mut *(lp.0 as *mut MINMAXINFO);
                info.ptMinTrackSize.x = scaled(MIN_SIZE.0, dpi);
                info.ptMinTrackSize.y = scaled(MIN_SIZE.1, dpi);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            // SAFETY: Windows hands this message the rectangle it suggests
            // for the new scale.
            unsafe {
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            LRESULT(0)
        }
        // SAFETY: everything else as Windows does it.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

impl View {
    /// The window, hidden, its page loading; the page's asks arrive on the
    /// receiver.
    pub fn build(prefs: &Prefs) -> Result<(Self, Receiver<String>)> {
        // SAFETY: the class registered once per process (a second register
        // fails, and the window is made from the first), then one window
        // of it, centred on the primary screen at the system's scale.
        let hwnd = unsafe {
            let module = GetModuleHandleW(None).context("no module handle")?;
            let class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: module.into(),
                // The executable's own icon (build.rs embeds it as 1).
                hIcon: LoadIconW(Some(module.into()), PCWSTR(1 as _)).unwrap_or_default(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassExW(&class);
            let dpi = GetDpiForSystem();
            let (w, h) = (scaled(SIZE.0, dpi), scaled(SIZE.1, dpi));
            let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS,
                &windows::core::HSTRING::from(crate::DISPLAY_NAME),
                WS_OVERLAPPEDWINDOW,
                ((sw - w) / 2).max(0),
                ((sh - h) / 2).max(0),
                w,
                h,
                None,
                None,
                Some(module.into()),
                None,
            )
            .context("creating the dashboard's window")?
        };
        if hwnd.is_invalid() {
            bail!("creating the dashboard's window: no handle");
        }
        frame(hwnd, prefs.theme);
        let (r, g, b) = if dark(prefs.theme) {
            BACKGROUND_DARK
        } else {
            BACKGROUND_LIGHT
        };
        let mut context =
            WebContext::new(Some(crate::core::paths::user_state_dir().join("webview")));
        let (tell, asks) = std::sync::mpsc::channel();
        let webview = WebViewBuilder::new_with_web_context(&mut context)
            .with_custom_protocol(SCHEME.into(), |_, req| respond(&req))
            .with_url(START)
            .with_navigation_handler(|url| stays(&url))
            .with_new_window_req_handler(|url, _| {
                if url.starts_with("https://") {
                    super::tray::open(&url);
                }
                NewWindowResponse::Deny
            })
            .with_ipc_handler(move |req| {
                let body = req.into_body();
                // The title strip's drag and zoom are a Mac's; this window
                // has the OS's own frame.
                if !matches!(
                    serde_json::from_str::<Action>(&body),
                    Ok(Action::Drag | Action::Zoom)
                ) {
                    let _ = tell.send(body);
                }
            })
            .with_background_color((r, g, b, 255))
            .with_theme(web_theme(prefs.theme))
            .with_browser_accelerator_keys(false)
            .with_default_context_menus(cfg!(debug_assertions))
            .with_devtools(cfg!(debug_assertions))
            .build(&Parent(hwnd))
            .context("creating the dashboard's web view (is the WebView2 runtime installed?)")?;
        Ok((
            Self {
                webview,
                _context: context,
                hwnd,
            },
            asks,
        ))
    }

    pub fn visible(&self) -> bool {
        // SAFETY: our own window.
        unsafe { IsWindowVisible(self.hwnd) }.as_bool()
    }

    pub fn show(&self) {
        // SAFETY: our own window, shown (restored when minimised) and
        // brought forward; a second start that rang allowed it
        // (doorbell.rs).
        unsafe {
            let how = if IsIconic(self.hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            };
            let _ = ShowWindow(self.hwnd, how);
            let _ = SetForegroundWindow(self.hwnd);
        }
        let _ = self.webview.focus();
    }

    pub fn hide(&self) {
        // SAFETY: our own window.
        let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }

    pub fn eval(&self, js: &str) {
        let _ = self.webview.evaluate_script(js);
    }

    pub fn set_theme(&self, t: Theme) {
        frame(self.hwnd, t);
        let _ = self.webview.set_theme(web_theme(t));
    }

    /// Whether the close button hid the window since the last look.
    pub fn take_closed(&self) -> bool {
        CLOSED.swap(false, Ordering::SeqCst)
    }
}
