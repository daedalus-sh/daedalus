//! The one line of conversation the roster carries — a transcript's last
//! prompt — made safe to leave the machine as far as shape allows: one line,
//! credential shapes replaced, cut to 160 characters, in that order (a cut
//! first could leave half a token where the pattern would have taken it
//! all).
//!
//! The patterns are the app's `lib/redact.ts` plus the API-key prefixes.
//! Each rule is a scanner that, at a position, says how far a match runs and
//! how much of its start is kept; the rules run one after another over the
//! whole text, leftmost and non-overlapping, as a chain of `gsub`s does.
//!
//! BEST EFFORT, and nothing more: a secret with no shape — a password, a
//! passphrase, a bare hex string, a sentence about something private — is
//! not recognisable and stays, up to the 160 characters: the trade the
//! operator took.

use crate::telemetry::parse::collapse_ws;

/// The longest a label or a prompt is, in characters, the ellipsis included.
pub const CLAMP: usize = 160;

/// At most `CLAMP` characters: 159 and an ellipsis when longer.
pub fn clamp(s: &str) -> String {
    if s.chars().count() > CLAMP {
        let mut out: String = s.chars().take(CLAMP - 1).collect();
        out.push('…');
        out
    } else {
        s.to_string()
    }
}

/// A prompt as the roster carries it: one line, redacted, clamped.
pub fn prompt(s: &str) -> Option<String> {
    let s = clamp(&redact(&collapse_ws(s)));
    (!s.is_empty()).then_some(s)
}

pub use daedalus_redact::redact;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_is_one_line_redacted_then_cut() {
        assert_eq!(collapse_ws("  fix\n\tthe   build \n"), "fix the build");
        assert_eq!(prompt("   "), None);
        let long = "a".repeat(200);
        let p = prompt(&long).unwrap();
        assert_eq!(p.chars().count(), 160);
        assert!(p.ends_with('…'));
        // Redaction first: a token past the cut is still taken whole.
        let t = format!("{} ghp_{}", "x".repeat(150), "A".repeat(30));
        assert_eq!(
            prompt(&t).unwrap(),
            clamp(&format!("{} [redacted]", "x".repeat(150)))
        );
    }

    #[test]
    fn every_shape_is_taken() {
        let cases = [
            (
                "key -----BEGIN OPENSSH PRIVATE KEY----- abc -----END OPENSSH PRIVATE KEY----- after",
                "key [redacted] after",
            ),
            ("-----BEGIN RSA PRIVATE KEY----- unterminated", "[redacted]"),
            (
                "-----BEGIN PGP PRIVATE KEY BLOCK----- x -----END PGP PRIVATE KEY BLOCK-----",
                "[redacted]",
            ),
            ("-----BEGIN PUBLIC KEY----- x", "-----BEGIN PUBLIC KEY----- x"),
            ("use github_pat_11AB_cd now", "use [redacted] now"),
            (&format!("t ghp_{} x", "a".repeat(20)), "t [redacted] x"),
            (&format!("t ghx_{}", "a".repeat(20)), &format!("t ghx_{}", "a".repeat(20))),
            ("ghp_short", "ghp_short"),
            ("bearer eyJhbGciOiJ.eyJzdWIiOiJ4.sig-_x ok", "bearer [redacted] ok"),
            ("xeyJhbGciOiJ.eyJzdWIiOiJ4.sig", "xeyJhbGciOiJ.eyJzdWIiOiJ4.sig"),
            (
                "sk-ant-api03-abcdefghijklmnop end",
                "[redacted] end",
            ),
            ("sk-short", "sk-short"),
            ("AKIAABCDEFGHIJKLMNOP!", "[redacted]!"),
            ("xoxb-1234567890-abc", "[redacted]"),
            (&format!("AIza{}", "B".repeat(35)), "[redacted]"),
            (
                "https://x-access-token:ghs_secret@github.com/a",
                "https://x-access-token:[redacted]@github.com/a",
            ),
            (
                "git clone https://ana:hunter2@example.com/repo",
                "git clone https://ana:[redacted]@example.com/repo",
            ),
            (
                "postgres://u:p@ss@db:5432/x",
                "postgres://u:[redacted]@db:5432/x",
            ),
            ("https://example.com/a:b@c", "https://example.com/a:b@c"),
            (
                "Authorization: Bearer abc.def, next",
                "Authorization: Bearer [redacted], next",
            ),
            ("\"_authToken\"=\"npm_x\"", "\"_authToken\"=\"[redacted]\""),
            ("authorization=token", "authorization=[redacted]"),
            ("the authorization flow", "the authorization flow"),
        ];
        for (input, want) in cases {
            assert_eq!(redact(input), want, "{input}");
        }
    }
}
