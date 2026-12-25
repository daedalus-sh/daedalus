//! The names of the apps in a Mac's `/etc/hosts`. Browsers know by
//! themselves that a name under `.localhost` is this computer, and so do
//! Linux and Windows' browsers; macOS itself did not for long, and Safari and
//! the Daedalus window ask macOS. The lines are between two marks, and gone
//! with the last app.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

const FROM: &str = "# Daedalus: the apps of your home";
const TO: &str = "# Daedalus: end";

/// `text` with these names and no others of ours. Ours is what is between both
/// marks: with the second one gone, what follows the first may be a person's.
fn with(text: &str, names: &[String]) -> String {
    if names.is_empty() && !text.lines().any(|l| l == FROM) {
        return text.into();
    }
    let mut out = String::new();
    let mut ours = false;
    let mut left = text.lines();
    while let Some(line) = left.next() {
        if line == FROM {
            let mut rest = left.clone().take_while(|l| *l != FROM);
            ours = rest.any(|l| l == TO);
        }
        if !ours && line != FROM {
            out.push_str(line);
            out.push('\n');
        }
        ours &= line != TO;
    }
    let plain = |n: &&String| {
        let of = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
        !n.is_empty() && n.bytes().all(of)
    };
    let names: Vec<&String> = names.iter().filter(plain).collect();
    if !names.is_empty() {
        out.push_str(&format!("{FROM}\n"));
        for name in names {
            out.push_str(&format!(
                "127.0.0.1 {name}.localhost\n::1 {name}.localhost\n"
            ));
        }
        out.push_str(&format!("{TO}\n"));
    }
    out
}

/// None of ours, or why they are still there.
#[cfg(target_os = "macos")]
pub fn none() -> Result<(), String> {
    say(&[]);
    match std::fs::read_to_string("/etc/hosts") {
        Ok(text) if with(&text, &[]) != text => Err("/etc/hosts could not be written".into()),
        _ => Ok(()),
    }
}

/// Nothing is written while it is right already.
#[cfg(target_os = "macos")]
pub fn say(names: &[String]) {
    use crate::util::{write_atomic, Access};
    use std::sync::atomic::{AtomicBool, Ordering};
    // Asked every second, and told once.
    static TOLD: AtomicBool = AtomicBool::new(false);
    let file = std::path::Path::new("/etc/hosts");
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    let wanted = with(&text, names);
    if wanted != text && (text.contains(FROM) || !names.is_empty()) {
        if let Err(e) = write_atomic(file, wanted.as_bytes(), Access::Mode(0o644)) {
            if !TOLD.swap(true, Ordering::Relaxed) {
                tracing::warn!(error = %e, "front: the names were not written to /etc/hosts");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mac_s_own_lines_stay_and_ours_come_and_go() {
        let own = "##\n127.0.0.1\tlocalhost\n::1 localhost\n10.0.0.1 nas\n";
        let names = |all: &[&str]| all.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let two = with(own, &names(&["photos", "notes--mini"]));
        assert!(two.starts_with(own));
        assert!(two.contains("\n127.0.0.1 photos.localhost\n::1 photos.localhost\n"));
        assert_eq!(with(&two, &names(&["photos", "notes--mini"])), two);
        // One goes, and nothing a name says can become a line of its own.
        let one = with(&two, &names(&["photos", "x\n1.2.3.4 bank.example"]));
        assert!(!one.contains("notes") && !one.contains("bank"));
        assert_eq!(with(&one, &[]), own);
        // A file with nothing of ours is not touched, whatever it ends with.
        assert_eq!(with("10.0.0.1 nas", &[]), "10.0.0.1 nas");
        // Somebody took our last mark out: their lines are not taken for ours.
        let cut = format!("{}10.0.0.2 tv\n", two.replace(&format!("{TO}\n"), ""));
        let again = with(&cut, &names(&["photos"]));
        assert!(again.contains("10.0.0.2 tv\n"));
        assert_eq!(with(&again, &names(&["photos"])), again);
    }
}
