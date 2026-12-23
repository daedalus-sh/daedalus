//! What this computer adds to a report (ui/src/lib/report.ts): the ends of
//! its logs, and what its service says of itself. The page leaves the
//! secrets out, puts the zip together and hands it back to be saved.
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result};
use base64::Engine;
use daedalus_agent::core::dashboard::DashboardParams;
use daedalus_agent::core::paths;
use daedalus_agent::ipc::local::{call, LocalRequest};
use serde_json::Value;
use tauri::Manager;

#[derive(Debug, serde::Serialize)]
pub struct File {
    name: String,
    text: String,
}

/// The logs a report carries, each with a day behind its name. Claude's own
/// is not one: it can hold what was said in a session.
const LOGS: [&str; 4] = ["agent.log", "tray.log", "session.log", "launchd.log"];
/// The newest of each.
const DAYS: usize = 2;
/// The end of a file, at most.
const MOST: u64 = 512 * 1024;
/// A zip the page may ask to save.
const MOST_ZIP: usize = 32 * 1024 * 1024;

pub fn files() -> Vec<File> {
    let state = match call::<Value>(&LocalRequest::Dashboard(DashboardParams { log_after: 0 })) {
        Ok(d) => format!("{d:#}"),
        Err(e) => format!("The service did not answer: {e}"),
    };
    let mut out = vec![File {
        name: "state.json".into(),
        text: state,
    }];
    let (service, own) = (paths::log_dir(), paths::user_log_dir());
    logs(&service, "service", &mut out);
    if own != service {
        logs(&own, "app", &mut out);
    }
    out
}

fn logs(dir: &Path, folder: &str, out: &mut Vec<File>) {
    let names = match std::fs::read_dir(dir) {
        Ok(d) => d
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect::<Vec<_>>(),
        Err(e) => {
            return out.push(File {
                name: format!("{folder}/not read.txt"),
                text: format!("{}: {e}", dir.display()),
            })
        }
    };
    for log in LOGS {
        let mut of: Vec<_> = names.iter().filter(|n| n.starts_with(log)).collect();
        of.sort();
        for name in of.into_iter().rev().take(DAYS) {
            let text = end(&dir.join(name)).unwrap_or_else(|e| format!("Not read: {e}"));
            out.push(File {
                name: format!("{folder}/{name}"),
                text,
            });
        }
    }
}

fn end(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    f.seek(SeekFrom::Start(size.saturating_sub(MOST)))?;
    let mut bytes = Vec::new();
    f.take(MOST).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Saves the page's zip with the downloads and opens the folder.
pub fn save(app: &tauri::AppHandle, data: &str) -> Result<String> {
    anyhow::ensure!(data.len() <= MOST_ZIP, "it is too large");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .context("it is not a file")?;
    anyhow::ensure!(bytes.starts_with(b"PK"), "it is not a zip");
    let dir = app.path().download_dir().context("no downloads folder")?;
    let now = daedalus_agent::core::state::now_rfc3339();
    let stamp = now.get(..19).unwrap_or(&now).replace([':', 'T'], "-");
    let name = format!("Daedalus report {stamp}.zip");
    std::fs::write(dir.join(&name), bytes).with_context(|| dir.display().to_string())?;
    crate::os::open(&dir.to_string_lossy());
    Ok("Saved in your downloads.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carries_the_newest_of_its_own_logs_and_not_claudes() {
        let dir = std::env::temp_dir().join(format!("daedalus-report-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (n, t) in [
            ("agent.log.2026-12-21", "old"),
            ("agent.log.2026-12-22", "yesterday"),
            ("agent.log.2026-12-23", "today"),
            ("claude-rc.log", "a session"),
        ] {
            std::fs::write(dir.join(n), t).unwrap();
        }
        std::fs::write(
            dir.join("tray.log.2026-12-23"),
            vec![b'x'; MOST as usize + 9],
        )
        .unwrap();
        let mut out = Vec::new();
        logs(&dir, "app", &mut out);
        std::fs::remove_dir_all(&dir).unwrap();
        let names: Vec<_> = out.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "app/agent.log.2026-12-23",
                "app/agent.log.2026-12-22",
                "app/tray.log.2026-12-23"
            ]
        );
        assert_eq!(out[0].text, "today");
        assert_eq!(out[2].text.len(), MOST as usize);
    }

    #[test]
    fn a_folder_it_cannot_read_is_said() {
        let mut out = Vec::new();
        logs(Path::new("/nowhere/daedalus"), "service", &mut out);
        assert_eq!(out[0].name, "service/not read.txt");
    }
}
