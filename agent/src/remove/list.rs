//! Everything Daedalus makes on a computer, and who takes it away: the one
//! list the removal works from, for each system. A place in the code that
//! makes something new and is not in `made.rs` fails a test there, which asks
//! for a line here.
//!
//! Three rules. A folder with our name is still asked what is in it: only
//! names we know go, and what a person put there stays. A folder others use
//! too goes only when install made it (`made.json`) and nothing is in it.
//! What the system holds for us (a service, an account) is taken away by
//! `os::svc::Leaving`, and is a line here all the same.
//!
//! The order is the order it is done in (remove/mod.rs).

use std::path::{Path, PathBuf};

use daedalus_names as names;

/// Where things are on this computer. Under a folder of their own in a test.
#[derive(Clone, Debug, PartialEq)]
pub struct Where {
    /// `/`, or a test's folder: before every path of the system's.
    pub root: PathBuf,
    /// The folder config.toml is in, and the one it moved the rest to.
    pub config: PathBuf,
    pub data: PathBuf,
    /// Each person's home folder.
    pub homes: Vec<PathBuf>,
    /// This computer keeps the home's settings.
    pub home: bool,
    /// Shared folders that were not there before install, from `made.json`.
    pub made: Vec<PathBuf>,
}

impl Where {
    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path.trim_start_matches(['/', '\\']))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Is {
    /// One file, or a link that we made.
    File(PathBuf),
    /// A folder that is ours with all in it.
    Folder(PathBuf),
    /// In this folder, what has one of these names (`*` is anything), files
    /// alone; then the folder, once nothing is in it.
    Files(PathBuf, &'static [&'static str]),
    /// A link, if it leads into this folder of ours.
    Link(PathBuf, PathBuf),
    /// A folder others use too.
    Shared(PathBuf),
    /// The tools of the home's list, and the folder their starters are in.
    /// They go as one that left the list does: a copy that was handed over is
    /// back (daedalus-tools `place.rs`).
    Tools {
        root: PathBuf,
        bin: PathBuf,
        windows: bool,
    },
    /// The system's own, which `os::svc::Leaving` takes away.
    System,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    /// Names it in `made.rs`.
    pub id: &'static str,
    /// What it is, for a person. Those with the same words are one line.
    pub what: &'static str,
    pub is: Is,
    /// A person's data: it stays with "Keep my data".
    pub data: bool,
    /// Whose home it is in: no link below that is followed.
    pub home: Option<PathBuf>,
}

pub const PROGRAM: &str = "Daedalus itself";
pub const STARTS: &str = "What starts Daedalus by itself";
pub const SETTINGS: &str = "What Daedalus knows of this computer and your home";
pub const HOME: &str = "Your home: who belongs to it, and its settings";
pub const LOGS: &str = "Its logs";
pub const APPS: &str = "The programs your apps ran with";
pub const DATA: &str = "What your apps keep";
pub const WINDOW: &str = "What the Daedalus window kept";
pub const TOOLS: &str = "The tools Daedalus put here";
pub const RUNNERS: &str = "What builds for GitHub left here";
pub const SHARED: &str = "Folders that were made for it";

/// Beside the tools themselves.
const TOOL_FILES: &[&str] = &["lock", "picked.json", HALF];

/// What is written beside a file before it takes its place (util.rs).
const HALF: &str = ".*.tmp";

/// The first line: with it done nothing of ours starts anything again.
pub const JOBS: &str = "jobs";
/// The window closes: all but what it uses is gone by then.
pub const WINDOW_OPEN: &str = "window-open";

/// The word that a removal began (`remove::Marker`).
pub const MARKER: &str = "removing.json";
/// The shared folders install made.
pub const MADE: &str = "made.json";

/// The files in the data folder.
const DATA_FILES: &[&str] = &[
    "identity.key",
    "identity.next.key",
    "rotation.json",
    "policy.json",
    "state.json",
    "session.json",
    "installer.json",
    "tunnel.toml",
    "who.json",
    "who-heard.json",
    "line.json",
    "home-line.json",
    "home-apps.json",
    "front.json",
    "jobs.json",
    "address-number",
    "agent.lock",
    "linux-pin.json",
    HALF,
];
const LOG_FILES: &[&str] = &[
    "agent.log*",
    "tray.log*",
    "launchd.log",
    "lemonade-install.log",
    "claude-rc.log*",
    "claude-session-*.log*",
    HALF,
];
/// A person's own part: the session's and the window's.
const USER_FILES: &[&str] = &[
    "session.log*",
    "claude-rc.log*",
    "claude-session-*.log*",
    "claude-recovery.json",
    "session*.lock",
    "tray.log*",
    "tray.err",
    "tray.lock",
    "status.json",
    "lemonade-install.log",
    "prefs.json",
    "device",
    "window.sock",
    HALF,
];

struct List<'a> {
    w: &'a Where,
    all: Vec<Thing>,
    home: Option<PathBuf>,
    windows: bool,
}

impl List<'_> {
    fn put(&mut self, id: &'static str, what: &'static str, is: Is) -> &mut Thing {
        self.all.push(Thing {
            id,
            what,
            is,
            data: false,
            home: self.home.clone(),
        });
        self.all.last_mut().expect("just put there")
    }

    fn system(&mut self, id: &'static str, what: &'static str) -> &mut Thing {
        self.put(id, what, Is::System)
    }

    /// What a home folder has of it. `state` and `logs` below it, and the
    /// folders the window's own engine makes, all of its identifier's name.
    fn user(&mut self, state: &str, logs: &str, window: &[&str]) {
        for home in self.w.homes.clone() {
            self.home = Some(home.clone());
            let state = home.join(state);
            for dir in ["gcroots", "jobs", "holder", "kept"] {
                self.put("user", WINDOW, Is::Folder(state.join(dir)));
            }
            let tools = state.join("tools");
            let bin = home.join(".local").join("bin");
            let is = Is::Tools {
                root: tools.clone(),
                bin,
                windows: self.windows,
            };
            self.put("tools", TOOLS, is);
            self.put("tools", TOOLS, Is::Files(tools, TOOL_FILES));
            let logs = home.join(logs);
            self.put("user", WINDOW, Is::Files(logs.clone(), USER_FILES));
            if logs != state {
                self.put("user", WINDOW, Is::Files(state, USER_FILES));
            }
            for path in window {
                self.put("window", WINDOW, Is::Folder(home.join(path)));
            }
            self.home = None;
        }
    }

    /// The data folder, all but what is taken away last.
    fn data(&mut self) {
        let data = self.w.data.clone();
        let apps = data.join("containers");
        self.put("apps-switch", APPS, Is::File(apps.join("on")));
        self.put("apps-switch", APPS, Is::File(apps.join("remove")));
        // They go with the home that gave them.
        self.put("orders", SETTINGS, Is::File(apps.join("orders.json")));
        // The secrets, their notes, and where each folder is.
        self.put("apps-secrets", DATA, Is::Folder(apps.join("secrets")))
            .data = true;
        let record: &[&str] = &["places.json", "state.json", HALF];
        self.put("apps-record", DATA, Is::Files(apps, record)).data = true;

        // The home, where this computer started one (controller/home.rs). Its
        // pages came with the program; the rest is nowhere else.
        let home = data.join("home");
        self.put("home", PROGRAM, Is::Folder(home.join("pages")));
        self.put("home", HOME, Is::Folder(home)).data = true;

        let runners = data.join("runners");
        for dir in ["cache", "jobs"] {
            self.put("runners", RUNNERS, Is::Folder(runners.join(dir)));
        }
        let files: &[&str] = &["active.json", HALF];
        self.put("runners", RUNNERS, Is::Files(runners, files));
        let providers = data.join("providers");
        self.put(
            "providers",
            SETTINGS,
            Is::Folder(providers.join("lemonade")),
        );
        let files: &[&str] = &["lemonade-install.json", "lemonade-power.json", HALF];
        self.put("providers", SETTINGS, Is::Files(providers, files));
        self.put(
            "sockets",
            SETTINGS,
            Is::Files(data.join("run"), &["*.sock"]),
        );
        self.put("logs", LOGS, Is::Files(data.join("logs"), LOG_FILES));
        self.put("data", SETTINGS, Is::Files(data, DATA_FILES)).data = self.w.home;
    }

    /// Folders others use too that the program itself is in: the very last.
    fn programs_folders(&self) -> impl Fn(&Path) -> bool {
        let all = [self.w.at("/opt"), self.w.at("/usr/local")];
        move |dir| all.iter().any(|p| dir.starts_with(p))
    }

    fn shared(&mut self, which: impl Fn(&Path) -> bool) {
        for dir in self.w.made.clone() {
            if which(&dir) {
                self.home = self.w.homes.iter().find(|h| dir.starts_with(h)).cloned();
                self.put("shared", SHARED, Is::Shared(dir));
                self.home = None;
            }
        }
    }

    /// The last of it: with these gone nothing here knows that a removal
    /// began, and nothing but the program is left to remove.
    fn last_of_data(&mut self) {
        let (config, data) = (self.w.config.clone(), self.w.data.clone());
        let program = self.programs_folders();
        self.shared(|dir| !program(dir));
        self.put("made", SETTINGS, Is::File(data.join(MADE)));
        self.put("config", SETTINGS, Is::File(config.join("config.toml")))
            .data = self.w.home;
        self.put("marker", SETTINGS, Is::File(config.join(MARKER)));
        let none: &[&str] = &[];
        if data != config {
            self.put("data", SETTINGS, Is::Files(data, none));
        }
        self.put("data", SETTINGS, Is::Files(config, none));
    }
}

/// What the updater has beside a program while it changes it.
macro_rules! programs {
    ($($name:expr),*) => {
        &[$($name, concat!($name, ".new"), concat!($name, ".old*"), concat!($name, ".bad*"),
            concat!($name, ".download")),*]
    };
}

pub fn linux(w: &Where) -> Vec<Thing> {
    let mut l = List {
        w,
        all: vec![],
        home: None,
        windows: false,
    };
    const UNIT: &str = concat!(names::service!(), ".service");
    const SESSION: &str = concat!(names::service!(), "-session.service");
    const APP: &str = concat!(names::service!(), "-tray.desktop");
    l.system(JOBS, STARTS);
    l.system("apps-running", APPS);
    let system = w.at("/etc/systemd/system");
    for path in [
        system.join("multi-user.target.wants").join(UNIT),
        system.join(UNIT),
        w.at("/etc/systemd/user").join(SESSION),
        w.at("/etc/xdg/autostart").join(APP),
        w.at("/usr/local/share/applications").join(APP),
    ] {
        l.put("units", STARTS, Is::File(path));
    }
    for home in &w.homes {
        l.home = Some(home.clone());
        let wants = home.join(".config/systemd/user/default.target.wants");
        l.put("units", STARTS, Is::File(wants.join(SESSION)));
        l.home = None;
    }

    l.system("lingering", STARTS);
    l.system("units", STARTS);

    let apps = w.at("/var/lib/daedalus-apps");
    for dir in ["home", "files", "cache"] {
        l.put("apps-made-again", APPS, Is::Folder(apps.join(dir)));
    }
    l.put(
        "apps-made-again",
        APPS,
        Is::Folder(w.at("/run/daedalus-agent-containers")),
    );
    l.put("apps-data", DATA, Is::Folder(apps.join("apps"))).data = true;
    l.put("apps-data", DATA, Is::Files(apps, &[])).data = true;
    l.system("apps-account", DATA).data = true;

    l.data();
    l.system(WINDOW_OPEN, WINDOW);
    l.user(
        concat!(".local/state/", names::service!()),
        concat!(".local/state/", names::service!()),
        &[
            concat!(".local/share/", names::mac_app!()),
            concat!(".cache/", names::mac_app!()),
            concat!(".config/", names::mac_app!()),
        ],
    );
    l.last_of_data();
    l.put(
        "program",
        PROGRAM,
        Is::Link(
            w.at("/usr/local/bin").join(names::SERVICE),
            w.at("/opt").join(names::SERVICE),
        ),
    );
    let bin = w.at("/opt").join(names::SERVICE).join("bin");
    // The window's program first: with ours gone, nothing is left to ask again.
    l.put(
        "program",
        PROGRAM,
        Is::Files(bin.clone(), programs!(names::tray!())),
    );
    l.put(
        "program",
        PROGRAM,
        Is::Files(bin.clone(), programs!(names::service!())),
    );
    l.put(
        "program",
        PROGRAM,
        Is::Files(bin.parent().unwrap_or(&bin).into(), &[]),
    );
    let program = l.programs_folders();
    l.shared(program);
    l.all
}

pub fn macos(w: &Where) -> Vec<Thing> {
    let mut l = List {
        w,
        all: vec![],
        home: None,
        windows: false,
    };
    const APP: &str = concat!(names::app!(), ".app");
    l.system(JOBS, STARTS);
    l.system("apps-running", APPS);
    for path in [
        w.at("/Library/LaunchDaemons")
            .join(concat!(names::mac_service!(), ".plist")),
        w.at("/Library/LaunchAgents")
            .join(concat!(names::mac_app!(), ".plist")),
    ] {
        l.put("units", STARTS, Is::File(path));
    }
    l.system("app-names", STARTS);

    // The small Linux: all of it but the disk, then the disk.
    let linux = w.data.join("linux");
    let own = linux.join("own");
    l.put("apps-made-again", APPS, Is::Folder(linux.join("images")));
    l.put("apps-data", DATA, Is::File(own.join("data.img")))
        .data = true;
    let files: &[&str] = &["*.sock", "*.img", "*.log*", "*.json", "mac", "lock", HALF];
    l.put("apps-data", DATA, Is::Files(own, files)).data = true;
    let files: &[&str] = &["job.plist", "machine.json", "image.json", "*.log*", HALF];
    l.put("apps-data", DATA, Is::Files(linux, files)).data = true;

    l.data();
    l.system(WINDOW_OPEN, WINDOW);
    l.user(
        concat!("Library/Application Support/", names::service!()),
        concat!("Library/Logs/", names::service!()),
        &[
            concat!("Library/WebKit/", names::mac_app!()),
            concat!("Library/Caches/", names::mac_app!()),
            concat!("Library/HTTPStorages/", names::mac_app!()),
            concat!("Library/Application Support/", names::mac_app!()),
            concat!(
                "Library/Saved Application State/",
                names::mac_app!(),
                ".savedState"
            ),
        ],
    );
    for home in &w.homes {
        l.home = Some(home.clone());
        for name in [
            concat!("Library/Preferences/", names::mac_app!(), ".plist"),
            concat!("Library/HTTPStorages/", names::mac_app!(), ".binarycookies"),
        ] {
            l.put("window", WINDOW, Is::File(home.join(name)));
        }
        let runners = home.join(".daedalus-runners");
        l.put("runners-user", RUNNERS, Is::Folder(runners));
        l.home = None;
    }
    l.system("app-dragged", PROGRAM);
    l.put("program", PROGRAM, Is::Folder(w.config.join(".update")));
    l.last_of_data();
    l.put(
        "program",
        PROGRAM,
        Is::Link(
            w.at("/usr/local/bin").join(names::SERVICE),
            w.config.clone(),
        ),
    );
    l.put("program", PROGRAM, Is::Folder(w.config.join(APP)));
    l.put("program", PROGRAM, Is::Files(w.config.clone(), &[]));
    let program = l.programs_folders();
    l.shared(program);
    l.all
}

pub fn windows(w: &Where) -> Vec<Thing> {
    let mut l = List {
        w,
        all: vec![],
        home: None,
        windows: true,
    };
    l.system(JOBS, STARTS);
    l.system("registry", STARTS);
    let menu = w
        .at("ProgramData/Microsoft/Windows/Start Menu/Programs")
        .join(concat!(names::app!(), ".lnk"));
    l.put("units", STARTS, Is::File(menu));
    l.data();
    l.system(WINDOW_OPEN, WINDOW);
    l.user(
        concat!("AppData/Local/", names::service!()),
        concat!("AppData/Local/", names::service!(), "/logs"),
        &[concat!("AppData/Local/", names::mac_app!())],
    );
    l.last_of_data();
    let bin = w.at("Program Files").join(names::SERVICE);
    l.put(
        "program",
        PROGRAM,
        Is::Files(bin.clone(), programs!(concat!(names::tray!(), ".exe"))),
    );
    l.put(
        "program",
        PROGRAM,
        Is::Files(bin, programs!(concat!(names::service!(), ".exe"))),
    );
    l.all
}

/// This computer's.
pub fn here(w: &Where) -> Vec<Thing> {
    if cfg!(target_os = "macos") {
        macos(w)
    } else if cfg!(windows) {
        windows(w)
    } else {
        linux(w)
    }
}

/// The path a thing is at, if it has one.
pub fn path(is: &Is) -> Option<&Path> {
    match is {
        Is::File(p)
        | Is::Link(p, _)
        | Is::Folder(p)
        | Is::Files(p, _)
        | Is::Shared(p)
        | Is::Tools { root: p, .. } => Some(p),
        Is::System => None,
    }
}
