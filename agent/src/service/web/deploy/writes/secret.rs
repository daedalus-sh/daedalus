//! Only the authorized foreground write can seal. The helper gets a binary
//! sops document, never the request body. No stdin, stderr or output text
//! becomes an error, tracing argument, command argument or durable intent.
use super::*;
use crate::controller::api::Api;
use daedalus_controller_core::vault;
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub(super) async fn execute(name: String, key: String, value: Option<String>) -> Reply {
    owned::execute_root(move |_, actor| {
        if let Some(why) = verbs::secret_request_error(&name, &key, &writable_secret_apps()?) {
            return Ok(Err(verbs::RootAnswer::refused(why)));
        }
        Ok(match value {
            None => Ok(verbs::secret_remove(&name, &key, actor)),
            Some(value) => seal(&name, &value)
                .and_then(|sealed| verbs::secret_set(&name, &key, &sealed, actor)),
        })
    })
    .await
}

fn absolute(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}
fn seal(name: &str, value: &str) -> Result<String, verbs::RootAnswer> {
    let refused = verbs::RootAnswer::refused;
    if value.is_empty() {
        return Err(refused("Nothing was sent: the value is empty."));
    }
    let policy = || refused("Nothing was sent: the encryption policy is unavailable.");
    let pins = Api::deploy_recipients().map_err(|_| policy())?;
    let config = absolute("DAEDALUS_DEPLOY_SOPS_CONFIG").ok_or_else(policy)?;
    let sops = absolute("DAEDALUS_DEPLOY_SOPS").ok_or_else(policy)?;
    let mut command = Command::new(sops);
    command
        .env_clear()
        .env("HOME", "/nonexistent")
        .current_dir(config.parent().ok_or_else(policy)?)
        .arg("--config")
        .arg(config)
        .args([
            "encrypt",
            "--input-type",
            "binary",
            "--output-type",
            "binary",
            "--filename-override",
            &format!("vault/apps/{name}-env.sops"),
        ]);
    let out = encrypt(command, value, Duration::from_secs(30)).map_err(refused)?;
    if out.len() > verbs::SECRET_PAYLOAD_MAX {
        return Err(verbs::RootAnswer::refused(format!(
            "Nothing was sent: the sealed value is over {} KiB. Shorten the value.",
            verbs::SECRET_PAYLOAD_MAX / 1024
        )));
    }
    let bad = || refused("Nothing was sent: sops did not produce a sops file.");
    vault::check_app_secret(&out, &pins, value)
        .map_err(|reason| verbs::RootAnswer::refused(format!("Nothing was sent: {reason}.")))?;
    String::from_utf8(out).map_err(|_| bad())
}

pub(in crate::service::web) fn encrypt(
    mut command: Command,
    value: &str,
    timeout: Duration,
) -> Result<Vec<u8>, &'static str> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "sops could not run")?;
    let deadline = Instant::now() + timeout;
    let mut stdin = child.stdin.take().expect("piped");
    let stdout = child.stdout.take().expect("piped");
    thread::scope(|scope| {
        let write = scope.spawn(move || stdin.write_all(value.as_bytes()));
        let read = scope.spawn(move || {
            let mut out = Vec::new();
            let mut stdout = stdout;
            stdout
                .by_ref()
                .take(verbs::SECRET_PAYLOAD_MAX as u64 + 1)
                .read_to_end(&mut out)?;
            std::io::copy(&mut stdout, &mut std::io::sink())?;
            std::io::Result::Ok(out)
        });
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break,
                Ok(Some(_)) => return Err("sops failed"),
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                other => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(if other.is_err() {
                        "sops failed"
                    } else {
                        "sops timed out"
                    });
                }
            }
        }
        write
            .join()
            .ok()
            .and_then(Result::ok)
            .ok_or("sops failed")?;
        read.join().ok().and_then(Result::ok).ok_or("sops failed")
    })
}

#[cfg(all(test, unix))]
mod fixture;
