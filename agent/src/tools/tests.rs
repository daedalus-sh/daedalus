//! The keeper against makers and installers of our own, on a real folder with
//! real programs (small scripts), and the real check of a download.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use daedalus_tools::file::Print;
use daedalus_tools::found::Here;
use daedalus_tools::place::Spot;
use sha2::Digest;

use super::hands::kept;
use super::keep::Keep;
use super::*;
use crate::link::wire::ToolPrint;

/// The service, saying what a test wants.
#[derive(Default)]
struct Says(Mutex<(Option<ToolsAnswer>, ToolsReport)>);

impl Door for Says {
    fn tell(&self, r: &ToolsReport) -> Option<ToolsAnswer> {
        let mut l = self.0.lock_ok();
        l.1 = r.clone();
        let answer = l.0.clone();
        // An update is handed out once, as the hub does.
        if let Some(a) = l.0.as_mut() {
            a.updates.clear();
        }
        answer
    }
}

/// What the makers have: a file by its address, and what they say of it.
#[derive(Default)]
struct Makers(Mutex<Shelf>);

#[derive(Default)]
struct Shelf {
    says: BTreeMap<String, Vec<u8>>,
    files: BTreeMap<String, Vec<u8>>,
    asked: usize,
    downloads: usize,
}

struct Reach(Arc<Makers>);

impl Net for Reach {
    fn says(&self, url: &str) -> Result<Vec<u8>, String> {
        let mut l = self.0 .0.lock_ok();
        l.asked += 1;
        l.says.get(url).cloned().ok_or("not reached".into())
    }
    fn download(&self, url: &str, to: &Path, print: &Print) -> Result<(), String> {
        let mut l = self.0 .0.lock_ok();
        l.downloads += 1;
        let file = l.files.get(url).cloned().ok_or("not reached")?;
        kept(&file[..], to, print.size, &print.check().unwrap())
    }
}

struct Stand {
    dir: PathBuf,
    makers: Arc<Makers>,
    says: Says,
    keep: Keep,
}

fn script(at: &Path, text: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let new = at.with_extension("writing");
    std::fs::write(&new, format!("#!/bin/sh\n{text}\n")).unwrap();
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::rename(new, at).unwrap();
}

fn setup(dir: &Path, makers: &Arc<Makers>) -> Setup {
    let home = dir.join("home");
    Setup {
        spot: Spot {
            root: home.join("state"),
            bin: home.join(".local/bin"),
            windows: false,
            local: None,
        },
        here: Here {
            os: "linux",
            home,
            roaming: None,
            local: None,
            usual: vec![],
            path: vec![dir.join("brew/bin"), dir.join("opt")],
        },
        system: Some("linux-x64"),
        nix: false,
        net: Arc::new(Reach(Arc::clone(makers))),
        again: [Duration::ZERO; 4],
    }
}

impl Stand {
    fn new(name: &str) -> Self {
        Self::with(name, |_| {})
    }

    fn with(name: &str, change: impl FnOnce(&mut Setup)) -> Self {
        let dir = std::env::temp_dir().join(format!("daedalus-keep-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(dir).unwrap();
        let makers = Arc::<Makers>::default();
        let mut s = setup(&dir, &makers);
        change(&mut s);
        Self {
            keep: Keep::new(s),
            says: Says::default(),
            dir,
            makers,
        }
    }

    /// Codex's maker publishes `v`; the program says `says`. What the list has
    /// of it.
    fn publish(&self, v: &str, says: &str) -> WantedTool {
        let work = self.dir.join(format!("made-{v}"));
        let line =
            format!("[ \"$1\" = wait ] && {{ echo up; sleep 60; }}\necho 'codex-cli {says}'");
        script(&work.join("bin/codex"), &line);
        let file = self.dir.join(format!("{v}.tar.gz"));
        let done = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&file)
            .arg("-C")
            .arg(&work)
            .arg("bin")
            .status();
        assert!(done.unwrap().success());
        let bytes = std::fs::read(&file).unwrap();
        let tool = daedalus_tools::find("codex").unwrap();
        let build = &tool.builds["linux-x64"];
        let print = ToolPrint {
            sha256: hex::encode(sha2::Sha256::digest(&bytes)),
            size: bytes.len() as u64,
        };
        let page = serde_json::json!({
            "tag_name": format!("rust-v{v}"),
            "assets": [{
                "name": build.name(v),
                "digest": format!("sha256:{}", print.sha256),
                "size": print.size,
            }],
        });
        let mut l = self.makers.0.lock_ok();
        l.says
            .insert(tool.maker.says_url(v), page.to_string().into_bytes());
        l.files.insert(build.url(v), bytes);
        WantedTool {
            tool: "codex".into(),
            version: v.into(),
            builds: [("linux-x64".to_string(), print)].into(),
            take_over: false,
        }
    }

    fn want(&self, wanted: Option<Vec<WantedTool>>) {
        self.says.0.lock_ok().0 = Some(ToolsAnswer {
            wanted,
            updates: vec![],
        });
    }

    fn ask_update(&self, path: &Path) {
        let mut l = self.says.0.lock_ok();
        let a = l.0.get_or_insert_with(ToolsAnswer::default);
        a.updates.push(ToolUpdateParams {
            request: "r1".into(),
            tool: "codex".into(),
            path: path.display().to_string(),
        });
    }

    /// Two looks: one that starts what there is to do, one that tells of it.
    fn look(&mut self) -> ToolState {
        self.keep.turn(&self.says);
        self.keep.finish();
        self.keep.turn(&self.says);
        self.keep.finish();
        self.codex()
    }

    fn codex(&self) -> ToolState {
        let l = self.says.0.lock_ok();
        l.1.tools.iter().find(|t| t.id == "codex").unwrap().clone()
    }

    fn starter(&self) -> PathBuf {
        self.dir.join("home/.local/bin/codex")
    }

    /// What a person gets who types `codex`.
    fn typed(&self) -> Option<String> {
        let tool = daedalus_tools::find("codex").unwrap();
        ask(tool, &self.starter())
    }

    fn downloads(&self) -> usize {
        self.makers.0.lock_ok().downloads
    }

    /// Homebrew's copy, and a brew that upgrades it to `to`.
    fn brew(&self, now: &str, to: &str) -> PathBuf {
        let room = self.dir.join("brew/Caskroom/codex");
        script(&room.join("x/codex"), &format!("echo codex-cli {now}"));
        let at = self.dir.join("brew/bin/codex");
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(room.join("x/codex"), &at).unwrap();
        let upgrade = format!(
            "echo \"$@\" > {0}/asked\nprintf '#!/bin/sh\\necho codex-cli {to}\\n' > {1}\n\
             chmod 755 {1}\necho '==> Upgrading 1 outdated package'\necho 'codex was upgraded'",
            self.dir.display(),
            room.join("x/codex").display()
        );
        script(&self.dir.join("brew/bin/brew"), &upgrade);
        at
    }
}

fn ours(version: &str, before: Option<&str>) -> Option<ToolOurs> {
    Some(ToolOurs {
        version: version.into(),
        before: before.map(Into::into),
    })
}

#[test]
fn a_tool_comes_moves_and_goes_back_and_a_computer_that_slept_follows() {
    let mut s = Stand::new("moves");
    let one = s.publish("1.0.0", "1.0.0");
    let two = s.publish("1.1.0", "1.1.0");
    let three = s.publish("1.2.0", "1.2.0");
    // Not heard from the home yet: nothing happens.
    assert_eq!(s.look().ours, None);
    s.want(Some(vec![one.clone()]));
    assert_eq!(s.look().ours, ours("1.0.0", None));
    assert_eq!(s.typed().as_deref(), Some("1.0.0"));
    // It slept through 1.1.0: the wish of now is what counts.
    s.want(Some(vec![three]));
    assert_eq!(s.look().ours, ours("1.2.0", Some("1.0.0")));
    assert_eq!(s.typed().as_deref(), Some("1.2.0"));
    let before = s.downloads();
    s.want(Some(vec![one]));
    assert_eq!(s.look().ours, ours("1.0.0", Some("1.2.0")));
    assert_eq!(s.typed().as_deref(), Some("1.0.0"));
    assert_eq!(s.downloads(), before, "going back downloads nothing");
    // Nothing more to do: no maker is asked again.
    let asked = s.makers.0.lock_ok().asked;
    s.look();
    assert_eq!(s.makers.0.lock_ok().asked, asked);
    // A home from before the list, or a switch turned off: it stays.
    s.want(None);
    assert_eq!(s.look().ours, ours("1.0.0", Some("1.2.0")));
    s.want(Some(vec![two]));
    s.look();
    // Off the list: gone.
    s.want(Some(vec![]));
    let end = s.look();
    assert_eq!((end.ours, end.copies.len()), (None, 0));
    assert!(!s.starter().exists());
}

#[test]
fn a_wrong_fingerprint_is_refused_and_what_runs_stays() {
    let mut s = Stand::new("print");
    let one = s.publish("1.0.0", "1.0.0");
    let two = s.publish("1.1.0", "1.1.0");
    s.want(Some(vec![one]));
    s.look();
    let n = s.downloads();

    // The home names another fingerprint than the maker: not even downloaded.
    let mut other = two.clone();
    other.builds.get_mut("linux-x64").unwrap().sha256 = "ab".repeat(32);
    s.want(Some(vec![other]));
    let t = s.look();
    assert!(t.problem.unwrap().contains("not the one its maker"));
    assert_eq!(s.downloads(), n);

    // The file is not the one the maker speaks of: same size, one byte else.
    let url = daedalus_tools::find("codex").unwrap().builds["linux-x64"].url("1.1.0");
    let good = s.makers.0.lock_ok().files[&url].clone();
    let mut bad = good.clone();
    let last = bad.len() - 1;
    bad[last] ^= 1;
    s.makers.0.lock_ok().files.insert(url.clone(), bad);
    s.want(Some(vec![two]));
    let t = s.look();
    assert!(t.problem.unwrap().contains("fingerprint (SHA-256)"));
    assert_eq!(t.ours, ours("1.0.0", None));

    // Cut short.
    let half = good[..good.len() / 2].to_vec();
    s.makers.0.lock_ok().files.insert(url.clone(), half);
    let t = s.look();
    assert!(t.problem.unwrap().contains("cut short"));
    assert_eq!(s.typed().as_deref(), Some("1.0.0"));
    assert!(!s.dir.join("home/state/new/codex").exists());

    // And whole again: it is there without anybody asking twice.
    s.makers.0.lock_ok().files.insert(url, good);
    let t = s.look();
    assert_eq!((t.problem, t.ours), (None, ours("1.1.0", Some("1.0.0"))));
}

#[test]
fn a_program_that_says_another_version_is_not_kept() {
    let mut s = Stand::new("says");
    let w = s.publish("1.0.0", "0.9.0");
    s.want(Some(vec![w]));
    let t = s.look();
    assert_eq!(t.ours, None);
    assert!(t.problem.unwrap().contains("it says it is 0.9.0"));
    assert!(!s.starter().exists());
}

#[test]
fn homebrews_copy_is_updated_by_homebrew_and_never_replaced() {
    let mut s = Stand::new("brew");
    let brewed = s.brew("0.9.0", "1.0.0");
    let w = s.publish("1.0.0", "1.0.0");
    s.want(Some(vec![w]));
    let t = s.look();
    // It is there, so nothing was put beside it.
    assert_eq!((t.ours, s.downloads()), (None, 0));
    let c = &t.copies[0];
    assert_eq!((c.how.as_str(), c.update), ("homebrew", true));
    assert_eq!(c.version.as_deref(), Some("0.9.0"));
    let link = std::fs::read_link(&brewed).unwrap();

    s.ask_update(&brewed);
    let t = s.look();
    assert_eq!(t.copies[0].version.as_deref(), Some("1.0.0"));
    let asked = std::fs::read_to_string(s.dir.join("asked")).unwrap();
    assert_eq!(asked.trim(), "upgrade --cask --greedy codex");
    let done = s.says.0.lock_ok().1.updates.clone();
    assert_eq!(done.len(), 1);
    assert_eq!(
        (done[0].ok, done[0].said.as_str()),
        (true, "codex was upgraded")
    );
    assert_eq!(done[0].from.as_deref(), Some("0.9.0"));
    assert_eq!(done[0].to.as_deref(), Some("1.0.0"));
    // Homebrew's own, where it was.
    assert_eq!(std::fs::read_link(&brewed).unwrap(), link);
    assert!(!s.starter().exists());
}

#[test]
fn an_unknown_copy_stays_until_a_person_hands_it_over_and_comes_back() {
    let mut s = Stand::new("unknown");
    script(&s.starter(), "echo codex-cli 0.5.0");
    let mut w = s.publish("1.0.0", "1.0.0");
    s.want(Some(vec![w.clone()]));
    let t = s.look();
    assert_eq!(
        (t.copies[0].how.as_str(), t.copies[0].update),
        ("unknown", false)
    );
    assert_eq!((t.ours, s.typed().as_deref()), (None, Some("0.5.0")));
    // Asked all the same, by whoever: nothing here updates it.
    s.ask_update(&s.starter());
    assert!(s.says.0.lock_ok().1.updates.is_empty());
    assert_eq!(s.look().copies[0].version.as_deref(), Some("0.5.0"));

    w.take_over = true;
    s.want(Some(vec![w.clone()]));
    let t = s.look();
    assert_eq!((t.ours, t.copies.len()), (ours("1.0.0", None), 0));
    // Somebody puts another one there later: it is theirs, and stays.
    script(&s.starter(), "echo codex-cli 0.6.0");
    assert_eq!(s.look().ours, None);
    assert_eq!(s.typed().as_deref(), Some("0.6.0"));
    std::fs::remove_file(s.starter()).unwrap();
    s.look();
    s.want(Some(vec![]));
    s.look();
    assert_eq!(s.typed().as_deref(), Some("0.5.0"), "theirs is back");
}

#[test]
fn copies_that_do_not_answer_and_a_picked_file_that_disappears() {
    let mut s = Stand::new("mute");
    script(&s.dir.join("opt/codex"), "exit 3");
    s.want(None);
    let t = s.look();
    assert_eq!((t.copies.len(), &t.copies[0].version), (1, &None));

    let file = s.dir.join("somewhere/codex");
    let root = s.dir.join("home/state");
    assert!(pick(&root, "codex", Some(&file)).is_err(), "no such file");
    script(&file, "echo codex-cli 0.7.0");
    assert!(pick(&root, "nothing", Some(&file)).is_err());
    assert!(pick(&root, "codex", Some(Path::new("codex"))).is_err());
    pick(&root, "codex", Some(&file)).unwrap();
    let t = s.look();
    assert!(t.copies[0].picked && t.copies[0].version.as_deref() == Some("0.7.0"));
    assert_eq!(t.copies.len(), 2);

    std::fs::remove_file(&file).unwrap();
    let t = s.look();
    assert_eq!(t.picked_gone, Some(file.display().to_string()));
    assert!(t.copies.iter().all(|c| !c.picked));
    pick(&root, "codex", None).unwrap();
    assert_eq!(s.look().picked_gone, None);
}

/// Not a test: the program that runs in the next one. A copy of a system's
/// own is stopped by macOS.
#[test]
#[ignore]
fn sleeps() {
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn a_tool_that_runs_keeps_its_program() {
    use std::io::Read;
    let mut s = Stand::new("runs");
    let all: Vec<_> = ["1.0.0", "1.1.0", "1.2.0"]
        .iter()
        .map(|v| s.publish(v, v))
        .collect();
    s.want(Some(vec![all[0].clone()]));
    s.look();
    // A real program, so its file is what the system says runs: a copy of
    // this one where 1.0.0 is.
    let program = s.dir.join("home/state/codex/1.0.0/bin/codex");
    let beside = program.with_file_name("runs");
    std::fs::copy(std::env::current_exe().unwrap(), &beside).unwrap();
    let mut child = std::process::Command::new(&beside)
        .args(["--ignored", "--exact", "tools::tests::sleeps"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    assert!(crate::os::runs_from(program.parent().unwrap()));
    for w in &all[1..] {
        s.want(Some(vec![w.clone()]));
        s.look();
    }
    assert_eq!(s.typed().as_deref(), Some("1.2.0"));
    assert!(child.try_wait().unwrap().is_none(), "it still runs");
    assert!(program.exists(), "and its files are there");
    child.kill().unwrap();
    child.wait().unwrap();
    let _ = child.stdout.take().unwrap().read(&mut [0u8; 1]);
    s.want(Some(vec![all[1].clone()]));
    s.look();
    assert!(!program.exists(), "gone once nothing runs from it");
}

/// A home from before the list says nothing of tools, and its button for
/// Claude names a command that is gone.
#[test]
fn a_home_from_before_the_list_changes_nothing() {
    let mut s = Stand::new("older-home");
    let w = s.publish("1.0.0", "1.0.0");
    s.want(Some(vec![w]));
    assert_eq!(s.look().ours, ours("1.0.0", None));
    let policy: Policy = serde_json::from_str(r#"{"claude_remote_control": true}"#).unwrap();
    let answer = ToolsHub::default().take_report(ToolsReport::default(), &policy);
    assert_eq!(answer.wanted, None);
    s.want(answer.wanted);
    assert_eq!(s.look().ours, ours("1.0.0", None), "kept, not taken away");
    let old = serde_json::json!({"command": "claude_update"});
    assert!(serde_json::from_value::<crate::link::wire::CommandParams>(old).is_err());
}

#[test]
fn what_is_not_to_be_touched_is_not() {
    let mut s = Stand::with("nix", |s| s.nix = true);
    let w = s.publish("1.0.0", "1.0.0");
    s.want(Some(vec![w]));
    assert_eq!((s.look().ours, s.downloads()), (None, 0));
    // No build for this computer: said, and nothing else.
    let mut s = Stand::with("none", |s| s.system = Some("mac-x64"));
    let w = s.publish("1.0.0", "1.0.0");
    s.want(Some(vec![w]));
    assert!(s.look().problem.unwrap().contains("no build"));
    // Another agent of this person at work.
    let mut s = Stand::new("alone");
    let w = s.publish("1.0.0", "1.0.0");
    s.want(Some(vec![w]));
    let root = s.dir.join("home/state");
    std::fs::create_dir_all(&root).unwrap();
    let held = crate::os::lock_exclusive(&root.join("lock")).unwrap();
    assert!(s.look().problem.unwrap().contains("another program"));
    drop(held);
    // A program another test starts right now has the lock until it runs.
    let started = std::time::Instant::now();
    while s.look().problem.is_some() && started.elapsed() < Duration::from_secs(10) {}
    assert_eq!(s.codex().ours, ours("1.0.0", None));
}

#[test]
fn only_what_was_reported_with_a_button_is_updated() {
    let hub = ToolsHub::default();
    let ask = |path: &str| ToolUpdateParams {
        request: "r".into(),
        tool: "codex".into(),
        path: path.into(),
    };
    assert!(hub.update(ask("/a")).unwrap_err().contains("signed in"));
    let copy = |path: &str, update| ToolCopy {
        path: path.into(),
        update,
        ..Default::default()
    };
    let report = ToolsReport {
        tools: vec![ToolState {
            id: "codex".into(),
            copies: vec![copy("/a", true), copy("/b", false)],
            ..Default::default()
        }],
        ..Default::default()
    };
    let policy = Policy::default();
    assert_eq!(hub.take_report(report.clone(), &policy).wanted, None);
    assert!(hub.update(ask("/bin/sh")).is_err());
    assert!(hub.update(ask("/b")).unwrap_err().contains("outside"));
    hub.update(ask("/a")).unwrap();
    assert_eq!(hub.take_report(report.clone(), &policy).updates.len(), 1);
    assert!(hub.take_report(report.clone(), &policy).updates.is_empty());
    for _ in 0..MAX_WAITING {
        hub.update(ask("/a")).unwrap();
    }
    assert!(hub.update(ask("/a")).is_err());
    // The home's own lines stand where no policy speaks.
    hub.set_here(Some(vec![]));
    assert_eq!(hub.take_report(report, &policy).wanted, Some(vec![]));
}

#[test]
fn an_address_without_https_is_never_opened() {
    // Something listens there, and is not even called.
    let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    door.set_nonblocking(true).unwrap();
    let url = format!("http://{}/x", door.local_addr().unwrap());
    assert!(Web.says(&url).is_err());
    let print = Print {
        sha256: "ab".repeat(32),
        size: 1,
    };
    let to = std::env::temp_dir().join("daedalus-keep-never");
    assert!(Web.download(&url, &to, &print).is_err());
    assert!(!to.exists() && door.accept().is_err());
}

#[test]
fn the_last_line_is_what_is_told() {
    use super::hands::last_line;
    assert_eq!(last_line("a\n b \n\n"), "b");
    assert_eq!(last_line(" \n"), "It said nothing.");
    assert_eq!(last_line(&"x".repeat(400)).len(), 200);
}
