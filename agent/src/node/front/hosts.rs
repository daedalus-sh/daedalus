//! The names of the apps in a Mac's `/etc/hosts`. Browsers know by
//! themselves that a name under `.localhost` is this computer, and so do
//! Linux and Windows' browsers; macOS itself did not for long, and Safari and
//! the Daedalus window ask macOS. The lines are between two marks, and gone
//! with the last app.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

const FROM: &str = "# Daedalus: the apps of your home";
const TO: &str = "# Daedalus: end";

/// `text` with these names and no others of ours.
fn with(text: &str, names: &[String]) -> String {
    let mut out = String::new();
    let mut ours = false;
    for line in text.lines() {
        ours |= line == FROM;
        if !ours {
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

/// Nothing is written while it is right already.
#[cfg(target_os = "macos")]
pub fn say(names: &[String]) {
    use crate::util::{write_atomic, Access};
    let file = std::path::Path::new("/etc/hosts");
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    let wanted = with(&text, names);
    if wanted != text && !(names.is_empty() && !text.contains(FROM)) {
        if let Err(e) = write_atomic(file, wanted.as_bytes(), Access::Mode(0o644)) {
            tracing::warn!(error = %e, "front: the names were not written to /etc/hosts");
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
    }
}
