//! Every place in the code that makes something on a computer, and the lines
//! of `list.rs` that take it away. A new one fails the test here until it has
//! been given a line: that is the whole point of it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::list::{linux, macos, windows, Where};

/// What makes a file, a folder, a link, a job or an account.
const CALLS: &[&str] = &[
    "create_dir(",
    "create_dir_all(",
    "DirBuilder::new(",
    "create_private(",
    "write_atomic(",
    "fs::write(",
    "File::create(",
    "OpenOptions::new(",
    "fs::copy(",
    "fs::symlink(",
    "directory(",
    "UnixListener::bind(",
    "bootstrap",
    "enable-linger",
    "create_service(",
    "CreateShortcut",
    "\"add\"",
    "accounts(",
    "init_logging_to(",
    // The scripts', and the small Linux's program.
    "mkdir ",
    "ln -s",
    "createDirectory(",
    ".write(to:",
    "New-Item",
    "-OutFile",
];

/// By file: how many such calls are in it, and the lines of the list for what
/// they make. The words after `=` say why there is none.
const MADE: &[(&str, usize, &str)] = &[
    ("app/src/device.rs", 2, "user"),
    ("app/src/door.rs", 1, "user"),
    ("app/src/doorbell.rs", 2, "user"),
    ("app/src/keep.rs", 5, "user"),
    ("app/src/machine.rs", 2, "user"),
    ("app/src/main.rs", 3, "user window"),
    ("app/src/os.rs", 2, "user"),
    ("app/src/os/linux.rs", 1, "user"),
    ("app/src/os/macos.rs", 1, "user"),
    ("app/src/prefs.rs", 2, "user"),
    (
        "app/src/report.rs",
        1,
        "= a person saves it among their downloads",
    ),
    ("install.ps1", 2, "program"),
    ("install.sh", 3, "program shared"),
    ("macos/linux/helper.swift", 3, "apps-data"),
    ("src/bin/daedalus-agent.rs", 1, "config"),
    ("src/claude/gcroot.rs", 1, "user"),
    ("src/claude/logs.rs", 2, "user logs"),
    ("src/claude/recovery.rs", 2, "user"),
    ("src/claude/sessions/verbs.rs", 2, "user jobs"),
    ("src/claude/supervisor/mod.rs", 2, "user jobs"),
    ("src/core/config.rs", 7, "config"),
    ("src/core/logging.rs", 1, "logs"),
    ("src/core/paths.rs", 1, "data"),
    ("src/core/state.rs", 2, "data"),
    ("src/identity.rs", 2, "data"),
    ("src/line.rs", 1, "data"),
    ("src/meeting/number.rs", 1, "data"),
    (
        "src/node/containers/mod.rs",
        11,
        "apps-switch apps-record apps-secrets",
    ),
    ("src/node/front/hosts.rs", 1, "app-names"),
    ("src/node/front/mod.rs", 1, "data"),
    ("src/node/jobs.rs", 1, "data"),
    ("src/node/orders.rs", 2, "orders"),
    ("src/node/providers/install.rs", 3, "providers"),
    ("src/node/providers/power.rs", 2, "providers"),
    ("src/node/runners/mod.rs", 4, "runners"),
    ("src/node/update/slot.rs", 4, "program"),
    ("src/node/update/swap.rs", 1, "program"),
    ("src/node/tunnel/mod.rs", 1, "data"),
    (
        "src/os/linux/containers.rs",
        21,
        "apps-running apps-made-again apps-data apps-account shared",
    ),
    ("src/os/linux/inside.rs", 1, "apps-data"),
    ("src/os/linux/lemonade.rs", 1, "logs"),
    (
        "src/os/linux/systemd.rs",
        10,
        "jobs lingering units shared data program",
    ),
    ("src/os/macos/jobs.rs", 6, "user"),
    ("src/os/macos/launchd.rs", 11, "jobs units program data"),
    ("src/os/macos/lemonade.rs", 2, "logs"),
    ("src/os/macos/linux.rs", 5, "apps-made-again apps-data"),
    ("src/os/macos/runner.rs", 6, "runners runners-user jobs"),
    ("src/os/macos/telemetry/run.rs", 1, "= it is only read"),
    ("src/os/neighbours.rs", 1, "sockets"),
    ("src/os/unix.rs", 4, "sockets data"),
    ("src/os/windows/acl.rs", 1, "logs"),
    ("src/os/windows/jobs.rs", 5, "user"),
    ("src/os/windows/lemonade.rs", 1, "logs user"),
    ("src/os/windows/mod.rs", 1, "data"),
    ("src/os/windows/service.rs", 3, "jobs registry units"),
    ("src/remove/mod.rs", 4, "marker made"),
    ("src/service/mod.rs", 2, "data"),
    ("src/session.rs", 2, "user"),
    ("src/tools/keep.rs", 1, "tools"),
    ("src/tools/mod.rs", 2, "tools"),
    (
        "tools/src/found.rs",
        3,
        "= tests, or the words of an installer",
    ),
    ("tools/src/place.rs", 9, "tools"),
    ("tools/src/unpack.rs", 6, "tools"),
    ("src/ts.rs", 2, "= a test writes it, in the repository"),
    (
        "src/util.rs",
        2,
        "= the file beside another one, which the lists name with it",
    ),
    ("src/who.rs", 1, "data"),
];

/// The parts of the computer that keeps the home. On a server nix says where
/// they write; on any other computer all of it is in the one folder of the
/// line `home` (controller/home.rs `settle`).
const HOME: &[&str] = &[
    "src/controller",
    "src/service/web",
    "src/service/controller",
];

fn sources(dir: &Path, all: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let (path, name) = (e.path(), e.file_name().into_string().unwrap());
        if path.is_dir() {
            if name != "tests" && name != "fixtures" {
                sources(&path, all);
            }
        } else if name.ends_with(".rs") && !name.contains("test") && name != "made.rs" {
            all.push(path);
        }
    }
}

/// How many of `CALLS` are in a file, its tests and comments left out.
fn calls(text: &str) -> usize {
    // From where its tests begin: a module that is in the file itself.
    let tests = text.match_indices("#[cfg(test)]\nmod ");
    let tests = tests.map(|(at, _)| at).find(|at| {
        let line = text[*at..].lines().nth(1);
        line.is_some_and(|l| l.ends_with('{'))
    });
    let own = &text[..tests.unwrap_or(text.len())];
    let code = own.lines().map(str::trim_start).filter(|l| {
        // A function of that name is not a call of it.
        !l.starts_with("//") && !l.starts_with('#') && !l.contains("fn ")
    });
    code.map(|l| CALLS.iter().map(|c| l.matches(c).count()).sum::<usize>())
        .sum()
}

#[test]
fn everything_that_is_made_is_on_the_list() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![
        here.join("install.sh"),
        here.join("install.ps1"),
        here.join("macos/linux/helper.swift"),
    ];
    for dir in ["src", "app/src", "core/src", "tools/src"] {
        sources(&here.join(dir), &mut files);
    }
    let mut found = BTreeMap::new();
    for file in files {
        let name = file.strip_prefix(here).unwrap().display().to_string();
        let n = calls(&std::fs::read_to_string(&file).unwrap());
        if n > 0 && !HOME.iter().any(|s| name.starts_with(s)) {
            found.insert(name, n);
        }
    }
    let known: BTreeMap<String, usize> = MADE.iter().map(|m| (m.0.to_string(), m.1)).collect();
    let differ: Vec<String> = found
        .keys()
        .chain(known.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|f| found.get(*f) != known.get(*f))
        .map(|f| {
            let n = |m: &BTreeMap<String, usize>| m.get(f).copied().unwrap_or(0);
            format!("  {f}: {} here, {} in the table", n(&found), n(&known))
        })
        .collect();
    assert!(
        differ.is_empty(),
        "something new is made on a computer, or no longer is. Give it a line in \
         remove/list.rs, so that \"Remove everything\" takes it away, and count it in \
         remove/made.rs:\n{}",
        differ.join("\n")
    );
}

#[test]
fn every_line_the_table_names_is_there() {
    let w = Where {
        root: "/".into(),
        config: "/c".into(),
        data: "/d".into(),
        homes: vec!["/h".into()],
        home: false,
        made: vec!["/m".into()],
    };
    let all = [linux(&w), macos(&w), windows(&w)].concat();
    let ids: BTreeSet<&str> = all.iter().map(|t| t.id).collect();
    for (file, _, lines) in MADE.iter().filter(|m| !m.2.starts_with('=')) {
        for id in lines.split(' ') {
            assert!(ids.contains(id), "{file} names {id}, which no list has");
        }
    }
}
