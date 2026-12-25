//! Changing what this machine is needs an administrator: the agent's own
//! verb, run behind the OS's prompt (os/*.rs), its words as arguments only.
use std::path::PathBuf;

use daedalus_agent::node::pair::{parse_pasted, Pairing};

/// Pair this machine with the box a pasted line names. The paste is checked
/// first, so only a fingerprint and a host:port reach the command line.
pub fn pair(text: &str) -> Result<String, String> {
    run(&parse_pasted(text).map_err(|e| format!("{e:#}"))?)
}

/// The same with the key and the address a meeting gave (meeting/join.rs).
pub fn trust(key: &str, at: &str) -> Result<String, String> {
    run(&Pairing::new(key, Some(at)).map_err(|e| format!("{e:#}"))?)
}

fn run(p: &Pairing) -> Result<String, String> {
    crate::os::pair_elevated(&agent_exe()?, &pair_args(p), p)
        .map_err(|e| format!("Not paired: {e}"))
}

/// `pair --key KEY [--at HOST:PORT]` for a checked pairing.
pub fn pair_args(p: &Pairing) -> Vec<String> {
    let mut a = vec!["pair".to_string(), "--key".to_string(), p.pin.clone()];
    if let Some(c) = &p.controller {
        a.extend(["--at".to_string(), c.clone()]);
    }
    a
}

/// `allow on ENTRY`, by an administrator: one word of a fixed list.
#[cfg(windows)]
pub fn allow_on(entry: daedalus_agent::core::allow::Entry) -> Result<(), String> {
    let args = ["allow", "on", entry.name()].map(String::from);
    let by_hand = format!("In an administrator PowerShell:\n  daedalus-agent allow on {entry}");
    crate::os::run_elevated(&agent_exe()?, &args, &by_hand).map_err(|e| format!("Not changed: {e}"))
}

/// `uninstall CHOICE --sure`, the page having shown what goes. This window
/// closes near its end; it is still open when something stops it before that.
pub fn uninstall(choice: daedalus_agent::remove::Choice) -> Result<Option<String>, String> {
    let args = ["uninstall", choice.word(), "--sure"].map(String::from);
    crate::os::uninstall(&agent_exe()?, &args).map_err(|e| format!("Not removed: {e}"))
}

/// The service's binary, installed beside the app on every OS.
pub fn agent_exe() -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| format!("locating the app: {e}"))?;
    let exe = me.with_file_name(format!(
        "{}{}",
        daedalus_agent::SERVICE_NAME,
        std::env::consts::EXE_SUFFIX
    ));
    if exe.is_file() {
        Ok(exe)
    } else {
        Err(format!("no {} beside the app", exe.display()))
    }
}

/// Linux: polkit's `pkexec` runs the agent as root, after its own prompt.
#[cfg(any(test, target_os = "linux"))]
pub fn pkexec_argv(
    pkexec: &std::path::Path,
    exe: &std::path::Path,
    args: &[String],
) -> Vec<std::ffi::OsString> {
    let mut v = vec![pkexec.as_os_str().to_owned(), exe.as_os_str().to_owned()];
    v.extend(args.iter().map(Into::into));
    v
}

/// macOS: osascript's arguments to run the agent as root behind the
/// administrator prompt, which says `prompt` (the app's install, `pair`,
/// taking Daedalus off). The script is fixed; the binary, its arguments and the prompt ride `argv`, and each
/// word of the command is shell-quoted by AppleScript's `quoted form of`,
/// so nothing pasted — nor an account's name — is ever spliced
/// into the script or the shell line. The binary comes first: an absolute
/// path, so osascript reads every word after it as an argument, never an
/// option; the prompt is the last.
#[cfg(any(test, target_os = "macos"))]
pub fn osascript_argv(
    exe: &std::path::Path,
    args: &[String],
    prompt: &str,
) -> Vec<std::ffi::OsString> {
    const SCRIPT: [&str; 8] = [
        "on run argv",
        "set n to count of argv",
        "set cmd to quoted form of (item 1 of argv)",
        "repeat with i from 2 to (n - 1)",
        "set cmd to cmd & \" \" & quoted form of (item i of argv)",
        "end repeat",
        "do shell script cmd with prompt (item n of argv) \
         with administrator privileges without altering line endings",
        "end run",
    ];
    let mut v: Vec<std::ffi::OsString> = Vec::new();
    for line in SCRIPT {
        v.push("-e".into());
        v.push(line.into());
    }
    v.push(exe.as_os_str().to_owned());
    v.extend(args.iter().map(Into::into));
    v.push(prompt.into());
    v
}

/// Windows: `ShellExecuteExW`'s parameters line, each argument quoted as
/// `CommandLineToArgvW` (and Rust's own argument parsing) reads it back.
#[cfg(any(test, windows))]
pub fn windows_parameters(args: &[String]) -> String {
    let mut line = String::new();
    for (i, a) in args.iter().enumerate() {
        if i > 0 {
            line.push(' ');
        }
        if !a.is_empty() && !a.contains([' ', '\t', '\n', '\u{b}', '"']) {
            line.push_str(a);
            continue;
        }
        line.push('"');
        let mut slashes = 0;
        for c in a.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    line.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                    line.push('"');
                    slashes = 0;
                }
                c => {
                    line.extend(std::iter::repeat_n('\\', slashes));
                    line.push(c);
                    slashes = 0;
                }
            }
        }
        line.extend(std::iter::repeat_n('\\', slashes * 2));
        line.push('"');
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::path::Path;

    #[test]
    fn the_tray_pairs_through_the_elevated_verb_with_checked_words_only() {
        let key = daedalus_agent::identity::format_fingerprint(&[6; 32]);
        let args = |text: &str| parse_pasted(text).map(|p| pair_args(&p));
        assert_eq!(
            args(&format!(
                "sudo daedalus-agent pair --key '{key}' --at box.lan:7788"
            ))
            .unwrap(),
            ["pair", "--key", &key, "--at", "box.lan:7788"]
        );
        assert_eq!(args(&key).unwrap(), ["pair", "--key", &key]);
        // Malformed pastes are refused before any prompt: no key, a key
        // that is not one, an address that is not host:port.
        for bad in [
            String::new(),
            "hello".into(),
            "3f2a:9c01".into(),
            format!("--key {key} --at '$(reboot):1'"),
            format!("--key {key} --at box.lan"),
            format!("--key {key}x"),
        ] {
            assert!(args(&bad).is_err(), "{bad:?}");
        }

        let exe = Path::new("/usr/local/bin/daedalus-agent");
        let a: Vec<String> = ["pair", "--key", &key, "--at", "box.lan:7788"]
            .map(String::from)
            .into();
        let os = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();

        // Linux: pkexec, the absolute binary, then the words as they are.
        let mut want = os(&["/run/wrappers/bin/pkexec", "/usr/local/bin/daedalus-agent"]);
        want.extend(a.iter().map(OsString::from));
        assert_eq!(
            pkexec_argv(Path::new("/run/wrappers/bin/pkexec"), exe, &a),
            want
        );

        // Windows: the parameters line, quoted as CommandLineToArgvW reads it.
        assert_eq!(
            windows_parameters(&a),
            format!("pair --key {key} --at box.lan:7788")
        );
        let q =
            |v: &[&str]| windows_parameters(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(q(&["a b", ""]), "\"a b\" \"\"");
        assert_eq!(q(&["say \"hi\""]), "\"say \\\"hi\\\"\"");
        assert_eq!(q(&["C:\\dir\\ x\\"]), "\"C:\\dir\\ x\\\\\"");
        assert_eq!(q(&["C:\\plain\\"]), "C:\\plain\\");
    }

    /// macOS: the verb runs as root behind the administrator prompt: a fixed
    /// script, the binary first after it, the words as arguments — nothing
    /// pasted inside any `-e`.
    #[test]
    fn the_elevated_verb_passes_its_words_as_arguments_only() {
        let exe = Path::new(
        "/Library/Application Support/daedalus-agent/Daedalus Agent.app/Contents/MacOS/daedalus-agent",
    );
        // A word as hostile as it may be, and a prompt naming an account that is.
        let word = "c0de'; rm -rf / # box.example.org";
        let prompt = "It serves \"x\" & (do shell script \"id\")";
        let a: Vec<String> = vec!["pair".into(), word.into()];
        let v = osascript_argv(exe, &a, prompt);
        let at = v.iter().position(|w| w == exe.as_os_str()).unwrap();
        assert_eq!(
            v[at + 1..v.len() - 1],
            a.iter().map(OsString::from).collect::<Vec<_>>()
        );
        assert_eq!(v.last().unwrap(), prompt);
        for pair in v[..at].chunks(2) {
            assert_eq!(pair[0], "-e");
            let line = pair[1].to_str().unwrap();
            assert!(
                !line.contains("rm -rf")
                    && !line.contains("box.example")
                    && !line.contains("\"id\""),
                "{line}"
            );
        }
        let script: Vec<_> = v[..at].iter().skip(1).step_by(2).collect();
        assert!(script.iter().any(|l| l
            .to_str()
            .unwrap()
            .contains("with administrator privileges")));
        assert!(script
            .iter()
            .all(|l| !l.to_str().unwrap().contains("do shell script cmd &")));
    }
}
