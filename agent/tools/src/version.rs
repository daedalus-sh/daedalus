//! A version as a string that may stand in an address and a folder's name.

/// Digits, letters, dots, dashes and pluses, starting with a digit: nothing
/// that could lead an address or a path elsewhere.
pub fn valid(v: &str) -> bool {
    (1..=64).contains(&v.len())
        && v.starts_with(|c: char| c.is_ascii_digit())
        && !v.contains("..")
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

/// The version in what a program said to its version question: the first word
/// that is one, wherever it stands ("codex-cli 0.180.0", "t3 v0.1.17",
/// "2.1.358 (Claude Code)").
pub fn said(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ','))
        .map(|w| w.strip_prefix('v').unwrap_or(w))
        .find(|w| {
            valid(w)
                && w.split('.').count() >= 2
                && w.split('.')
                    .take(2)
                    .all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        })
        .map(str::to_string)
}

/// Whether `a` is newer than `b`; None when either cannot be compared.
pub fn newer(a: &str, b: &str) -> Option<bool> {
    let read = |v: &str| semver::Version::parse(v).ok();
    Some(read(a)? > read(b)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_leads_nowhere_else() {
        for v in ["2.1.358", "0.180.0-alpha.1", "1.0.0+b2"] {
            assert!(valid(v), "{v}");
        }
        for v in [
            "", "..", "1..2", "1/2", "v1.2", "1.2?x=1", "1.2%2e", "1 2", "../1.2",
        ] {
            assert!(!valid(v), "{v}");
        }
        assert!(!valid(&"1".repeat(65)));
    }

    #[test]
    fn the_version_is_read_out_of_what_each_program_says() {
        // As the three programs of today answered, each on this box.
        for (text, v) in [
            ("2.1.358 (Claude Code)\n", "2.1.358"),
            ("codex-cli 0.180.0\n", "0.180.0"),
            (
                "WARNING: proceeding, even though we could not create PATH aliases\ncodex-cli 0.180.0\n",
                "0.180.0",
            ),
            ("t3 v0.1.17\n", "0.1.17"),
        ] {
            assert_eq!(said(text).as_deref(), Some(v));
        }
        for text in ["", "no such command", "error: line 3.", "usage: x [1]"] {
            assert_eq!(said(text), None, "{text}");
        }
    }

    #[test]
    fn newer_or_not_or_not_known() {
        assert_eq!(newer("0.1.17", "0.1.9"), Some(true));
        assert_eq!(newer("0.1.9", "0.1.17"), Some(false));
        assert_eq!(newer("2026.1", "0.1.17"), None);
    }
}
