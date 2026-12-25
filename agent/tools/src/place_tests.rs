//! Putting a tool in place, each way it can go wrong. The program is a shell
//! script that says its version.

use super::*;
use crate::file::read;
use crate::unpack::tests::{folder, tgz};
use std::cell::{Cell, RefCell};
use std::process::Command;

const SYSTEM: &str = "linux-x64";

fn tool() -> Tool {
    read(
        "thing",
        r#"{
          "name": "Thing", "command": "thing", "notes": "https://example.org/",
          "version": ["--version"], "env": {"THING_HOME": "it's here"},
          "maker": {"kind": "github", "newest": "https://example.org/n",
                    "says": "https://example.org/{version}", "tag": "v{version}"},
          "builds": {"linux-x64": {"name": "x", "url": "https://example.org/x",
                     "packed": "tar.gz", "program": "thing-{version}/thing"}},
          "installers": []
        }"#,
    )
    .unwrap()
}

fn spot(d: &Path) -> Spot {
    Spot {
        // A name a shell would trip over.
        root: d.join("a person's $tools"),
        bin: d.join("bin"),
        windows: false,
        local: None,
    }
}

/// The maker's download of a version; the program says `says`.
fn download(version: &str, says: &str) -> Vec<u8> {
    let script = format!("#!/bin/sh\necho \"thing v{says} $THING_HOME $1\"\n");
    tgz(&[(
        &format!("thing-{version}/thing"),
        tar::EntryType::Regular,
        0o755,
        &script,
    )])
}

/// Another test starting a program at that moment holds the new file open for
/// writing until its own starts: asked again.
fn output(c: &mut Command) -> std::io::Result<std::process::Output> {
    for _ in 0..50 {
        match c.output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            done => return done,
        }
    }
    c.output()
}

fn ask(p: &Path) -> Option<String> {
    let out = output(Command::new(p).arg("--version")).ok()?;
    version::said(&String::from_utf8_lossy(&out.stdout))
}

fn put_with(
    s: &Spot,
    version: &str,
    take_over: bool,
    fetch: &mut dyn FnMut(&Path) -> Result<(), String>,
    step: &mut dyn FnMut(Step),
) -> Result<(), String> {
    let mut hands = Hands {
        fetch,
        ask: &ask,
        busy: &|_| false,
        step,
    };
    s.put(&tool(), SYSTEM, version, take_over, &mut hands)
}

fn put(s: &Spot, version: &str) -> Result<(), String> {
    let v = version.to_string();
    let mut fetch = move |p: &Path| fs::write(p, download(&v, &v)).map_err(|e| said(&e));
    put_with(s, version, false, &mut fetch, &mut |_| {})
}

fn runs(s: &Spot) -> String {
    let out = output(Command::new(s.starter(&tool())).arg("a b")).unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn ours(v: &str, before: Option<&str>) -> Stands {
    Stands::Ours {
        version: v.into(),
        before: before.map(Into::into),
    }
}

fn versions(s: &Spot) -> Vec<String> {
    let mut all: Vec<_> = fs::read_dir(s.root.join("thing"))
        .into_iter()
        .flatten()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

#[test]
fn a_new_version_keeps_the_one_before_and_going_back_needs_no_download() {
    let s = spot(&folder("place-back"));
    put(&s, "1.0.0").unwrap();
    assert_eq!(runs(&s), "thing v1.0.0 it's here a b");
    assert_eq!(s.stands(&tool()), ours("1.0.0", None));
    put(&s, "1.1.0").unwrap();
    put(&s, "1.2.0").unwrap();
    assert_eq!(s.stands(&tool()), ours("1.2.0", Some("1.1.0")));
    assert_eq!(versions(&s), ["1.1.0", "1.2.0"]);
    let mut none = |_: &Path| Err("no network".to_string());
    put_with(&s, "1.1.0", false, &mut none, &mut |_| {}).unwrap();
    assert_eq!(runs(&s), "thing v1.1.0 it's here a b");
    assert_eq!(s.stands(&tool()), ours("1.1.0", Some("1.2.0")));
    assert!(!s.root.join("new/thing").exists());
}

#[test]
fn a_download_that_is_wrong_changes_nothing() {
    let s = spot(&folder("place-wrong"));
    put(&s, "1.0.0").unwrap();
    type Fetch = Box<dyn FnMut(&Path) -> Result<(), String>>;
    let cases: Vec<(&str, Fetch)> = vec![
        (
            "fingerprint",
            Box::new(|_| Err("its fingerprint is another".into())),
        ),
        (
            "cut short",
            Box::new(|p| {
                let all = download("1.1.0", "1.1.0");
                fs::write(p, &all[..all.len() / 2]).unwrap();
                Ok(())
            }),
        ),
        (
            "another version",
            Box::new(|p| fs::write(p, download("1.1.0", "6.6.6")).map_err(|e| said(&e))),
        ),
        (
            "does not run",
            Box::new(|p| {
                let bytes = tgz(&[(
                    "thing-1.1.0/thing",
                    tar::EntryType::Regular,
                    0o755,
                    "\x7fELF not for here",
                )]);
                fs::write(p, bytes).map_err(|e| said(&e))
            }),
        ),
        (
            "no program",
            Box::new(|p| fs::write(p, download("9.9.9", "1.1.0")).map_err(|e| said(&e))),
        ),
    ];
    for (what, mut fetch) in cases {
        let r = put_with(&s, "1.1.0", false, &mut fetch, &mut |_| {});
        assert!(r.is_err(), "{what}");
        assert_eq!(s.stands(&tool()), ours("1.0.0", None), "{what}");
        assert_eq!(versions(&s), ["1.0.0"], "{what}");
        assert!(!s.root.join("new/thing").exists(), "{what}");
        assert_eq!(runs(&s), "thing v1.0.0 it's here a b", "{what}");
    }
}

/// Run on a small disk of its own: `DAEDALUS_SMALL_DISK` names a tmpfs of a
/// few MB (agent/README.md).
#[test]
fn a_full_disk_says_so_and_changes_nothing() {
    let Some(d) = std::env::var_os("DAEDALUS_SMALL_DISK") else {
        return;
    };
    let s = spot(Path::new(&d));
    put(&s, "1.0.0").unwrap();
    let filler = Path::new(&d).join("filler");
    let mut f = fs::File::create(&filler).unwrap();
    while std::io::Write::write_all(&mut f, &[7u8; 4096]).is_ok() {}
    let r = put(&s, "1.1.0");
    assert_eq!(r.unwrap_err(), "the disk is full");
    // Full while it unpacks: the download fits, what it holds does not.
    f.set_len(f.metadata().unwrap().len() - (64 << 10)).unwrap();
    let mut big = |p: &Path| {
        let text = format!("#!/bin/sh\necho v1.1.0\n#{}", "x".repeat(1 << 20));
        let bytes = tgz(&[("thing-1.1.0/thing", tar::EntryType::Regular, 0o755, &text)]);
        fs::write(p, bytes).map_err(|e| said(&e))
    };
    let r = put_with(&s, "1.1.0", false, &mut big, &mut |_| {});
    assert_eq!(r.unwrap_err(), "the disk is full");
    assert_eq!(s.stands(&tool()), ours("1.0.0", None));
    assert_eq!(runs(&s), "thing v1.0.0 it's here a b");
    fs::remove_file(filler).unwrap();
    put(&s, "1.1.0").unwrap();
    assert_eq!(runs(&s), "thing v1.1.0 it's here a b");
}

#[test]
fn a_copy_that_is_not_ours_stays_until_it_is_handed_over_and_comes_back() {
    let s = spot(&folder("place-theirs"));
    let t = tool();
    fs::create_dir_all(&s.bin).unwrap();
    // A link, as most installers leave one, to a file that is nowhere.
    std::os::unix::fs::symlink("/theirs/thing", s.starter(&t)).unwrap();
    assert!(put(&s, "1.0.0").unwrap_err().contains("another copy"));
    s.remove(&t, &|_| false).unwrap();
    assert_eq!(
        fs::read_link(s.starter(&t)).unwrap(),
        Path::new("/theirs/thing")
    );

    let mut fetch = |p: &Path| fs::write(p, download("1.0.0", "1.0.0")).map_err(|e| said(&e));
    put_with(&s, "1.0.0", true, &mut fetch, &mut |_| {}).unwrap();
    assert_eq!(s.stands(&t), ours("1.0.0", None));

    // Its own installer puts a copy there again: that is a new one, and the
    // old word does not cover it.
    fs::remove_file(s.starter(&t)).unwrap();
    fs::write(s.starter(&t), "theirs, later").unwrap();
    assert!(put_with(&s, "1.0.0", true, &mut fetch, &mut |_| {}).is_err());
    s.remove(&t, &|_| false).unwrap();
    assert_eq!(fs::read_to_string(s.starter(&t)).unwrap(), "theirs, later");
    fs::remove_file(s.starter(&t)).unwrap();

    // Given back.
    s.remove(&t, &|_| false).unwrap();
    assert_eq!(
        fs::read_link(s.starter(&t)).unwrap(),
        Path::new("/theirs/thing")
    );
    assert!(!s.holds(&t));
}

#[test]
fn a_tool_that_runs_keeps_its_files() {
    let s = spot(&folder("place-busy"));
    for v in ["1.0.0", "1.1.0"] {
        put(&s, v).unwrap();
    }
    let running = s.root.join("thing/1.0.0");
    let is_busy = Cell::new(true);
    let busy = |p: &Path| is_busy.get() && p == running;
    let mut fetch = |p: &Path| fs::write(p, download("1.2.0", "1.2.0")).map_err(|e| said(&e));
    let mut hands = Hands {
        fetch: &mut fetch,
        ask: &ask,
        busy: &busy,
        step: &mut |_| {},
    };
    s.put(&tool(), SYSTEM, "1.2.0", false, &mut hands).unwrap();
    assert_eq!(versions(&s), ["1.0.0", "1.1.0", "1.2.0"]);
    is_busy.set(false);
    s.tidy(&tool(), &busy);
    assert_eq!(versions(&s), ["1.1.0", "1.2.0"]);
}

/// Every step of a change, and what the disk was like at each.
fn steps(from: Option<&str>, take_over: bool) -> usize {
    let s = spot(&folder("place-steps"));
    start(&s, from, take_over);
    let n = RefCell::new(0);
    let mut fetch = |p: &Path| fs::write(p, download("1.1.0", "1.1.0")).map_err(|e| said(&e));
    put_with(&s, "1.1.0", take_over, &mut fetch, &mut |_| {
        *n.borrow_mut() += 1
    })
    .unwrap();
    n.into_inner()
}

fn start(s: &Spot, from: Option<&str>, theirs: bool) {
    if let Some(v) = from {
        put(s, v).unwrap();
    }
    if theirs {
        fs::create_dir_all(&s.bin).unwrap();
        fs::write(s.starter(&tool()), "#!/bin/sh\necho theirs\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(s.starter(&tool()), fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// The process that is cut: it ends at once at its n-th step, as with the
/// power gone.
#[test]
fn cut_here() {
    let Some(d) = std::env::var_os("TOOLS_CUT_IN") else {
        return;
    };
    let at: usize = std::env::var("TOOLS_CUT_AT").unwrap().parse().unwrap();
    let take_over = std::env::var_os("TOOLS_CUT_THEIRS").is_some();
    let mut n = 0;
    let mut fetch = |p: &Path| fs::write(p, download("1.1.0", "1.1.0")).map_err(|e| said(&e));
    let _ = put_with(
        &spot(Path::new(&d)),
        "1.1.0",
        take_over,
        &mut fetch,
        &mut |_| {
            n += 1;
            if n == at {
                std::process::abort();
            }
        },
    );
}

#[test]
fn a_power_cut_between_any_two_steps_leaves_the_old_or_the_new() {
    for (from, theirs) in [(Some("1.0.0"), false), (None, false), (None, true)] {
        let all = steps(from, theirs);
        assert!(all >= 6);
        for at in 1..=all {
            let d = folder(&format!("place-cut-{}-{theirs}-{at}", from.is_some()));
            let s = spot(&d);
            start(&s, from, theirs);
            let mut c = Command::new(std::env::current_exe().unwrap());
            c.args(["--exact", "place::tests::cut_here", "--nocapture"])
                .env("TOOLS_CUT_IN", &d)
                .env("TOOLS_CUT_AT", at.to_string());
            if theirs {
                c.env("TOOLS_CUT_THEIRS", "1");
            }
            assert!(!c.output().unwrap().status.success());
            // Right after: the old one, theirs, the new one, or (their copy
            // moved, the starter not written yet) nothing for that moment.
            match s.stands(&tool()) {
                Stands::Ours { version, .. } if version == "1.1.0" => {
                    assert!(runs(&s).contains("v1.1.0"));
                }
                Stands::Ours { version, .. } => {
                    assert_eq!((version.as_str(), from), ("1.0.0", Some("1.0.0")));
                    assert!(runs(&s).contains("v1.0.0"));
                }
                Stands::Others(_) => assert!(theirs && runs(&s) == "theirs"),
                Stands::Nothing => assert!(from.is_none()),
            }
            // The next look finishes it, and nothing is left behind.
            let mut fetch =
                |p: &Path| fs::write(p, download("1.1.0", "1.1.0")).map_err(|e| said(&e));
            put_with(&s, "1.1.0", theirs, &mut fetch, &mut |_| {}).unwrap();
            assert_eq!(s.stands(&tool()), ours("1.1.0", from));
            assert!(!s.root.join("new/thing").exists());
            let want: Vec<String> = from.into_iter().chain(["1.1.0"]).map(Into::into).collect();
            assert_eq!(versions(&s), want);
            if theirs {
                s.remove(&tool(), &|_| false).unwrap();
                assert_eq!(runs(&s), "theirs");
            }
        }
    }
}

#[test]
fn a_version_whose_files_were_damaged_is_fetched_again() {
    let s = spot(&folder("place-damaged"));
    put(&s, "1.0.0").unwrap();
    put(&s, "1.1.0").unwrap();
    let old = s.program(&tool(), SYSTEM, "1.0.0").unwrap();
    fs::write(&old, "").unwrap();
    put(&s, "1.0.0").unwrap();
    assert!(runs(&s).contains("v1.0.0"));
}

#[test]
fn a_starter_for_windows() {
    let s = Spot {
        root: "/u/José 100%/AppData/Local/tools".into(),
        bin: "/u/José 100%/.local/bin".into(),
        windows: true,
        local: Some(("LOCALAPPDATA".into(), "/u/José 100%/AppData/Local".into())),
    };
    let t = tool();
    let program = s.root.join("thing/1.0.0/thing.exe");
    let text = s.text(&t, &program, "1.0.0", Some("0.9.0")).unwrap();
    assert_eq!(
        text,
        "@echo off\r\nrem Put here from the list of tools: thing 1.0.0 0.9.0\r\nsetlocal\r\n\
         set \"THING_HOME=it's here\"\r\n\"%LOCALAPPDATA%\\tools\\thing\\1.0.0\\thing.exe\" %*\r\n\
         exit /b %ERRORLEVEL%\r\n"
    );
    assert!(s.starter(&t).ends_with("thing.cmd"));
    // Read back as ours, wherever it is written.
    let d = folder("place-windows");
    let here = Spot {
        bin: d.clone(),
        ..s
    };
    fs::write(d.join("thing.cmd"), text).unwrap();
    assert_eq!(here.stands(&t), ours("1.0.0", Some("0.9.0")));
    fs::remove_file(d.join("thing.cmd")).unwrap();
    fs::write(d.join("thing.exe"), "theirs").unwrap();
    assert!(matches!(here.stands(&t), Stands::Others(f) if f.len() == 1));
}
