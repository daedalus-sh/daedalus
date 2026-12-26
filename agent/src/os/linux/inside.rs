//! `daedalus-agent inside`: the agent in the small Linux of a Mac
//! (agent/macos/linux/). It answers the Mac's agent (node/containers/calls.rs)
//! and carries visits to the apps. Nothing else runs here and nothing is
//! decided here: what should run is the Mac's to know.
//!
//! It listens on vsock alone and to the host alone. A container may reach the
//! Linux's own vsock address, and is refused.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown as Close, TcpStream};
use std::os::fd::FromRawFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use daedalus_plan::document::MODELS;
use serde_json::Value;

use super::containers::{tool, Door, Podman};
use crate::net::Sock;
use crate::node::containers::calls::{
    Call, Hello, CALLS, COMES, DOOR, LONGEST, NOT, PROTOCOL, WAITS,
};
use crate::node::containers::{Machine, PORTS};
use crate::telemetry::parse::linux_sys::mountinfo;
use crate::util::{LockExt, Shutdown};

/// A clock this close is left alone.
const CLOSE_MS: i64 = 100;

pub fn run(args: &[String]) -> Result<()> {
    match args {
        [] => {}
        // For the script that makes the image.
        [a] if a == "--protocol" => {
            println!("{PROTOCOL}");
            return Ok(());
        }
        _ => bail!("usage: daedalus-agent inside (the small Linux of a Mac runs it)"),
    }
    let door = listen(DOOR)?;
    std::thread::spawn(move || serve(door, visit));
    serve(listen(CALLS)?, answer)
}

// ── vsock ─────────────────────────────────────────────────────────────────

fn address(cid: u32, port: u32) -> libc::sockaddr_vm {
    // SAFETY: a plain struct of integers, for which zero is a value.
    let mut a: libc::sockaddr_vm = unsafe { std::mem::zeroed() };
    a.svm_family = libc::AF_VSOCK as libc::sa_family_t;
    a.svm_cid = cid;
    a.svm_port = port;
    a
}

const SIZE: libc::socklen_t = std::mem::size_of::<libc::sockaddr_vm>() as libc::socklen_t;

fn listen(port: u32) -> Result<libc::c_int> {
    let a = address(libc::VMADDR_CID_ANY, port);
    // SAFETY: `a` is a whole vsock address of `SIZE` bytes, and the socket
    // is this function's.
    let (s, ok) = unsafe {
        let s = libc::socket(libc::AF_VSOCK, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        let bound = libc::bind(s, (&raw const a).cast(), SIZE) == 0;
        (s, s >= 0 && bound && libc::listen(s, 64) == 0)
    };
    if !ok {
        return Err(std::io::Error::last_os_error()).with_context(|| format!("vsock port {port}"));
    }
    Ok(s)
}

/// Every connection of the host's, each on a thread.
fn serve(s: libc::c_int, each: fn(UnixStream)) -> ! {
    loop {
        let mut from = address(0, 0);
        let mut size = SIZE;
        // SAFETY: `from` has room for the address `size` says.
        let c = unsafe { libc::accept4(s, (&raw mut from).cast(), &mut size, libc::SOCK_CLOEXEC) };
        if c < 0 {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        // SAFETY: a connected stream socket nobody else has. Only what every
        // stream socket can do is asked of it.
        let c = unsafe { UnixStream::from_raw_fd(c) };
        if from.svm_cid == libc::VMADDR_CID_HOST {
            std::thread::spawn(move || each(c));
        }
    }
}

// ── the visits ────────────────────────────────────────────────────────────

fn visit(mut from: UnixStream) {
    let mut port = [0; 2];
    let _ = from.set_read_timeout(Some(Duration::from_secs(5)));
    if from.read_exact(&mut port).is_err() {
        return;
    }
    let port = u16::from_be_bytes(port);
    let app = match port {
        MODELS => asks(&mut from),
        port if PORTS.contains(&port) => TcpStream::connect(("127.0.0.1", port)).ok(),
        _ => None,
    };
    let Some(app) = app else {
        return;
    };
    let _ = from.set_read_timeout(None);
    carry(from, app);
}

/// The next connection a container makes to the models (calls.rs `DOOR`).
fn asks(mac: &mut UnixStream) -> Option<TcpStream> {
    // Open between two waits, so that no app is turned away then.
    static DOORS: Mutex<BTreeMap<String, Arc<Door>>> = Mutex::new(BTreeMap::new());
    let mut size = [0];
    mac.read_exact(&mut size).ok()?;
    let mut name = vec![0; size[0].into()];
    mac.read_exact(&mut name).ok()?;
    let name = String::from_utf8(name).ok()?;
    let plain = |b: u8| b.is_ascii_alphanumeric() || b".-_".contains(&b);
    if name.starts_with('-') || name.is_empty() || !name.bytes().all(plain) {
        return None;
    }
    let door = {
        let mut doors = DOORS.lock_ok();
        match doors.get(&name) {
            Some(door) => door.clone(),
            None => {
                let door = Door::open(&name, MODELS).map(Arc::new);
                let Ok(door) = door else {
                    let _ = mac.write_all(&[NOT]);
                    return None;
                };
                doors.insert(name.clone(), door.clone());
                door
            }
        }
    };
    let app = loop {
        match door.next(Duration::from_secs(1)) {
            Ok(None) if mac.write_all(&[WAITS]).is_ok() => {}
            Ok(Some(Sock::Tcp(app))) => break Some(app),
            _ => break None,
        }
    };
    let said = mac.write_all(&[if app.is_some() { COMES } else { NOT }]);
    if app.is_none() || said.is_err() {
        DOORS.lock_ok().remove(&name);
        return None;
    }
    app
}

fn carry(from: UnixStream, app: TcpStream) {
    let _ = app.set_nodelay(true);
    let (Ok(from2), Ok(app2)) = (from.try_clone(), app.try_clone()) else {
        return;
    };
    let out = std::thread::spawn(move || {
        copy(app2, from2.try_clone());
        let _ = from2.shutdown(Close::Write);
    });
    copy(from, app.try_clone());
    let _ = app.shutdown(Close::Write);
    let _ = out.join();
}

fn copy(mut from: impl Read, to: std::io::Result<impl Write>) {
    let Ok(mut to) = to else { return };
    let mut buf = vec![0; 128 << 10];
    while let Ok(n @ 1..) = from.read(&mut buf) {
        if to.write_all(&buf[..n]).is_err() {
            return;
        }
    }
}

// ── the calls ─────────────────────────────────────────────────────────────

fn answer(c: UnixStream) {
    let mut line = String::new();
    let Ok(read) = c.try_clone() else { return };
    let mut read = BufReader::new(read.take(LONGEST));
    if read.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    // The Mac hanging up gives up what it asked for.
    let gone = Shutdown::new();
    let (told, watched) = (gone.clone(), c.try_clone());
    std::thread::spawn(move || {
        if let Ok(mut w) = watched {
            while matches!(w.read(&mut [0; 64]), Ok(1..)) {}
        }
        told.stop();
    });
    let said = serde_json::from_str(&line)
        .map_err(|e| format!("not a call: {e}"))
        .and_then(|call| done(call, gone));
    let mut out = serde_json::to_vec(&said).unwrap_or_default();
    out.push(b'\n');
    let _ = (&c).write_all(&out);
    let _ = c.shutdown(Close::Both);
}

fn done(call: Call, gone: Shutdown) -> Result<Value, String> {
    let mut p = Podman::new(gone);
    // The switch is the Mac's.
    p.leave();
    match call {
        Call::Hello => value(Hello {
            protocol: PROTOCOL,
            version: crate::VERSION.into(),
        }),
        Call::Time { ms } => set_time(ms),
        Call::Stop => stop(&mut p),
        Call::Setup => value(p.setup()?),
        Call::Ready => value(p.ready()?),
        Call::Podman { args, env, limit } => value(p.podman(&args, env.as_deref(), limit)?),
        Call::HostId(inside) => value(p.host_id(inside)?),
        Call::Look(path) => value(p.look(&path)),
        Call::Wrote(container) => value(p.wrote(&container)?),
        Call::WriteFile { path, text } => value(p.write_file(&path, &text)?),
        Call::KeepFiles(paths) => {
            p.keep_files(&paths);
            Ok(Value::Null)
        }
        Call::Written => value(p.written()?),
        Call::Folders(wanted) => folders(&wanted),
        Call::Rest => value(p.rest()?),
    }
}

fn value(v: impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

/// Set the clock by the Mac's, which does not stop while the Mac sleeps.
fn set_time(ms: i64) -> Result<Value, String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
    let off = ms - now;
    if off.abs() > CLOSE_MS {
        let to = libc::timespec {
            tv_sec: ms.div_euclid(1000),
            tv_nsec: ms.rem_euclid(1000) * 1_000_000,
        };
        // SAFETY: a whole timespec, read by the call alone.
        if unsafe { libc::clock_settime(libc::CLOCK_REALTIME, &to) } != 0 {
            return Err(format!("clock: {}", std::io::Error::last_os_error()));
        }
    }
    Ok(serde_json::json!({ "off_ms": off }))
}

/// The apps first, each with its time to finish; then the Linux.
fn stop(p: &mut Podman) -> Result<Value, String> {
    let apps = ["stop", "--all"].map(String::from);
    // More than the most an app may take, and less than the Mac waits
    // (helper.swift `stopLimit`).
    if let Err(e) = p.podman(&apps, None, Duration::from_secs(130)) {
        eprintln!("inside: the apps were not stopped one by one: {e}");
    }
    tool("systemctl", &["poweroff"]).and_then(value)
}

/// Each of the Mac's folders at the path the Mac has it, and what was there
/// before and is not wanted now gone.
fn folders(wanted: &std::collections::BTreeMap<String, String>) -> Result<Value, String> {
    let text = std::fs::read_to_string("/proc/self/mountinfo").map_err(|e| e.to_string())?;
    let mut there = mountinfo(&text);
    there.retain(|m| m.fs == "virtiofs");
    for m in &there {
        if wanted.get(&m.source) != Some(&m.mount_point) {
            tool("umount", &["--lazy", &m.mount_point])?;
        }
    }
    for (place, path) in wanted {
        if !(there.iter()).any(|m| m.source == *place && m.mount_point == *path) {
            std::fs::create_dir_all(path).map_err(|e| format!("{path}: {e}"))?;
            tool("mount", &["-t", "virtiofs", place, path])?;
        }
    }
    Ok(Value::Null)
}
