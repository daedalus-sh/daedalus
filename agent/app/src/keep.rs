//! The last answers of the actions that may be kept (`operations::Kept`), for
//! when the box cannot be reached: one file each in a folder of the user's
//! alone, all of them gone when this app is no longer that person's device at
//! that level. The iPhone app keeps the same (ios/, Core/Kept.swift).
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use daedalus_agent::util::{write_atomic, LockExt};
use daedalus_controller_core::nodes_file::sha256_hex;
use daedalus_controller_core::operations;
use serde_json::Value;

use crate::device::ACCESS;

/// What the bootstrap is kept under: no action has such a name.
pub const BOOTSTRAP: &str = "bootstrap";
const OWNER: &str = "owner";

pub struct Keeper {
    folder: PathBuf,
    /// Everything together, and one answer.
    most: u64,
    most_each: usize,
    /// Moves when everything is dropped, so an answer asked for before that is
    /// not written after it.
    turn: Mutex<u64>,
}

/// The file an answer is in. None when nothing says it may be kept.
pub fn name(id: &str, input: &Value) -> Option<String> {
    operations::find(id)?.kept.filter(|k| k.covers(input))?;
    Some(sha256_hex(format!("{id}\n{input}").as_bytes()))
}

impl Keeper {
    pub fn at(folder: PathBuf) -> Self {
        Self {
            folder,
            most: 24 * 1024 * 1024,
            most_each: 2 * 1024 * 1024,
            turn: Mutex::new(0),
        }
    }

    pub fn turn(&self) -> u64 {
        *self.turn.lock_ok()
    }

    /// The bootstrap says whose answers these are now. Someone else's, or the
    /// same person's at another level, go first; with nobody named, nothing
    /// is kept.
    pub fn begin(&self, bootstrap: &str) {
        let mut turn = self.turn.lock_ok();
        let said: Option<Value> = serde_json::from_str(bootstrap).ok();
        let reader = said.as_ref().and_then(|v| v["as"].as_str());
        if self.owner().as_deref() != reader {
            *turn += 1;
            self.clear();
        }
        if let Some(reader) = reader {
            self.write(OWNER, reader);
            self.write(BOOTSTRAP, bootstrap);
        }
    }

    pub fn keep(&self, name: &str, body: &str, turn: u64) {
        let now = self.turn.lock_ok();
        if *now != turn || self.owner().is_none() {
            return;
        }
        if body.len() > self.most_each {
            // An older, shorter one would be shown as the last.
            let _ = std::fs::remove_file(self.folder.join(name));
            return;
        }
        self.write(name, body);
        self.trim();
    }

    /// The answer, and when it was given in milliseconds.
    pub fn answer(&self, name: &str) -> Option<(String, u64)> {
        let _held = self.turn.lock_ok();
        self.owner()?;
        let file = self.folder.join(name);
        let at = std::fs::metadata(&file).ok()?.modified().ok()?;
        let at = at.duration_since(UNIX_EPOCH).ok()?.as_millis();
        Some((std::fs::read_to_string(file).ok()?, u64::try_from(at).ok()?))
    }

    pub fn drop_all(&self) {
        *self.turn.lock_ok() += 1;
        self.clear();
    }

    fn clear(&self) {
        match std::fs::remove_dir_all(&self.folder) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(error = %e, "kept answers were not removed");
            }
            _ => {}
        }
    }

    fn owner(&self) -> Option<String> {
        std::fs::read_to_string(self.folder.join(OWNER)).ok()
    }

    /// Not written is not kept, and nothing else breaks.
    fn write(&self, name: &str, text: &str) {
        let mut dir = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
        let done = dir
            .recursive(true)
            .create(&self.folder)
            .and_then(|()| write_atomic(&self.folder.join(name), text.as_bytes(), ACCESS));
        if let Err(e) = done {
            tracing::debug!(error = %e, "an answer was not kept");
        }
    }

    /// The oldest go first.
    fn trim(&self) {
        let Ok(files) = std::fs::read_dir(&self.folder) else {
            return;
        };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = files
            .flatten()
            .filter(|f| f.file_name() != OWNER && f.file_name() != BOOTSTRAP)
            .filter_map(|f| {
                let m = f.metadata().ok()?;
                Some((m.modified().ok()?, m.len(), f.path()))
            })
            .collect();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        files.sort();
        for (_, size, path) in files {
            if total <= self.most {
                return;
            }
            let _ = std::fs::remove_file(path);
            total -= size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn keeper(name: &str) -> Keeper {
        let dir = std::env::temp_dir().join(format!("daedalus-keep-{}-{name}", std::process::id()));
        let k = Keeper::at(dir);
        k.drop_all();
        k
    }
    const ONE: &str = r#"{"version":1,"as":"one Owner"}"#;

    #[test]
    fn only_what_is_declared_has_a_name() {
        assert!(name("apps.list", &Value::Null).is_some());
        for no in ["no.such", "claude.sessions", "logs.search", BOOTSTRAP] {
            assert!(name(no, &Value::Null).is_none(), "{no}");
        }
        assert_ne!(
            name("offbox.get", &json!({"name": "a"})),
            name("offbox.get", &json!({"name": "b"}))
        );
        // Never a path, whatever the input says.
        let n = name("offbox.get", &json!({"name": "../../x"})).unwrap();
        assert!(n.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn answers_are_one_persons_at_one_level() {
        let k = keeper("owner");
        k.keep("a", "early", k.turn());
        assert!(k.answer("a").is_none(), "nobody is named yet");
        k.begin(ONE);
        k.keep("a", "mine", k.turn());
        assert_eq!(k.answer("a").unwrap().0, "mine");
        k.begin(ONE);
        assert_eq!(k.answer("a").unwrap().0, "mine");
        let before = k.turn();
        k.begin(r#"{"version":1,"as":"one Viewer"}"#);
        assert!(k.answer("a").is_none());
        // Asked as the owner, answered after the change.
        k.keep("a", "late", before);
        assert!(k.answer("a").is_none());
        k.begin(r#"{"version":1}"#);
        assert!(k.answer(BOOTSTRAP).is_none());
        k.drop_all();
    }

    #[test]
    fn it_is_the_users_alone_and_has_an_end() {
        let mut k = keeper("size");
        k.most = 10;
        k.most_each = 8;
        k.begin(ONE);
        k.keep("a", "123456", k.turn());
        std::thread::sleep(std::time::Duration::from_millis(20));
        k.keep("b", "123456", k.turn());
        assert!(k.answer("a").is_none() && k.answer("b").is_some());
        k.keep("b", "123456789", k.turn());
        assert!(
            k.answer("b").is_none(),
            "too long, and the older one is not the last"
        );
        assert!(k.answer(BOOTSTRAP).is_some());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(k.folder.clone()), 0o700);
            assert_eq!(mode(k.folder.join(BOOTSTRAP)), 0o600);
        }
        k.drop_all();
        assert!(!k.folder.exists());
    }
}
