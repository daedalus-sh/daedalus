//! Refuse batch jobs, redirected descriptors and background terminals.
//! Never accept credentials in arguments or the environment.
use anyhow::{ensure, Result};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    net::IpAddr,
    os::{
        fd::AsRawFd,
        unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
    },
};
use zeroize::Zeroizing;

pub(super) struct Terminal {
    pub file: File,
}

impl Terminal {
    pub fn open() -> Result<Self> {
        let connection = env::var("SSH_CONNECTION")?;
        let fields: Vec<_> = connection.split_whitespace().collect();
        ensure!(
            fields.len() == 4
                && [0, 2].iter().all(|&i| fields[i].parse::<IpAddr>().is_ok()
                    && fields[i + 1].parse::<u16>().is_ok_and(|p| p != 0))
        );
        let path = env::var("SSH_TTY")?;
        ensure!(path
            .strip_prefix("/dev/pts/")
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NOCTTY)
            .open(path)?;
        let m = file.metadata()?;
        ensure!(m.file_type().is_char_device() && m.uid() == fs::metadata("/proc/self")?.uid());
        for fd in 0..=2 {
            let stdio = fs::metadata(format!("/proc/self/fd/{fd}"))?;
            ensure!(stdio.dev() == m.dev() && stdio.ino() == m.ino());
        }
        // SAFETY: valid descriptor owned by file. Only query the foreground group.
        ensure!(unsafe { libc::tcgetpgrp(file.as_raw_fd()) == libc::getpgrp() });
        Ok(Self { file })
    }

    pub fn line(&mut self, prompt: &str, max: usize) -> Result<Zeroizing<String>> {
        let mut fd = libc::pollfd {
            fd: self.file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        write!(self.file, "{prompt}")?;
        // SAFETY: one valid pollfd. Bound idle time holding the authority lock.
        ensure!(unsafe { libc::poll(&mut fd, 1, 600_000) } == 1 && fd.revents == libc::POLLIN);
        let mut line = Zeroizing::new(String::with_capacity(max + 1));
        // Canonical TTY input delivers at most one line per read. Reject
        // partial lines and overlong pastes without buffering a second answer.
        let mut buf = Zeroizing::new(vec![0; max + 2]);
        let n = self.file.read(&mut buf)?;
        ensure!(n > 0 && n <= max + 1 && buf[n - 1] == b'\n');
        line.push_str(std::str::from_utf8(&buf[..n - 1])?);
        Ok(line)
    }

    pub fn confirm(&mut self) -> Result<bool> {
        self.confirm_action("issue")
    }
    pub fn confirm_action(&mut self, action: &'static str) -> Result<bool> {
        // SAFETY: discard input queued before the operator saw the full key.
        ensure!(unsafe { libc::tcflush(self.file.as_raw_fd(), libc::TCIFLUSH) } == 0);
        Ok(self
            .line(&format!("Type {action} to confirm: "), action.len())?
            .as_str()
            == action)
    }

    pub fn password(&mut self, max: usize) -> Result<Zeroizing<String>> {
        let fd = self.file.as_raw_fd();
        let mut saved = std::mem::MaybeUninit::uninit();
        // SAFETY: tcgetattr initializes saved on success, fd remains open
        // across both operations. Restore even on a failed read or timeout.
        let saved = unsafe {
            ensure!(libc::tcgetattr(fd, saved.as_mut_ptr()) == 0);
            saved.assume_init()
        };
        let mut hidden = saved;
        hidden.c_lflag |= libc::ICANON;
        hidden.c_lflag &= !(libc::ECHO | libc::ECHONL | libc::ISIG);
        // SAFETY: both settings derive from the same terminal.
        ensure!(unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &hidden) } == 0);
        let result = self.line("Daedalus password (hidden): ", max);
        ensure!(unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &saved) } == 0);
        writeln!(self.file)?;
        result
    }
}
