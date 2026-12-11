//! How a second start of the menu bar app asks the running one to open its
//! dashboard, and leaves: the app opened from Finder or Launchpad (macOS),
//! its Start menu entry or the program itself (Windows), while the item
//! already runs. One user's: another user's app has its own.
//!
//! - macOS: a unix socket, `window.sock`, in the user's state directory
//!   (~/Library/Application Support, the user's alone); one line, `show`.
//! - Windows: a named auto-reset event in the session's namespace,
//!   `Local\daedalus-agent-tray-window`, set by the second start.
//!
//! The running app looks at each tick (`rang`).

/// What a ring asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ring {
    Show,
}

#[cfg(target_os = "macos")]
mod imp {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::time::Duration;

    use super::Ring;

    fn path() -> PathBuf {
        crate::core::paths::user_state_dir().join("window.sock")
    }

    pub struct Doorbell(UnixListener);

    impl Doorbell {
        /// Listen, taking the place of a socket a crashed app left. None
        /// when it cannot (the dashboard is still there from the item).
        pub fn listen() -> Option<Self> {
            let p = path();
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::remove_file(&p);
            let l = UnixListener::bind(&p).ok()?;
            l.set_nonblocking(true).ok()?;
            Some(Self(l))
        }

        /// A ring since the last look, if any.
        pub fn rang(&self) -> Option<Ring> {
            let mut asked = None;
            while let Ok((s, _)) = self.0.accept() {
                let _ = s.set_nonblocking(false);
                let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
                let mut line = String::new();
                if BufReader::new(s).read_line(&mut line).is_ok() && line.trim() == "show" {
                    asked = Some(Ring::Show);
                }
            }
            asked
        }
    }

    /// Ask the running app; false when none listens.
    pub fn ring(r: Ring) -> bool {
        let Ring::Show = r;
        UnixStream::connect(path())
            .and_then(|mut s| s.write_all(b"show\n"))
            .is_ok()
    }
}

#[cfg(windows)]
mod imp {
    use windows::core::w;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    };

    use super::Ring;

    pub struct Doorbell(HANDLE);

    impl Doorbell {
        pub fn listen() -> Option<Self> {
            // SAFETY: an auto-reset, unsignalled event by name; the handle is
            // this struct's for the life of the process.
            let h = unsafe {
                CreateEventW(None, false, false, w!("Local\\daedalus-agent-tray-window"))
            }
            .ok()?;
            Some(Self(h))
        }

        pub fn rang(&self) -> Option<Ring> {
            // SAFETY: a zero wait on our own handle; auto-reset clears it.
            (unsafe { WaitForSingleObject(self.0, 0) } == WAIT_OBJECT_0).then_some(Ring::Show)
        }
    }

    impl Drop for Doorbell {
        fn drop(&mut self) {
            // SAFETY: our handle, closed once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    pub fn ring(r: Ring) -> bool {
        let Ring::Show = r;
        // SAFETY: the event opened by name for setting, set, and closed;
        // first the running tray is let bring its window forward, which
        // only the process the user just started may grant.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
                windows::Win32::UI::WindowsAndMessaging::ASFW_ANY,
            );
            let Ok(h) = OpenEventW(
                EVENT_MODIFY_STATE,
                false,
                w!("Local\\daedalus-agent-tray-window"),
            ) else {
                return false;
            };
            let ok = SetEvent(h).is_ok();
            let _ = CloseHandle(h);
            ok
        }
    }
}

pub use imp::{ring, Doorbell};
