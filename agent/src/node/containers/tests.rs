//! The runner against a machine of maps: podman's own commands, read as it
//! reads them, and a power cut before or after any one of them.

use super::state::{nothing, Made};
use super::*;
use crate::node::checks::Layer;
use crate::orders::step;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The runner as the orders ask it, in a process of its own: for the tests of
/// the line alone, and built where those are.
#[cfg(all(feature = "controller", not(windows)))]
pub(crate) mod alone;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Held {
    labels: BTreeMap<String, String>,
    image: String,
    args: Vec<String>,
    env: Option<String>,
    running: bool,
    /// Which start of the machine's this was.
    born: usize,
}

/// What outlives the agent.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct World {
    /// Where it is kept, for a process that is killed.
    #[serde(skip)]
    file: Option<PathBuf>,
    boxes: BTreeMap<String, Held>,
    /// Containers podman was making when the power went: a taken name.
    half_made: BTreeSet<String>,
    networks: BTreeMap<String, BTreeMap<String, String>>,
    images: BTreeSet<String>,
    folders: BTreeMap<String, String>,
    files: BTreeMap<String, String>,
    /// A Mac's small Linux.
    published: bool,
    places: Places,
    /// The disk mounted at a path.
    disks: BTreeMap<String, String>,
    /// Folders an app may not write.
    shut: BTreeSet<String>,
    secrets: BTreeMap<String, String>,
    /// When each secret made here was, and whether that can be written.
    notes: BTreeMap<String, String>,
    no_notes: bool,
    /// What the apps write does not reach the disk.
    full: bool,
    /// Podman never came.
    bare: bool,
    /// How many values were ever made.
    minted: usize,
    disk: State,
    /// Every command, for "nothing was pulled".
    did: Vec<String>,
    starts: usize,
    /// Images that start and stop.
    broken: BTreeSet<String>,
    /// Images that run and never answer.
    mute: BTreeSet<String>,
    /// Images that start an init process themselves, and a podman without one.
    inits: BTreeSet<String>,
    no_init: bool,
    /// Processes that ended with nobody there to tell podman.
    dead: BTreeSet<usize>,
    /// How often podman started each again, and how much later it is.
    again: BTreeMap<String, u32>,
    later: u64,
    /// Images for another processor.
    foreign: BTreeSet<String>,
    controllers: Vec<String>,
    /// Its processor is an arm64.
    arm: bool,
    /// This computer; None is one with plenty.
    #[serde(skip)]
    here: Option<checks::Here>,
    /// What an image downloads; one that is not here, next to nothing.
    sizes: BTreeMap<String, Result<u64, String>>,
    /// Bytes the disk has left at the next pull, and whether that one fails.
    fills: Option<(u64, bool)>,
    /// The container the step now begun makes.
    making: Option<String>,
    /// The step the power goes at, and whether that step is done first.
    cut: Option<(usize, bool)>,
    step: usize,
}

impl World {
    /// As it is on the disk of a machine whose power goes now.
    fn begun(&self) {
        step();
        if let Some(name) = &self.making {
            // Podman was making it: it holds the name.
            let mut half = serde_json::to_value(self).unwrap();
            half["half_made"].as_array_mut().unwrap().push(json!(name));
            self.write(&half);
            step();
            self.keep();
        }
    }
    fn keep(&self) {
        self.write(&serde_json::to_value(self).unwrap());
        step();
    }
    fn write(&self, what: &Value) {
        let file = self.file.as_ref().unwrap();
        write_atomic(file, what.to_string().as_bytes(), Access::Private).unwrap();
    }
}

struct Cut;

#[derive(Clone)]
struct Fake(Rc<RefCell<World>>);

impl Fake {
    fn new() -> Self {
        Self(Rc::new(RefCell::new(World {
            controllers: ["cpu", "memory", "pids"].map(String::from).to_vec(),
            ..Default::default()
        })))
    }
    /// One thing done to the machine, or the power cut around it.
    fn step<T>(&self, act: impl FnOnce(&mut World) -> T) -> T {
        let at = {
            let mut w = self.0.borrow_mut();
            w.step += 1;
            w.cut.filter(|(n, _)| *n == w.step).map(|(_, after)| after)
        };
        let alone = self.0.borrow().file.is_some();
        if alone {
            self.0.borrow().begun();
        }
        if at == Some(false) {
            let mut w = self.0.borrow_mut();
            let making = std::mem::take(&mut w.making);
            w.half_made.extend(making);
            drop(w);
            std::panic::resume_unwind(Box::new(Cut));
        }
        let out = act(&mut self.0.borrow_mut());
        if alone {
            self.0.borrow().keep();
        }
        if at == Some(true) {
            std::panic::resume_unwind(Box::new(Cut));
        }
        out
    }
    fn runner(&self) -> Containers<Fake> {
        let disk = self.0.borrow().disk.clone();
        Containers::new(self.clone(), disk)
    }
    fn running(&self) -> BTreeMap<String, (String, Vec<String>)> {
        let w = self.0.borrow();
        w.boxes
            .iter()
            .filter(|(_, b)| b.running)
            .map(|(n, b)| (n.clone(), (b.image.clone(), b.args.clone())))
            .collect()
    }
    fn born(&self, name: &str) -> usize {
        self.0.borrow().boxes[name].born
    }
}

fn labels(args: &[String]) -> BTreeMap<String, String> {
    args.iter()
        .filter_map(|a| a.strip_prefix("--label=")?.split_once('='))
        .map(|(k, v)| (k.into(), v.into()))
        .collect()
}

fn podman(w: &mut World, args: &[String], env: Option<&str>) -> Result<String, String> {
    w.did.push(args.join(" "));
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let last = a.last().unwrap().to_string();
    let no = |what: &str| Err(format!("exit 125: Error: {what}"));
    match a[..] {
        ["ps", ..] => {
            let half = w.half_made.iter().filter(|_| a.contains(&"--external"));
            let half = half.map(|n| json!({"Names": [n], "State": "storage", "Id": "x"}));
            let all: Vec<Value> = w
                .boxes
                .iter()
                .map(|(n, b)| {
                    let state = if b.running { "running" } else { "exited" };
                    json!({"Names": [n], "Labels": b.labels, "State": state, "Id": "x", "Pid": b.born, "Restarts": w.again.get(n).copied().unwrap_or(0)})
                })
                .chain(half)
                .collect();
            Ok(Value::from(all).to_string())
        }
        ["network", "ls", ..] => {
            let all: Vec<Value> = w
                .networks
                .iter()
                .map(|(n, l)| {
                    let subnets = json!([{"subnet": "10.89.0.0/24", "gateway": "10.89.0.1"}]);
                    json!({"name": n, "labels": l, "driver": "bridge", "subnets": subnets})
                })
                .collect();
            Ok(Value::from(all).to_string())
        }
        ["network", "create", ..] => {
            if w.networks.insert(last, labels(args)).is_some() {
                return no("the network is there");
            }
            Ok(String::new())
        }
        ["network", "rm", net] => {
            let used = format!("--network={net}");
            if w.boxes.values().any(|b| b.args.contains(&used)) {
                return no("the network is used");
            }
            w.networks.remove(net);
            Ok(String::new())
        }
        ["image", "exists", image] if w.images.contains(image) => Ok(String::new()),
        ["image", "exists", _] => no(""),
        ["image", "inspect", what, image] if what.contains(".Config.") => {
            Ok(match w.inits.contains(image) {
                true => r#"[["/usr/bin/tini","--"],["serve"]]"#.into(),
                false => r#"[null,["serve"]]"#.into(),
            })
        }
        ["image", "inspect", _, image] if w.foreign.contains(image) => Ok("linux/riscv64\n".into()),
        ["image", "inspect", ..] => Ok("linux/amd64\n".into()),
        ["image", "rm", image] => {
            if w.boxes.values().any(|b| b.image == image) {
                return no("the image is used");
            }
            w.images.remove(image);
            Ok(String::new())
        }
        ["pull", ..] => {
            if let Some((left, fails)) = w.fills.take() {
                w.here.get_or_insert_with(checks::Here::plenty).disk = Some(left);
                if fails {
                    return no("write /var/tmp/x: no space left on device");
                }
            }
            w.images.insert(last);
            Ok(String::new())
        }
        ["unshare", "mkdir", "-p", "--", path] => {
            w.folders.insert(path.into(), "0:0".into());
            Ok(String::new())
        }
        ["unshare", "rm", "-rf", "--", path] => {
            let used = format!("source={path},");
            if (w.boxes.values()).any(|b| b.args.iter().any(|a| a.contains(&used))) {
                panic!("an app still has {path}");
            }
            w.folders.remove(path);
            Ok(String::new())
        }
        ["unshare", "rmdir", "--", _] => Ok(String::new()),
        ["unshare", "chown", "-h", ids, "--", path] => match w.folders.get_mut(path) {
            Some(owner) => {
                *owner = ids.into();
                Ok(String::new())
            }
            None => no("no such folder"),
        },
        ["unshare", "setpriv", _, _, "--clear-groups", "--", "test", what, path] => {
            if !w.folders.contains_key(path) || (what == "-w" && w.shut.contains(path)) {
                return no("");
            }
            Ok(String::new())
        }
        ["unshare", "nsenter", net, "timeout", "5", "bash", "-c", script, "answers", at, port, _path] =>
        {
            assert!(script.contains("/dev/tcp/$1/$2") && at == "10.89.0.2");
            assert!(port.parse::<u16>().is_ok());
            let born: usize = net
                .strip_prefix("--net=/proc/")
                .and_then(|n| n.strip_suffix("/ns/net")?.parse().ok())
                .unwrap();
            let there = w.boxes.values().find(|b| b.running && b.born == born);
            match there.is_some_and(|b| !w.mute.contains(&b.image)) {
                true => Ok(String::new()),
                false => no("exit 1"),
            }
        }
        ["unshare", "du", "-sx", "-B1", "--", path] => {
            let inside = w.folders.keys().filter(|f| f.starts_with(path)).count();
            Ok(format!("{}\t{path}\n", inside * 1_000_000_000))
        }
        ["unshare", "rm", "-rf", "--one-file-system", "--", path] => {
            assert!(!w
                .boxes
                .values()
                .any(|b| b.running && b.args.iter().any(|a| a.contains(path))));
            let inside = format!("{path}/");
            w.folders
                .retain(|f, _| f != path && !f.starts_with(&inside));
            Ok(String::new())
        }
        ["stop", name] => {
            w.boxes.get_mut(name).unwrap().running = false;
            Ok(String::new())
        }
        ["start", name] => {
            w.starts += 1;
            let born = w.starts;
            let b = w.boxes.get_mut(name).unwrap();
            let mounted = |a: &&String| a.contains("source=/run/files/");
            for m in b.args.iter().filter(mounted) {
                if !w.files.keys().any(|f| m.contains(f)) {
                    return no("nothing to mount");
                }
            }
            (b.running, b.born) = (true, born);
            Ok(String::new())
        }
        ["rm", "--force", ..] => {
            w.half_made.remove(&last);
            w.again.remove(&last);
            w.boxes.remove(&last);
            Ok(String::new())
        }
        ["container", "inspect", _, name] => {
            let Some(b) = w.boxes.get(name) else {
                return no("no such container");
            };
            Ok(if w.broken.contains(&b.image) {
                "false 7 0 \n".into()
            } else {
                format!("{} 0 {} 10.89.0.2 \n", b.running, b.born)
            })
        }
        ["run", ..] => {
            let of = |k: &str| args.iter().find_map(|a| a.strip_prefix(k));
            let name = of("--name=").unwrap().to_string();
            let image = a[1..].iter().find(|a| !a.starts_with("--")).unwrap();
            let image = image.to_string();
            if w.no_init && a.contains(&"--init") {
                return no("container-init binary not found on the host");
            }
            if w.half_made.contains(&name) {
                return no("that name is already in use by an external entity");
            }
            if w.boxes.contains_key(&name) || !w.images.contains(&image) {
                return no("the name is taken, or there is no image");
            }
            if !w.networks.contains_key(of("--network=").unwrap()) {
                return no("no network");
            }
            for m in args.iter().filter_map(|a| a.strip_prefix("--mount=")) {
                let from = m
                    .split(',')
                    .find_map(|p| p.strip_prefix("source="))
                    .unwrap();
                if !w.folders.contains_key(from) && !w.files.contains_key(from) {
                    return no("nothing to mount");
                }
            }
            w.starts += 1;
            let new = Held {
                labels: labels(args),
                image,
                args: args.to_vec(),
                env: env.map(String::from),
                running: true,
                born: w.starts,
            };
            w.boxes.insert(name, new);
            Ok(String::new())
        }
        _ => panic!("no such podman: {a:?}"),
    }
}

impl Machine for Fake {
    fn here(&mut self) -> checks::Here {
        let here = self.0.borrow().here.clone();
        here.unwrap_or_else(checks::Here::plenty)
    }
    fn architecture(&self) -> &'static str {
        match self.0.borrow().arm {
            true => "arm64",
            false => "amd64",
        }
    }
    fn free_at(&mut self, _: &str) -> Option<u64> {
        None
    }
    fn now(&self) -> Instant {
        Instant::now() + Duration::from_secs(self.0.borrow().later)
    }
    fn alive(&self, pid: u32) -> bool {
        !self.0.borrow().dead.contains(&(pid as usize))
    }
    fn layers(&mut self, image: &str, _: &str) -> Result<Vec<Layer>, String> {
        let size = self.0.borrow().sizes.get(image).cloned().unwrap_or(Ok(1))?;
        Ok(vec![Layer {
            digest: image.into(),
            size,
        }])
    }
    fn ready(&mut self) -> Result<Ready, String> {
        Ok(Ready {
            architecture: "amd64".into(),
            controllers: self.0.borrow().controllers.clone(),
        })
    }
    fn podman(
        &mut self,
        args: &[String],
        env: Option<&str>,
        _: Duration,
    ) -> Result<String, String> {
        let made = args.iter().filter(|_| args[0] == "run");
        let made = made.filter_map(|a| a.strip_prefix("--name=")).next();
        self.0.borrow_mut().making = made.map(String::from);
        let out = self.step(|w| podman(w, args, env));
        self.0.borrow_mut().making = None;
        out
    }
    fn root(&self) -> String {
        "/d".into()
    }
    fn files(&self) -> String {
        "/d/files".into()
    }
    fn private(&self) -> String {
        "/run/files".into()
    }
    fn places(&mut self) -> Result<Places, String> {
        Ok(self.0.borrow().places.clone())
    }
    fn save_places(&mut self, places: &Places) -> Result<(), String> {
        self.step(|w| w.places = places.clone());
        Ok(())
    }
    fn disk(&mut self, path: &str) -> Option<String> {
        let w = self.0.borrow();
        let on = w.disks.iter().filter(|(at, _)| path.starts_with(*at));
        on.max_by_key(|(at, _)| at.len()).map(|(_, id)| id.clone())
    }
    fn off_limits(&self, path: &str) -> Option<String> {
        (path == "/mnt/shut").then(|| "not here".into())
    }
    fn look(&mut self, path: &str) -> Look {
        let w = self.0.borrow();
        let inside = format!("{path}/");
        match w.folders.get(path) {
            None if w.folders.keys().any(|f| f.starts_with(&inside)) => Look::Folder,
            Some(o) if o == "link" => Look::Other("goes through a link".into()),
            Some(_) => Look::Folder,
            None => Look::Nothing,
        }
    }
    fn host_id(&mut self, inside: u32) -> Result<u32, String> {
        Ok(900 + inside)
    }
    fn wrote(&mut self, _: &str) -> Result<String, String> {
        Ok("starting\nno way in with made\n\n".into())
    }
    fn write_file(&mut self, path: &str, text: &str) -> Result<(), String> {
        self.step(|w| w.files.insert(path.into(), text.into()));
        Ok(())
    }
    fn keep_files(&mut self, paths: &BTreeSet<String>) {
        self.step(|w| w.files.retain(|p, _| paths.contains(p)));
    }
    fn save(&mut self, state: &State) -> Result<(), String> {
        self.step(|w| w.disk = state.clone());
        Ok(())
    }
    fn written(&mut self) -> Result<(), String> {
        self.step(|w| {
            w.did.push("written".into());
            if w.full {
                return Err("the disk is full".into());
            }
            Ok(())
        })
    }
    fn bare(&self) -> bool {
        self.0.borrow().bare
    }
    fn secret(&mut self, app: &str, name: &str) -> Result<Option<String>, String> {
        let key = format!("{app}/{name}");
        Ok(self.0.borrow().secrets.get(&key).cloned())
    }
    fn mint(&mut self, app: &str, name: &str, variable: &str) -> Result<(), String> {
        self.step(|w| {
            w.minted += 1;
            let made = format!("{variable}=made{}\n", w.minted);
            w.secrets.insert(format!("{app}/{name}"), made)
        });
        Ok(())
    }
    fn made(&mut self, app: &str, name: &str) -> Option<String> {
        self.0.borrow().notes.get(&format!("{app}/{name}")).cloned()
    }
    fn note_made(&mut self, app: &str, name: &str) -> Result<(), String> {
        self.step(|w| {
            let key = format!("{app}/{name}");
            assert!(w.secrets.contains_key(&key), "a note before its value");
            if w.no_notes {
                return Err("the disk is full".into());
            }
            w.notes.insert(key, "2026-05-03T10:00:00Z".into());
            Ok(())
        })
    }
    fn secret_path(&self, app: &str, name: &str) -> String {
        format!("/s/{app}/{name}.env")
    }
    fn with_secrets(&mut self) -> Vec<String> {
        let w = self.0.borrow();
        let apps = w.secrets.keys().filter_map(|k| k.split_once('/'));
        apps.map(|(app, _)| app.into()).collect()
    }
    fn forget_secrets(&mut self, app: &str) -> Result<(), String> {
        let of = |k: &String| k.starts_with(&format!("{app}/"));
        self.step(|w| {
            w.secrets.retain(|k, _| !of(k));
            w.notes.retain(|k, _| !of(k));
        });
        Ok(())
    }
    fn mounted_in(&mut self, path: &str) -> Option<String> {
        let w = self.0.borrow();
        w.disks.keys().find(|at| at.starts_with(path)).cloned()
    }
    fn publishes(&self) -> bool {
        self.0.borrow().published
    }
    fn answers(&mut self, at: &str, _: &str) -> bool {
        let w = self.0.borrow();
        w.boxes.iter().any(|(name, b)| {
            let own = match w.published {
                true => {
                    (b.args.iter()).any(|a| a.starts_with(&format!("--publish=127.0.0.1:{at}:")))
                }
                false => at
                    .strip_prefix(name.as_str())
                    .is_some_and(|p| p.starts_with(':')),
            };
            let mute = w.mute.contains(&b.image);
            b.running && !w.broken.contains(&b.image) && !mute && own
        })
    }
    fn sleep(&mut self, _: Duration) {}
    fn stopping(&self) -> bool {
        false
    }
}

fn image(c: char) -> String {
    format!("example.org/app@sha256:{}", c.to_string().repeat(64))
}

/// An app of one run, its image named by one letter.
fn app(id: &str, c: char) -> Value {
    json!({
        "name": id, "icon": "x",
        "folders": {"data": {"kind": "state", "owner": id, "user": 70}},
        "runs": {"web": {
            "image": image(c).replace("app@", "app:1@"),
            "environment": {"TZ": "Etc/UTC"},
            "mounts": [{"folder": "data", "target": "/data"}],
        }},
        "addresses": {"web": {"run": "web", "port": 80, "health": "/"}},
    })
}

fn plan(apps: &[(&str, Value)]) -> Plan {
    let apps: serde_json::Map<String, Value> = apps
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    let homes: BTreeMap<_, _> = apps.keys().map(|id| (id.clone(), 1)).collect();
    Plan::read(&json!({"version": 1, "machine": "desk", "homes": homes, "apps": apps})).unwrap()
}

fn run(f: &Fake, p: &Plan) -> Result<(), String> {
    let mut r = f.runner();
    r.check(p)?;
    r.apply()
}

#[test]
fn it_runs_once_what_the_apps_wrote_is_on_the_disk() {
    let f = Fake::new();
    let old = plan(&[("a", app("a", 'a'))]);
    run(&f, &old).unwrap();
    let last = |f: &Fake, what: &str| {
        let w = f.0.borrow();
        w.did.iter().rposition(|c| c.starts_with(what)).unwrap()
    };
    assert!(last(&f, "written") > last(&f, "run "));
    f.0.borrow_mut().full = true;
    let why = run(&f, &plan(&[("a", app("a", 'b'))])).unwrap_err();
    assert_eq!(why, "the disk is full. What ran before runs again.");
    assert_eq!(f.0.borrow().disk.current.as_ref(), Some(&old));
}

/// Switched off while podman still came: it is not brought to remove nothing.
#[test]
fn off_before_podman_came_asks_it_nothing() {
    let f = Fake::new();
    let next = plan(&[("a", app("a", 'a'))]);
    {
        let mut w = f.0.borrow_mut();
        w.bare = true;
        w.disk.next = Some(next);
        w.disk.images.insert(image('a'));
    }
    f.runner().off().unwrap();
    let w = f.0.borrow();
    assert!(w.did.is_empty(), "{:?}", w.did);
    assert_eq!(w.disk, State::default());
}

#[test]
fn only_what_changed_is_started_again() {
    let f = Fake::new();
    let mut a = app("a", 'a');
    run(&f, &plan(&[("a", a.clone()), ("b", app("b", 'b'))])).unwrap();
    let args = f.running()["daedalus-a.web"].1.clone();
    for has in [
        "--network=daedalus-a",
        "--restart=always",
        "--mount=type=bind,source=/d/apps/a/data,destination=/data",
        "--label=daedalus.machine=desk",
    ] {
        assert!(args.iter().any(|x| x == has), "{has} in {args:?}");
    }
    assert_eq!(args.last().unwrap(), &image('a'));
    // Nothing of an app is a port of this computer.
    assert!(!args.iter().any(|a| a.starts_with("--publish")));
    assert!(f.0.borrow().disk.ports.is_empty());
    assert_eq!(f.0.borrow().folders["/d/apps/a/data"], "70:70");

    let (was_a, was_b) = (f.born("daedalus-a.web"), f.born("daedalus-b.web"));
    a["runs"]["web"]["image"] = json!(image('c'));
    let next = plan(&[("a", a), ("b", app("b", 'b'))]);
    run(&f, &next).unwrap();
    assert_ne!(f.born("daedalus-a.web"), was_a);
    assert_eq!(f.born("daedalus-b.web"), was_b);
    // The image before it is kept to go back to.
    assert!(f.0.borrow().images.contains(&image('a')));

    // The same plan again starts nothing, and what undo goes back to stays.
    let starts = f.0.borrow().starts;
    run(&f, &next).unwrap();
    assert_eq!(f.0.borrow().starts, starts);

    let mut r = f.runner();
    r.undo().unwrap();
    assert_eq!(f.running()["daedalus-a.web"].0, image('a'));
    assert_eq!(f.born("daedalus-b.web"), was_b);
    assert!(!f.0.borrow().images.contains(&image('c')));
    assert!(r.undo().unwrap_err().contains("nothing to go back to"));
}

#[test]
fn what_it_cannot_do_is_refused_before_a_pull() {
    let f = Fake::new();
    let refused = |a: Value| {
        let why = run(&f, &plan(&[("a", a)])).unwrap_err();
        assert!(why.contains("Nothing was started"), "{why}");
        let w = f.0.borrow();
        let started = |c: &String| c.starts_with("pull") || c.starts_with("run");
        assert!(!w.did.iter().any(started), "{why}");
        assert!(w.folders.is_empty() && w.disk == State::default(), "{why}");
        why
    };
    let with = |path: &str, v: Value| {
        let mut a = app("a", 'a');
        let (up, key) = path.rsplit_once('/').unwrap();
        a.pointer_mut(up).unwrap()[key] = v;
        a
    };
    let short = image('a').replace("example.org/", "");
    for (path, v, says) in [
        ("/native", json!({"firewall": "why"}), "a.native.firewall"),
        (
            "/addresses/web/isolated",
            json!(true),
            "a.addresses.web.isolated",
        ),
        (
            "/addresses/web/subnet",
            json!("192.0.2.0/24"),
            "a.addresses.web.subnet",
        ),
        (
            "/runs/web/waitsForSignIn",
            json!(true),
            "a.runs.web.waitsForSignIn",
        ),
        (
            "/runs/web/image",
            json!("example.org/app:1"),
            "a.runs.web.image",
        ),
        ("/runs/web/image", json!(short), "a.runs.web.image"),
        (
            "/runs/web/environment",
            json!({"A B": "1"}),
            "a.runs.web.environment",
        ),
        (
            "/runs/web/mounts/0/target",
            json!("/data,ro=true"),
            "a.runs.web.mounts",
        ),
        (
            "/folders/data/owner",
            json!("person:alice"),
            "a.folders.data: nobody has said where alice's folder is",
        ),
        (
            "/folders/data/owner",
            json!("b"),
            "a.folders.data: b lends it",
        ),
        (
            "/folders/a,ro=true",
            json!({"kind": "cache", "owner": "a"}),
            "a.folders.a,ro=true",
        ),
        (
            "/secrets",
            json!({"db": {"source": "database"}}),
            "a.secrets.db",
        ),
        (
            "/secrets",
            json!({"key": {"source": "entered"}}),
            "a.secrets.key: its value",
        ),
        ("/files", json!({"c": {"asset": "c.yml"}}), "a.files.c"),
        (
            "/files",
            json!({"c": {"text": [{"peer": {"run": "b", "port": 80, "gives": "url"}}]}}),
            "a.files.c.text",
        ),
        (
            "/runs/web/environment",
            json!({"B": [{"peer": {"run": "b", "port": 80, "gives": "url"}}]}),
            "a.runs.web.environment.B",
        ),
        (
            "/runs/web/environment",
            json!({"B": ["a\0b", {"home": "proxy"}]}),
            "a.runs.web.environment: B",
        ),
    ] {
        let why = refused(with(path, v));
        assert!(why.contains(&format!("apps.{says}")), "{why}");
    }
    // A capability, a device or a privilege is no field of a plan at all.
    for (key, v) in [
        ("privileged", json!(true)),
        ("devices", json!(["/dev/dri"])),
    ] {
        let a = with(&format!("/runs/web/{key}"), v);
        let doc = json!({"version": 1, "machine": "desk", "apps": {"a": a}});
        assert!(Plan::read(&doc).unwrap_err().contains(key));
    }
    f.0.borrow_mut().controllers = vec!["memory".into()];
    let why = refused(with(
        "/runs/web/limits",
        json!({"memoryMb": 64, "cpus": 1.5}),
    ));
    assert!(why.contains("limits.cpus"), "{why}");
    assert!(!why.contains("memoryMb"), "{why}");
}

/// The plan nix's own tests write: Grocy needs to be told who signed in.
#[test]
fn the_engine_s_plans_are_carried_or_refused_by_field() {
    let doc: Value = serde_json::from_str(include_str!("../../../../nix/tests/plan.json")).unwrap();
    let f = Fake::new();
    let one = |id: &str| {
        let mut app = doc["apps"][id].clone();
        app["route"]["door"] = json!("desk");
        plan(&[(id, app)])
    };
    // A person's folder: where it is, only this machine knows.
    let why = run(&f, &one("metube")).unwrap_err();
    let place = "sudo daedalus-agent containers place metube downloads PATH";
    assert!(why.contains(place), "{why}");
    let given = "/home/alice/Films";
    f.0.borrow_mut()
        .folders
        .insert(given.into(), "alice".into());
    f.runner()
        .place("metube", "downloads", Some(given))
        .unwrap();
    for id in ["metube", "myspeed", "stirling-pdf"] {
        run(&f, &one(id)).unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    // What is made again is on a shelf of its own.
    assert!(f
        .0
        .borrow()
        .folders
        .contains_key("/d/cache/stirling-pdf/logs"));
    assert_eq!(f.0.borrow().folders[given], "alice");
    // Not the app's to write: said, with what makes it so, and left alone.
    f.0.borrow_mut().shut.insert(given.into());
    let why = run(&f, &one("metube")).unwrap_err();
    let help = format!("sudo setfacl -R -m u:900:rwX,d:u:900:rwX '{given}'");
    assert!(why.contains(&help), "{why}");
    assert_eq!(f.0.borrow().folders[given], "alice");
    let did = f.0.borrow().did.len();
    let why = run(&f, &one("grocy")).unwrap_err();
    assert!(why.contains("apps.grocy.signIn.as"), "{why}");
    assert_eq!(f.0.borrow().did.len(), did);
}

#[test]
fn what_was_not_made_here_is_never_touched() {
    let p = plan(&[("a", app("a", 'a'))]);
    let own = BTreeMap::from([("daedalus.machine".to_string(), "other".to_string())]);
    let theirs = Held {
        labels: own.clone(),
        image: "x".into(),
        args: vec![],
        env: None,
        running: true,
        born: 0,
    };
    let folder = "/d/apps/a/data";
    let says = |prepare: &dyn Fn(&mut World)| {
        let f = Fake::new();
        prepare(&mut f.0.borrow_mut());
        run(&f, &p).unwrap_err()
    };
    let why = says(&|w| drop(w.boxes.insert("daedalus-a.web".into(), theirs.clone())));
    assert!(why.contains("container daedalus-a.web"), "{why}");
    let why = says(&|w| drop(w.networks.insert("daedalus-a".into(), own.clone())));
    assert!(why.contains("network daedalus-a"), "{why}");
    let why = says(&|w| drop(w.folders.insert(folder.into(), "5:5".into())));
    assert!(why.contains("was not made here"), "{why}");
    let why = says(&|w| drop(w.folders.insert(folder.into(), "link".into())));
    assert!(why.contains("through a link"), "{why}");

    // Another's container beside ours outlives all of ours.
    let f = Fake::new();
    f.0.borrow_mut().boxes.insert("theirs".into(), theirs);
    run(&f, &p).unwrap();
    // Another app's folder cannot be recorded as inside this one's.
    f.0.borrow_mut().folders.extend([
        ("/mnt/x".to_string(), String::new()),
        ("/mnt/x/in".to_string(), String::new()),
    ]);
    let both = plan(&[("a", app("a", 'a')), ("b", app("b", 'b'))]);
    f.runner().place("b", "data", Some("/mnt/x/in")).unwrap();
    run(&f, &both).unwrap();
    let why = f.runner().place("a", "data", Some("/mnt/x")).unwrap_err();
    assert!(why.contains("a's folder"), "{why}");
    let why = f.runner().place("a", "data", Some(folder)).unwrap_err();
    assert!(why.contains("Daedalus's own folder"), "{why}");
    f.runner().place("b", "data", None).unwrap();
    run(&f, &p).unwrap();
    let mut other = p.clone();
    other.machine = "laptop".into();
    let why = run(&f, &other).unwrap_err();
    assert!(why.contains("runs the plan of desk"), "{why}");

    f.runner().off().unwrap();
    {
        let w = f.0.borrow();
        assert_eq!(w.boxes.keys().collect::<Vec<_>>(), ["theirs"]);
        assert!(w.networks.is_empty() && w.images.is_empty() && w.files.is_empty());
        // The folder stays, known as the app's for when it comes back.
        assert_eq!(w.folders[folder], "70:70");
        let made = Made {
            app: "a".into(),
            owner: Some((70, 70)),
        };
        assert_eq!(w.disk.folders[folder], made);
        assert_eq!(w.disk.current, None);
    }
    run(&f, &p).unwrap();
}

#[test]
fn a_start_that_fails_puts_back_what_ran() {
    let f = Fake::new();
    let first = plan(&[("a", app("a", 'a'))]);
    f.0.borrow_mut().broken.insert(image('d'));
    // With nothing before it, nothing is left.
    let why = run(&f, &plan(&[("a", app("a", 'd'))])).unwrap_err();
    assert!(why.contains("apps.a.runs.web stops"), "{why}");
    assert!(why.contains(": no way in with made"), "{why}");
    // Not when what it wrote holds one of its secrets.
    let mut a = app("a", 'd');
    a["secrets"] = json!({"key": {"source": "entered"}});
    let held = ("a/key".into(), "KEY=made\n".into());
    f.0.borrow_mut().secrets.extend([held]);
    let why = run(&f, &plan(&[("a", a)])).unwrap_err();
    assert!(
        why.contains("stops as soon") && !why.contains("made"),
        "{why}"
    );
    assert!(f.running().is_empty() && f.0.borrow().networks.is_empty());

    run(&f, &first).unwrap();
    let ran = f.running();
    let bad = plan(&[("a", app("a", 'd')), ("b", app("b", 'b'))]);
    let why = run(&f, &bad).unwrap_err();
    assert!(why.contains("What ran before runs again"), "{why}");
    assert_eq!(f.running(), ran);
    let disk = f.0.borrow().disk.clone();
    assert_eq!((disk.current, disk.next), (Some(first), None));

    // Built for another machine: known before what runs is touched.
    f.0.borrow_mut().foreign.insert(image('e'));
    let born = f.born("daedalus-a.web");
    let why = run(&f, &plan(&[("a", app("a", 'e'))])).unwrap_err();
    assert!(
        why.contains("apps.a.runs.web.image is built for linux/riscv64"),
        "{why}"
    );
    assert_eq!(f.born("daedalus-a.web"), born);
}

#[test]
fn a_secret_reaches_the_run_and_nothing_else() {
    let f = Fake::new();
    let mut a = app("a", 'a');
    a["secrets"] = json!({
        "own": {"source": "generated", "variable": "KEY"},
        "typed": {"source": "entered", "restarts": true},
    });
    a["runs"]["web"]["secrets"] = json!(["own", "typed"]);
    let p = plan(&[("a", a)]);
    let set = |name: &str, v: &str| f.0.borrow_mut().secrets.insert(name.into(), v.into());
    set("a/typed", "TOKEN=one");
    run(&f, &p).unwrap();
    let made = f.0.borrow().secrets["a/own"].clone();
    let env = f.0.borrow().boxes["daedalus-a.web"].env.clone().unwrap();
    assert_eq!(env, format!("{made}TOKEN=one\n"));
    assert!(!f.0.borrow().did.iter().any(|c| c.contains("TOKEN")));
    let kept = serde_json::to_string(&f.0.borrow().disk).unwrap();
    assert!(!kept.contains("TOKEN"));
    // Only a secret that says so restarts what reads it.
    let born = f.born("daedalus-a.web");
    set("a/own", "KEY=two\n");
    f.runner().keep().unwrap();
    assert_eq!(f.born("daedalus-a.web"), born);
    set("a/typed", "TOKEN=two");
    f.runner().keep().unwrap();
    assert_ne!(f.born("daedalus-a.web"), born);
}

/// An app with a secret in a variable, one in a file, and its network's range.
fn naming(c: char) -> Value {
    let mut a = app("a", c);
    a["secrets"] = json!({
        "own": {"source": "generated", "variable": "VALUE"},
        "typed": {"source": "entered", "variable": "KEY"},
    });
    a["runs"]["web"]["environment"] = json!({
        "URL": ["redis://:", {"secret": "own"}, "@cache"],
        "PROXY": [{"home": "proxy"}, ",::1"],
    });
    a["files"] = json!({"conf": {"text": ["key: \"", {"secret": "typed"}, "\"\n"]}});
    a["runs"]["web"]["mounts"] = json!([{"file": "conf", "target": "/conf"}]);
    a
}

#[test]
fn a_value_with_a_secret_is_filled_in_memory_and_nowhere_else() {
    let f = Fake::new();
    let p = plan(&[("a", naming('a'))]);
    let set = |v: &str| {
        let mut w = f.0.borrow_mut();
        w.secrets.insert("a/typed".into(), v.into())
    };
    let file = || {
        let w = f.0.borrow();
        assert_eq!(w.files.len(), 1);
        let (path, text) = w.files.iter().next().unwrap();
        (path.clone(), text.clone())
    };
    let born = || f.born("daedalus-a.web");
    // The last line that sets it, as podman reads such a file.
    set("KEY=old\nOTHER=x\nKEY=k=1\n");
    run(&f, &p).unwrap();
    let b = f.0.borrow().boxes["daedalus-a.web"].clone();
    assert_eq!(b.env.as_deref(), Some("URL=redis://:made1@cache\n"));
    assert!(b.args.contains(&"--env=PROXY=10.89.0.0/24,::1".to_string()));
    let (path, text) = file();
    assert_eq!(text, "key: \"k=1\"\n");
    let mount = format!("--mount=type=bind,source={path},destination=/conf,ro=true");
    assert!(path.starts_with("/run/files/a-") && b.args.contains(&mount));
    // On no command line, in no plan and in no name.
    let kept = serde_json::to_string(&f.0.borrow().disk).unwrap();
    for value in ["made1", "k=1"] {
        assert!(!f.0.borrow().did.iter().any(|c| c.contains(value)));
        assert!(!kept.contains(value) && !path.contains(value));
    }

    // The same again changes nothing; after a boot the file is there again.
    let was = born();
    run(&f, &p).unwrap();
    assert_eq!(born(), was);
    boot(&f);
    f.runner().keep().unwrap();
    assert_eq!(file(), (path.clone(), text));
    assert!(!f.0.borrow().did.iter().any(|c| c.starts_with("rm")));

    // A new value is in the file, by the same name, and starts the app again.
    let was = born();
    set("KEY=k2\n");
    f.runner().keep().unwrap();
    assert_eq!(file(), (path, "key: \"k2\"\n".into()));
    assert_ne!(born(), was);

    // None, or one the file cannot hold: the app waits, and says for what.
    for (v, says) in [
        ("KEY=\n", "is empty or not there"),
        ("OTHER=x\n", "is empty or not there"),
        ("KEY=a\"b\n", "has a quote, a backslash or a line break in it, and its file \"conf\" cannot hold that"),
    ] {
        set(v);
        let mut r = f.runner();
        r.keep().unwrap();
        let why = r.waiting["a"].clone();
        assert!(why.starts_with(&format!("Its secret \"typed\" {says}")), "{why}");
        assert!(why.contains("/s/a/typed.env") && !why.contains("a\"b"), "{why}");
        assert!(f.running().is_empty());
        // Asked for anew, it is refused before anything is touched.
        let mut again = naming('b');
        again["name"] = json!("again");
        let why = run(&f, &plan(&[("a", again)])).unwrap_err();
        assert!(why.contains(says) && why.contains("Nothing was started"), "{why}");
        set("KEY=k2\n");
        f.runner().keep().unwrap();
        assert_eq!(f.running().len(), 1);
    }

    f.runner().off().unwrap();
    assert!(f.0.borrow().files.is_empty());
}

/// An app that keeps something only its own made secret opens.
fn locked(id: &str, c: char) -> Value {
    let mut a = app(id, c);
    a["secrets"] = json!({"own": {"source": "generated", "variable": "KEY"}});
    a["runs"]["web"]["secrets"] = json!(["own"]);
    a
}

#[test]
fn a_made_secret_that_is_gone_stops_its_app_and_no_other_is_made() {
    let f = Fake::new();
    let p = plan(&[("a", locked("a", 'a')), ("b", locked("b", 'b'))]);
    run(&f, &p).unwrap();
    let was = f.0.borrow().secrets["a/own"].clone();
    let other = f.born("daedalus-b.web");
    assert_eq!(f.0.borrow().notes.len(), 2);

    // Gone, or emptied; on its own look or given the plan again.
    let words = "Its secret \"own\" is missing. Daedalus made it on 3 May 2026 and will not make another, because the old one opens what the app has kept. Bring /s/a/own.env back from a copy, and the app starts by itself.";
    for left in [None, Some("KEY=\n")] {
        f.0.borrow_mut().secrets.remove("a/own");
        let left = left.map(|l| ("a/own".to_string(), l.to_string()));
        f.0.borrow_mut().secrets.extend(left);
        let mut r = f.runner();
        r.keep().unwrap();
        assert_eq!(r.waiting["a"], words);
        assert_eq!(r.waiting.len(), 1);
        let seen = report(&mut r, None);
        assert_eq!(seen.apps[0].waiting.as_deref(), Some(words));
        assert!(!seen.well());
        r.check(&p).unwrap();
        assert_eq!(r.waits(&p).unwrap()["a"], words);
        r.apply().unwrap();
        assert_eq!(r.waiting["a"], words);
        assert_eq!(f.running().keys().collect::<Vec<_>>(), ["daedalus-b.web"]);
        assert_eq!(f.born("daedalus-b.web"), other);
        assert_eq!(f.0.borrow().minted, 2);
    }
    // A plan that changes another app goes on without it.
    let next = plan(&[("a", locked("a", 'a')), ("b", locked("b", 'c'))]);
    run(&f, &next).unwrap();
    assert_eq!(f.running()["daedalus-b.web"].0, image('c'));

    // A note that does not say when is still a note.
    f.0.borrow_mut().notes.insert("a/own".into(), String::new());
    let mut r = f.runner();
    r.keep().unwrap();
    assert!(r.waiting["a"].contains("Daedalus made it and will not"));

    // Brought back: it runs again, with the same value.
    f.0.borrow_mut().secrets.insert("a/own".into(), was.clone());
    r.keep().unwrap();
    assert!(r.waiting.is_empty());
    assert!(f.running().contains_key("daedalus-a.web"));
    let env = f.0.borrow().boxes["daedalus-a.web"].env.clone();
    assert_eq!(env, Some(was));
    assert_eq!(f.0.borrow().minted, 2);
}

#[test]
fn a_secret_from_before_its_note_is_kept_and_noted_once() {
    let f = Fake::new();
    let p = plan(&[("a", locked("a", 'a'))]);
    let old = ("a/own".to_string(), "KEY=old\n".to_string());
    f.0.borrow_mut().secrets.extend([old]);
    // No note can be written: the app runs, and it is tried again.
    f.0.borrow_mut().no_notes = true;
    run(&f, &p).unwrap();
    let born = f.born("daedalus-a.web");
    assert!(f.0.borrow().notes.is_empty());
    f.0.borrow_mut().no_notes = false;
    f.runner().keep().unwrap();
    assert_eq!(f.0.borrow().notes.len(), 1);
    // Noted once, and nothing was started again for it.
    f.0.borrow_mut()
        .notes
        .insert("a/own".into(), "2026-01-01T00:00:00Z".into());
    f.runner().keep().unwrap();
    let w = f.0.borrow();
    assert_eq!(w.notes["a/own"], "2026-01-01T00:00:00Z");
    assert_eq!((w.minted, w.secrets["a/own"].as_str()), (0, "KEY=old\n"));
    assert_eq!(w.boxes["daedalus-a.web"].born, born);
}

#[test]
fn a_secret_and_its_note_stay_when_the_app_goes() {
    let f = Fake::new();
    let p = plan(&[("a", locked("a", 'a')), ("b", app("b", 'b'))]);
    run(&f, &p).unwrap();
    let was = f.0.borrow().secrets.clone();
    // Out of the plan, then everything off: the folder stays, and so do they.
    run(&f, &plan(&[("b", app("b", 'b'))])).unwrap();
    f.runner().off().unwrap();
    assert!(f.0.borrow().folders.contains_key("/d/apps/a/data"));
    assert_eq!(f.0.borrow().notes.len(), 1);
    run(&f, &p).unwrap();
    assert_eq!(f.0.borrow().secrets, was);
    // Both gone, as with the app's data: made as the first time.
    f.0.borrow_mut().secrets.clear();
    f.0.borrow_mut().notes.clear();
    f.runner().keep().unwrap();
    assert_ne!(f.0.borrow().secrets, was);
    assert_eq!((f.0.borrow().minted, f.0.borrow().notes.len()), (2, 1));
}

#[test]
fn a_secret_and_its_note_are_files_of_one_folder() {
    let dir = std::env::temp_dir().join(format!("daedalus-made-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(made_at(&dir, "a", "own"), None);
    // No value, no note.
    assert!(note_made_at(&dir, "a", "own").is_err());
    put_secret_at(&dir, "a", "own", "KEY=x\n").unwrap();
    assert_eq!(made_at(&dir, "a", "own"), None);
    note_made_at(&dir, "a", "own").unwrap();
    let when = made_at(&dir, "a", "own").unwrap();
    assert!(crate::time::day(&when).is_some(), "{when}");
    let of = dir.join("secrets/a");
    let names = std::fs::read_dir(&of).unwrap();
    let mut names: Vec<_> = names.map(|e| e.unwrap().file_name()).collect();
    names.sort();
    assert_eq!(names, ["own.env", "own.made"]);
    // The value alone gone; then a note nobody can read.
    std::fs::remove_file(of.join("own.env")).unwrap();
    assert_eq!(made_at(&dir, "a", "own"), Some(when));
    std::fs::write(of.join("own.made"), [0xff]).unwrap();
    assert_eq!(made_at(&dir, "a", "own"), Some(String::new()));
    // The app's folder removed takes both.
    std::fs::remove_dir_all(of).unwrap();
    assert_eq!(made_at(&dir, "a", "own"), None);
    std::fs::remove_dir_all(dir).unwrap();
}

/// In a Mac's small Linux an address has a port of its own there, and only
/// what the plan gives an address has one. A computer that used to have them
/// has none after an update.
#[test]
fn only_a_mac_s_small_linux_has_ports() {
    let f = Fake::new();
    f.0.borrow_mut().published = true;
    let p = plan(&[("a", app("a", 'a')), ("b", app("b", 'b'))]);
    run(&f, &p).unwrap();
    let args = |f: &Fake| f.running()["daedalus-b.web"].1.clone();
    assert!(args(&f).contains(&"--publish=127.0.0.1:20001:80".into()));
    assert_eq!(f.runner().at("b", "web", 80).unwrap(), "20001");

    f.0.borrow_mut().published = false;
    f.runner().keep().unwrap();
    assert!(!args(&f).iter().any(|a| a.starts_with("--publish")));
    assert_eq!(f.runner().at("b", "web", 80).unwrap(), "daedalus-b.web:80");
}

#[test]
fn a_boot_starts_what_ran_and_a_hand_is_put_right() {
    let f = Fake::new();
    f.0.borrow_mut().published = true;
    run(&f, &plan(&[("a", app("a", 'a')), ("b", app("b", 'b'))])).unwrap();
    for b in f.0.borrow_mut().boxes.values_mut() {
        b.running = false;
    }
    let seen = f.runner().observe(&["b/web".into()], &[], false).unwrap();
    assert_eq!(seen.down, ["a/web"]);
    let ports = f.0.borrow().disk.ports.clone();
    f.runner().keep().unwrap();
    assert_eq!(f.running().len(), 2);
    f.0.borrow_mut().boxes.remove("daedalus-b.web");
    f.runner().keep().unwrap();
    assert_eq!(f.running().len(), 2);
    assert_eq!(f.0.borrow().disk.ports, ports);
}

/// A computer that had the third copy of an app takes no plan with the second.
#[test]
fn an_older_copy_never_replaces_a_newer_one() {
    let f = Fake::new();
    let mut p = plan(&[("a", app("a", 'a'))]);
    p.homes.insert("a".into(), 3);
    run(&f, &p).unwrap();
    let did = f.0.borrow().did.len();
    p.homes.insert("a".into(), 2);
    let why = run(&f, &p).unwrap_err();
    assert!(why.contains("this computer already had copy 3"), "{why}");
    assert_eq!(f.0.borrow().did.len(), did);
    p.homes.insert("a".into(), 4);
    run(&f, &p).unwrap();
}

/// The disk a folder was recorded on, there, away, and another one in its
/// place: its app waits and says so, and nobody else notices.
#[test]
fn an_app_waits_for_the_disk_its_folder_is_on() {
    let f = Fake::new();
    let films = "/mnt/films/seen";
    let disk = |id: &str, there: bool| {
        let mut w = f.0.borrow_mut();
        w.disks.insert("/".into(), "system".into());
        w.disks.remove("/mnt/films");
        w.folders.remove(films);
        if !id.is_empty() {
            w.disks.insert("/mnt/films".into(), id.into());
        }
        if there {
            w.folders.insert(films.into(), "alice".into());
        }
    };
    let mut a = app("a", 'a');
    a["folders"]["films"] = json!({"kind": "library", "owner": "person:alice"});
    a["runs"]["web"]["mounts"] = json!([{"folder": "films", "target": "/films"}]);
    a["without"] = json!({"mail": "It sends nothing."});
    // Lent, by the same place.
    let mut c = app("c", 'c');
    c["folders"]["data"] = json!({"kind": "state", "owner": "b"});
    let p = plan(&[("a", a), ("b", app("b", 'b')), ("c", c)]);
    disk("films-1", true);
    f.runner().place("a", "films", Some(films)).unwrap();
    assert_eq!(
        f.0.borrow().places["a"]["films"].disk.as_deref(),
        Some("films-1")
    );
    run(&f, &p).unwrap();
    let args = f.running()["daedalus-a.web"].1.clone();
    for has in [
        "--restart=no",
        "--mount=type=bind,source=/mnt/films/seen,destination=/films",
    ] {
        assert!(args.iter().any(|x| x == has), "{has} in {args:?}");
    }
    let (lent, own) = (f.born("daedalus-c.web"), f.born("daedalus-b.web"));
    let args = f.running()["daedalus-c.web"].1.clone();
    let mount = "--mount=type=bind,source=/d/apps/b/data,destination=/data";
    assert!(args.iter().any(|x| x == mount), "{args:?}");

    let waits = |words: &str| {
        let mut r = f.runner();
        r.keep().unwrap();
        assert!(!f.running().contains_key("daedalus-a.web"), "{words}");
        assert!(r.waiting["a"].starts_with(words), "{:?}", r.waiting);
        assert_eq!(r.waiting.len(), 1);
        let seen = report(&mut r, None);
        assert_eq!(seen.apps[0].waiting.as_ref(), Some(&r.waiting["a"]));
        assert!(!seen.well());
        let says = format!("{} runs without mail. It sends nothing.", seen.apps[0].name);
        assert_eq!(seen.apps[0].without, [says]);
    };
    // Away, with the folder's name left on the disk below; and another disk.
    disk("", true);
    waits("Waiting for the disk with /mnt/films/seen. Connect it");
    disk("", false);
    waits("Waiting for the disk with /mnt/films/seen. Connect it");
    disk("other", true);
    waits("Waiting for the disk with /mnt/films/seen. Connect it");
    disk("films-1", false);
    waits("The disk is here, but the folder /mnt/films/seen is not on it.");
    // Nothing was made in its place, and a plan given now is not refused.
    assert!(!f.0.borrow().folders.contains_key(films));
    let mut next = p.clone();
    next.apps.get_mut("a").unwrap().name = "A".into();
    run(&f, &next).unwrap();
    assert!(!f.running().contains_key("daedalus-a.web"));

    disk("films-1", true);
    let mut r = f.runner();
    r.keep().unwrap();
    assert!(r.waiting.is_empty());
    assert!(f.running().contains_key("daedalus-a.web"));
    assert_eq!(f.0.borrow().folders[films], "alice");
    assert_eq!(f.born("daedalus-c.web"), lent);
    assert_eq!(f.born("daedalus-b.web"), own);
    // Off takes the containers, never the folder or where it is.
    r.off().unwrap();
    assert_eq!(f.0.borrow().folders[films], "alice");
    assert_eq!(f.0.borrow().places["a"]["films"].at, films);
}

/// Everything stopped, and what was in memory gone.
fn boot(f: &Fake) {
    let mut w = f.0.borrow_mut();
    w.boxes.values_mut().for_each(|b| b.running = false);
    w.files.retain(|p, _| !p.starts_with("/run/"));
}

/// The power goes at every step of `act`, before it and after it; the next
/// start must leave what `whole` says, whichever it was.
fn cut_everywhere(before: &dyn Fn() -> Fake, act: &dyn Fn(&Fake), whole: &dyn Fn(&Fake, &str)) {
    let steps = {
        let f = before();
        f.0.borrow_mut().step = 0;
        act(&f);
        let n = f.0.borrow().step;
        n
    };
    assert!(steps > 5);
    for at in 1..=steps {
        for after in [false, true] {
            let f = before();
            {
                let mut w = f.0.borrow_mut();
                (w.step, w.cut) = (0, Some((at, after)));
            }
            let died = catch_unwind(AssertUnwindSafe(|| act(&f)));
            assert!(died.is_err(), "step {at}");
            f.0.borrow_mut().cut = None;
            // The boot after it: nothing runs until the agent looks.
            boot(&f);
            let mut r = f.runner();
            r.recover().unwrap();
            r.keep().unwrap();
            assert_eq!(f.0.borrow().disk.next, None);
            whole(&f, &format!("step {at}, after: {after}"));
        }
    }
}

/// `p` runs, whole, and nothing beside it is left.
fn holds_only(f: &Fake, p: &Plan, at: &str) {
    let mut want: BTreeMap<String, String> = BTreeMap::new();
    for (id, a) in &p.apps {
        for (run, r) in &a.runs {
            let image = render::image(&r.image).unwrap();
            want.insert(render::container(id, run), image);
        }
    }
    let have: BTreeMap<String, String> =
        f.running().into_iter().map(|(n, (i, _))| (n, i)).collect();
    assert_eq!(have, want, "{at}");
    let w = f.0.borrow();
    assert_eq!(w.boxes.len(), want.len(), "{at}");
    assert!(w.half_made.is_empty(), "{at}: {:?}", w.half_made);
    let networks: Vec<String> = p.apps.keys().map(|id| render::network(id)).collect();
    let there: Vec<String> = w.networks.keys().cloned().collect();
    assert_eq!(there, networks, "{at}");
}

#[test]
fn a_power_cut_at_any_step_leaves_a_whole_plan() {
    let old = plan(&[("a", app("a", 'a')), ("gone", app("gone", 'f'))]);
    let mut a = app("a", 'c');
    a["folders"]["data"]["user"] = json!(71);
    a["files"] = json!({"conf": {"text": "x"}});
    a["runs"]["web"]["mounts"] =
        json!([{"folder": "data", "target": "/data"}, {"file": "conf", "target": "/conf"}]);
    let new = plan(&[("a", a), ("b", app("b", 'b'))]);

    let ran_old = || {
        let f = Fake::new();
        run(&f, &old).unwrap();
        f
    };
    // Applying: the old plan, or the new one when that was already said.
    cut_everywhere(&ran_old, &|f| run(f, &new).unwrap(), &|f, at| {
        let current = f.0.borrow().disk.current.clone().unwrap();
        assert!(current == old || current == new, "{at}");
        holds_only(f, &current, at);
        let owner = if current == old { "70:70" } else { "71:71" };
        assert_eq!(f.0.borrow().folders["/d/apps/a/data"], owner, "{at}");
        // And it can be asked again.
        run(f, &new).unwrap();
        holds_only(f, &new, at);
    });
    // The first plan ever: nothing, or all of it.
    cut_everywhere(&Fake::new, &|f| run(f, &new).unwrap(), &|f, at| {
        let current = f.0.borrow().disk.current.clone();
        holds_only(f, &current.unwrap_or_else(|| nothing("desk")), at);
        run(f, &new).unwrap();
        holds_only(f, &new, at);
    });
    // A secret made on the way: one value ever, noted, and the one the app
    // has, wherever the power went.
    let kept = plan(&[("a", locked("a", 'a'))]);
    cut_everywhere(&Fake::new, &|f| run(f, &kept).unwrap(), &|f, at| {
        run(f, &kept).unwrap();
        holds_only(f, &kept, at);
        let w = f.0.borrow();
        assert_eq!((w.minted, w.notes.len()), (1, 1), "{at}");
        let given = w.boxes["daedalus-a.web"].env.as_ref();
        assert_eq!(given, w.secrets.get("a/own"), "{at}");
    });
    // So is one that is only part of a value, and the file it is in.
    let named = plan(&[("a", naming('a'))]);
    let with_key = || {
        let f = Fake::new();
        f.0.borrow_mut()
            .secrets
            .insert("a/typed".into(), "KEY=k1\n".into());
        f
    };
    cut_everywhere(&with_key, &|f| run(f, &named).unwrap(), &|f, at| {
        run(f, &named).unwrap();
        holds_only(f, &named, at);
        let w = f.0.borrow();
        assert_eq!((w.minted, w.files.len()), (1, 1), "{at}");
        let given = w.boxes["daedalus-a.web"].env.as_deref();
        assert_eq!(given, Some("URL=redis://:made1@cache\n"), "{at}");
    });
    // Undoing goes on once it was said.
    let both = || {
        let f = ran_old();
        run(&f, &new).unwrap();
        f
    };
    cut_everywhere(&both, &|f| f.runner().undo().unwrap(), &|f, at| {
        let current = f.0.borrow().disk.current.clone().unwrap();
        assert!(current == old || current == new, "{at}");
        holds_only(f, &current, at);
    });
    // So does a failed start on its way back.
    let bad = || {
        let f = ran_old();
        f.0.borrow_mut().broken.insert(image('c'));
        f
    };
    let fails = |f: &Fake| drop(run(f, &new).unwrap_err());
    cut_everywhere(&bad, &fails, &|f, at| holds_only(f, &old, at));
    // And switching off, which the next start asks for again.
    cut_everywhere(&both, &|f| f.runner().off().unwrap(), &|f, at| {
        f.runner().off().unwrap();
        holds_only(f, &nothing("desk"), at);
        assert!(f.0.borrow().images.is_empty(), "{at}");
    });
}

#[test]
fn the_switch_and_the_record_are_files() {
    let dir = std::env::temp_dir().join(format!("daedalus-containers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!is_on(&dir));
    set(&dir, false).unwrap();
    set(&dir, true).unwrap();
    assert!(is_on(&dir));
    set(&dir, false).unwrap();
    assert!(!is_on(&dir));

    assert_eq!(load(&dir), Ok(State::default()));
    assert_eq!(places_at(&dir), Ok(Places::default()));
    let place = json!({"a": {"data": {"at": "/mnt/x", "disk": "1"}}});
    let places: Places = serde_json::from_value(place).unwrap();
    save_places_at(&dir, &places).unwrap();
    assert_eq!(places_at(&dir), Ok(places));
    // Every field a plan can have comes back as it was.
    let doc = include_str!("../../../../nix/tests/plan.json");
    let state = State {
        current: Some(Plan::read(&serde_json::from_str(doc).unwrap()).unwrap()),
        ..Default::default()
    };
    save_at(&dir, &state).unwrap();
    assert_eq!(load(&dir), Ok(state));
    std::fs::write(dir.join("state.json"), "{").unwrap();
    assert!(load(&dir).unwrap_err().contains("nothing is touched"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn one_thing_is_asked_at_a_time_and_only_while_it_is_on() {
    let hub = ContainersHub::default();
    assert!(hub.ask(Ask::Undo).unwrap_err().contains("off"));
    hub.publish(ContainersReport::default());
    assert!(hub.ask(Ask::Undo).unwrap_err().contains("off"));
    let on = ContainersReport {
        on: true,
        ..Default::default()
    };
    hub.publish(on.clone());
    assert_eq!(hub.ask(Ask::Undo), Ok(1));
    assert!(hub.ask(Ask::Undo).unwrap_err().contains("busy"));
    assert_eq!(hub.take(), Some((1, Ask::Undo)));
    hub.doing(Some("Going back"));
    assert!(hub.ask(Ask::Undo).unwrap_err().contains("busy"));
    hub.publish(on);
    assert_eq!(hub.ask(Ask::Undo), Ok(2));
}

#[test]
fn a_computer_starts_its_apps_with_no_other_one_on() {
    let p = plan(&[("a", app("a", 'a')), ("b", app("b", 'b'))]);
    let f = Fake::new();
    run(&f, &p).unwrap();
    // The power comes back: nothing runs, and nobody is there to send a plan.
    for b in f.0.borrow_mut().boxes.values_mut() {
        b.running = false;
    }
    f.0.borrow_mut().did.clear();
    let mut r = f.runner();
    assert!(!r.recover().unwrap(), "nothing was interrupted");
    r.keep().unwrap();
    holds_only(&f, &p, "after the power cut");
    let did = f.0.borrow().did.join("\n");
    assert!(!did.contains("pull"), "{did}");
}

#[test]
fn a_machine_rests_only_when_nothing_is_to_run() {
    let f = Fake::new();
    let mut r = f.runner();
    assert!(r.idle(), "nothing was ever asked");
    run(&f, &plan(&[("a", app("a", 'a'))])).unwrap();
    r = f.runner();
    assert!(!r.idle());
    run(&f, &plan(&[])).unwrap();
    r = f.runner();
    assert!(r.idle(), "the plan has no app");
    // What does not run is not asked for.
    f.0.borrow_mut().did.clear();
    r.observe(&[], &[], false).unwrap();
    assert!(f.0.borrow().did.is_empty());
    assert!(r.state.previous.is_some());
    r.forget();
    assert_eq!(r.state, State::default());
}

#[test]
fn a_machine_may_refuse_a_folder() {
    let f = Fake::new();
    (f.0.borrow_mut().folders).insert("/mnt/shut".into(), "ana".into());
    let mut r = f.runner();
    let why = r.place("a", "data", Some("/mnt/shut")).unwrap_err();
    assert_eq!(why, "not here");
    assert!(f.0.borrow().places.is_empty());
}

#[test]
fn removing_leaves_no_record_and_says_so_last() {
    let dir = std::env::temp_dir().join(format!("daedalus-forget-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("secrets/a")).unwrap();
    std::fs::write(dir.join("state.json"), "{}").unwrap();
    std::fs::write(dir.join("remove"), "").unwrap();
    forget_all(&dir).unwrap();
    assert!(!dir.exists());
}

/// An app of three parts, each image a letter: the page starts after the
/// other two are ready.
fn parts(page: char, cache: char, database: char) -> Value {
    let mut a = app("a", page);
    a["runs"] = json!({
        "a": {
            "image": image(page), "environment": {}, "mounts": [],
            "dependsOn": ["cache", "database"],
        },
        "cache": {
            "image": image(cache), "environment": {}, "mounts": [],
            "arguments": ["quick", "--save", "a b"],
            "ready": {"port": 6379, "path": "/ready"}, "stopSeconds": 5,
        },
        "database": {
            "image": image(database), "environment": {"TZ": "Etc/UTC"},
            "mounts": [{"folder": "data", "target": "/data"}],
            "ready": {"port": 5432}, "stopSeconds": 60,
        },
    });
    a["addresses"]["web"]["run"] = json!("a");
    a
}

fn parts_plan(apps: &[(&str, Value)]) -> Plan {
    let mut p = plan(apps);
    p.timezone = Some("Europe/Lisbon".into());
    p
}

const PARTS: [&str; 3] = ["daedalus-a.a", "daedalus-a.cache", "daedalus-a.database"];

#[test]
fn the_parts_of_an_app_start_in_order_and_each_once_it_is_ready() {
    let f = Fake::new();
    f.0.borrow_mut().inits.insert(image('d'));
    run(&f, &parts_plan(&[("a", parts('1', 'c', 'd'))])).unwrap();
    let [page, cache, database] = PARTS.map(|n| f.0.borrow().boxes[n].clone());
    assert!(page.born > cache.born && page.born > database.born);
    let has = |b: &Held, all: &[&str]| {
        for one in all {
            assert!(b.args.iter().any(|a| a == one), "{one} in {:?}", b.args);
        }
    };
    for (b, name, seconds) in [
        (&page, "a", 30),
        (&cache, "a-cache", 5),
        (&database, "a-database", 60),
    ] {
        has(
            b,
            &[
                "--network=daedalus-a",
                &format!("--network-alias={name}"),
                &format!("--stop-timeout={seconds}"),
                "--shm-size=1g",
                "--security-opt=no-new-privileges",
            ],
        );
    }
    has(&page, &["--init", "--env=TZ=Europe/Lisbon"]);
    has(&database, &["--env=TZ=Etc/UTC"]);
    // Its own init has to be the first process there.
    assert!(!database.args.contains(&"--init".into()));
    let words = [&image('c'), "quick", "--save", "a b"];
    assert!(cache.args.ends_with(&words.map(String::from)));
    // The network is made so that no other one has a way in.
    assert!(f
        .0
        .borrow()
        .did
        .iter()
        .any(|c| c.starts_with("network create --opt=isolate=true")));
}

#[test]
fn a_podman_without_an_init_still_runs_the_app() {
    let f = Fake::new();
    f.0.borrow_mut().no_init = true;
    let p = plan(&[("a", app("a", 'a'))]);
    run(&f, &p).unwrap();
    holds_only(&f, &p, "no init");
    assert!(!f.running()["daedalus-a.web"].1.contains(&"--init".into()));
}

#[test]
fn a_part_that_dies_starts_again_and_the_others_do_not_notice() {
    let f = Fake::new();
    let p = parts_plan(&[("a", parts('1', 'c', 'd'))]);
    run(&f, &p).unwrap();
    for (gone, by_hand) in PARTS.iter().flat_map(|n| [(n, false), (n, true)]) {
        let was = PARTS.map(|n| f.born(n));
        if by_hand {
            f.0.borrow_mut().boxes.remove(*gone);
        } else {
            f.0.borrow_mut().boxes.get_mut(*gone).unwrap().running = false;
        }
        f.runner().keep().unwrap();
        holds_only(&f, &p, gone);
        for (n, was) in PARTS.iter().zip(was) {
            assert_eq!(f.born(n) != was, n == gone, "{gone}: {n}");
        }
    }
}

#[test]
fn a_part_that_is_never_ready_starts_nothing_after_it_and_goes_back_whole() {
    let f = Fake::new();
    f.0.borrow_mut().mute.insert(image('2'));
    f.0.borrow_mut().broken.insert(image('4'));
    let never = parts_plan(&[("a", parts('1', 'c', '2'))]);
    let why = run(&f, &never).unwrap_err();
    assert!(
        why.contains("apps.a: its part \"a\" waits for \"database\", which does not answer on port 5432, and did not in three minutes"),
        "{why}"
    );
    let started = |f: &Fake| {
        f.0.borrow()
            .did
            .iter()
            .any(|c| c.contains("--name=daedalus-a.a "))
    };
    assert!(!started(&f) && f.running().is_empty() && f.0.borrow().networks.is_empty());

    // An update of one part: what ran is whole again, and its data is there.
    let good = parts_plan(&[("a", parts('1', 'c', 'd')), ("b", app("b", 'b'))]);
    run(&f, &good).unwrap();
    let ran = f.running();
    let (b, page) = (f.born("daedalus-b.web"), f.born("daedalus-a.a"));
    for (bad, says) in [
        (
            parts('1', '2', 'd'),
            "apps.a.runs.cache does not answer at /ready on port 6379",
        ),
        (
            parts('3', 'c', '4'),
            "apps.a.runs.database stops as soon as it starts",
        ),
        (
            parts('1', 'c', '4'),
            "apps.a.runs.database stops as soon as it starts",
        ),
        (
            parts('4', 'c', 'd'),
            "apps.a.runs.a stops as soon as it starts",
        ),
    ] {
        let why = run(&f, &parts_plan(&[("a", bad), ("b", app("b", 'b'))])).unwrap_err();
        assert!(
            why.contains(says) && why.ends_with("What ran before runs again."),
            "{why}"
        );
        assert_eq!(f.running(), ran);
        assert_eq!(f.born("daedalus-b.web"), b);
        assert_eq!(f.0.borrow().folders["/d/apps/a/data"], "70:70");
    }
    assert_ne!(f.born("daedalus-a.a"), page);

    // After a boot, a part that no longer answers holds up its own app alone.
    f.0.borrow_mut().mute.insert(image('d'));
    boot(&f);
    let mut r = f.runner();
    r.keep().unwrap();
    assert!(
        r.waiting["a"].starts_with("Not all of it runs yet: its part \"a\" waits for \"database\"")
    );
    let up: Vec<String> = f.running().into_keys().collect();
    assert_eq!(
        up,
        ["daedalus-a.cache", "daedalus-a.database", "daedalus-b.web"]
    );
    f.0.borrow_mut().mute.clear();
    r.keep().unwrap();
    assert!(r.waiting.is_empty());
    holds_only(&f, &good, "ready at last");
}

#[test]
fn a_power_cut_between_any_two_parts_leaves_a_whole_app() {
    let old = parts_plan(&[("a", parts('1', 'c', 'd'))]);
    let new = parts_plan(&[("a", parts('1', 'e', 'f'))]);
    let ran_old = || {
        let f = Fake::new();
        run(&f, &old).unwrap();
        f
    };
    for (before, p) in [(&Fake::new as &dyn Fn() -> Fake, &old), (&ran_old, &new)] {
        cut_everywhere(before, &|f| run(f, p).unwrap(), &|f, at| {
            let current = f.0.borrow().disk.current.clone();
            holds_only(f, &current.unwrap_or_else(|| nothing("desk")), at);
            run(f, p).unwrap();
            holds_only(f, p, at);
            let of = PARTS.map(|n| f.born(n));
            assert!(
                f.0.borrow().folders.contains_key("/d/apps/a/data") && of[0] > 0,
                "{at}"
            );
        });
    }
    // On its way back from a part that never answers.
    let bad = || {
        let f = ran_old();
        f.0.borrow_mut().mute.insert(image('f'));
        f
    };
    let fails = |f: &Fake| drop(run(f, &new).unwrap_err());
    cut_everywhere(&bad, &fails, &|f, at| holds_only(f, &old, at));
    // Removed: nothing is left but the folder with the data.
    let none = plan(&[]);
    cut_everywhere(&ran_old, &|f| run(f, &none).unwrap(), &|f, at| {
        run(f, &none).unwrap();
        holds_only(f, &none, at);
        assert_eq!(f.0.borrow().folders["/d/apps/a/data"], "70:70", "{at}");
    });
}

#[test]
fn a_boot_starts_the_parts_in_order_again() {
    let f = Fake::new();
    let p = parts_plan(&[("a", parts('1', 'c', 'd'))]);
    run(&f, &p).unwrap();
    boot(&f);
    f.runner().keep().unwrap();
    holds_only(&f, &p, "after a boot");
    let [page, cache, database] = PARTS.map(|n| f.born(n));
    assert!(page > cache && page > database);
}

// ── room for it (node/checks/) ────────────────────────────────────────────

/// `app`, which says it needs this much memory.
fn hungry(id: &str, c: char, mb: u32) -> Value {
    let mut a = app(id, c);
    a["runs"]["web"]["limits"] = json!({"memoryMb": mb});
    a
}

/// One app runs, and what this computer has is what `spoil` makes of plenty.
fn one_runs(spoil: impl FnOnce(&mut checks::Here)) -> Fake {
    let f = Fake::new();
    run(&f, &plan(&[("a", app("a", '1'))])).unwrap();
    let mut here = checks::Here::plenty();
    spoil(&mut here);
    f.0.borrow_mut().here = Some(here);
    f.0.borrow_mut().did.clear();
    f
}

fn pulled(f: &Fake) -> bool {
    f.0.borrow().did.iter().any(|d| d.starts_with("pull"))
}

const MEMORY: u64 = checks::MB;

#[test]
fn an_app_that_needs_more_than_there_is_is_refused_and_the_others_run_on() {
    let f = one_runs(|h| h.memory_for_apps = Some(500 * MEMORY));
    let before = f.running();
    let mut r = f.runner();
    let two = plan(&[("a", app("a", '1')), ("b", hungry("b", '2', 768))]);
    assert_eq!(
        r.may_add(&two).unwrap_err(),
        "b needs 768 MB of free memory. This computer has 500 MB free. Turn off another app, \
         and try again. Nothing was started."
    );
    // Not one question to podman for it: on a Mac nothing was downloaded.
    assert!(f.0.borrow().did.is_empty());
    assert_eq!(f.running(), before);
    // What it asks for is there: it runs.
    let less = plan(&[("a", app("a", '1')), ("b", hungry("b", '2', 400))]);
    assert_eq!(r.may_add(&less), Ok(()));
    run(&f, &less).unwrap();
    // The same app asking for more is asked for the rest alone.
    let more = |mb| plan(&[("a", app("a", '1')), ("b", hungry("b", '2', mb))]);
    assert_eq!(f.runner().may_add(&more(900)), Ok(()));
    let why = f.runner().may_add(&more(1000)).unwrap_err();
    assert!(why.starts_with("b needs 600 MB of free memory."), "{why}");
}

/// A disk that is full while apps run says so by name, whatever podman says,
/// and the words go with the disk's room.
#[test]
fn a_disk_that_fills_under_what_runs_is_said_and_forgotten() {
    let f = one_runs(|h| h.disk = Some(0));
    let mut r = f.runner();
    let now = report(&mut r, Some("podman ps: no space left on device".into()));
    let why = now.problem.clone().unwrap();
    assert!(
        why.contains("the apps' data") && why.contains("Make room"),
        "{why}"
    );
    // What runs is still seen, and it is looked at again soon.
    assert!(now.apps[0].runs[0].running && !now.well());
    f.0.borrow_mut().here = None;
    assert_eq!(report(&mut r, None).problem, None);
}

/// Podman still says it runs, and starting it does nothing: it is made anew.
#[test]
fn a_part_whose_process_is_gone_is_seen_and_made_again() {
    let f = one_runs(|_| {});
    let mut r = f.runner();
    r.keep().unwrap();
    assert!(!r.ended());
    let was = f.born("daedalus-a.web");
    f.0.borrow_mut().dead.insert(was);
    assert!(r.ended());
    assert!(!report(&mut r, None).apps[0].runs[0].running);
    r.keep().unwrap();
    assert!(f.born("daedalus-a.web") > was);
    assert!(report(&mut r, None).well() && !r.ended());
}

#[test]
fn a_part_that_keeps_crashing_rests_between_tries_and_is_said() {
    let f = Fake::new();
    let two = plan(&[("a", app("a", '1')), ("b", app("b", '2'))]);
    run(&f, &two).unwrap();
    let web = "daedalus-a.web";
    let podman_did = |times| {
        f.0.borrow_mut().again.insert(web.into(), times);
    };
    // Counted from what it was when the agent came.
    podman_did(100);
    let mut r = f.runner();
    r.keep().unwrap();
    // A few times is not all the time.
    podman_did(104);
    r.keep().unwrap();
    assert!(r.waiting.is_empty() && f.running().len() == 2);
    f.0.borrow_mut().later = 299;
    podman_did(105);
    r.keep().unwrap();
    assert!(r.waiting["a"].contains("keeps stopping"), "{:?}", r.waiting);
    // Gone, or podman would go on starting it.
    let there = || f.0.borrow().boxes.keys().cloned().collect::<Vec<_>>();
    assert_eq!(there(), ["daedalus-b.web"]);
    f.0.borrow_mut().later = 350;
    r.keep().unwrap();
    assert!(!f.running().contains_key(web));
    f.0.borrow_mut().later = 360;
    r.keep().unwrap();
    assert!(r.waiting.is_empty() && f.running().contains_key(web));
    // Once more is enough for the next rest, until it ran for a while.
    podman_did(1);
    r.keep().unwrap();
    assert!(r.waiting.contains_key("a") && there().len() == 1);
    f.0.borrow_mut().later = 1000;
    r.keep().unwrap();
    podman_did(1);
    r.keep().unwrap();
    assert!(r.waiting.is_empty() && f.running().contains_key(web));
    f.0.borrow_mut().later = 2000;
    // One podman does not start itself is counted by the starts here.
    let stop = || f.0.borrow_mut().boxes.get_mut(web).unwrap().running = false;
    for _ in 0..5 {
        stop();
        r.keep().unwrap();
    }
    stop();
    r.keep().unwrap();
    assert!(r.waiting.contains_key("a") && !f.running().contains_key(web));
    // Asked for by a person, it is started at once.
    r.up(&two, true).unwrap();
    assert!(f.running().contains_key(web));
}

/// One that cannot start is said and tried again; the others are up at once.
#[test]
fn an_app_that_cannot_start_keeps_no_other_from_it() {
    let f = Fake::new();
    let two = plan(&[("a", app("a", '1')), ("b", app("b", '2'))]);
    run(&f, &two).unwrap();
    f.0.borrow_mut().boxes.clear();
    // Its image went, and the first pull fails.
    f.0.borrow_mut().images.clear();
    f.0.borrow_mut().fills = Some((u64::MAX, true));
    let why = f.runner().keep().unwrap_err();
    assert!(why.contains("apps.a.runs.web did not start"), "{why}");
    assert_eq!(f.running().keys().collect::<Vec<_>>(), ["daedalus-b.web"]);
    f.runner().keep().unwrap();
    assert_eq!(f.running().len(), 2);
}

#[test]
fn a_computer_with_no_room_left_still_takes_an_app_away() {
    let f = Fake::new();
    let both = plan(&[("a", app("a", '1')), ("b", app("b", '2'))]);
    run(&f, &both).unwrap();
    let mut here = checks::Here::plenty();
    (here.disk, here.memory, here.memory_for_apps) = (Some(0), Some(0), Some(0));
    f.0.borrow_mut().here = Some(here);
    // What runs goes on, and going back and removing are never refused.
    f.runner().keep().unwrap();
    let one = plan(&[("a", app("a", '1'))]);
    assert_eq!(f.runner().may_add(&one), Ok(()));
    run(&f, &one).unwrap();
    assert_eq!(f.running().len(), 1);
    f.runner().undo().unwrap();
    assert_eq!(f.running().len(), 2);
}

#[test]
fn images_that_do_not_fit_are_refused_before_a_pull() {
    let f = one_runs(|h| h.disk = Some(6 * checks::GB));
    let two = plan(&[("a", app("a", '1')), ("b", locked("b", '2'))]);
    f.0.borrow_mut().sizes = [(image('2'), Ok(checks::GB))].into();
    assert_eq!(
        run(&f, &two).unwrap_err(),
        "b needs 7 GB of free disk. This computer has 6 GB free. Make room, and try again. \
         Nothing was started."
    );
    // A size nobody can tell is not taken for a small one.
    f.0.borrow_mut().sizes = [(image('2'), Err("it answered 503".into()))].into();
    let why = run(&f, &two).unwrap_err();
    assert!(
        why.contains("could not be downloaded from example.org: it answered 503. Nothing"),
        "{why}"
    );
    assert!(!pulled(&f) && f.0.borrow().minted == 0);
    assert_eq!(f.running().len(), 1);
    // One that is here already is not brought, so nothing is asked of it.
    f.0.borrow_mut().images.insert(image('2'));
    run(&f, &two).unwrap();
}

#[test]
fn a_disk_that_fills_between_the_check_and_the_start_stops_it_whole() {
    let two = plan(&[("a", app("a", '1')), ("b", app("b", '2'))]);
    let whole = |f: &Fake, why: String| {
        assert!(why.starts_with("b needs 2 GB of free disk."), "{why}");
        assert!(why.contains("This computer has 1 GB free."), "{why}");
        assert!(why.ends_with("Nothing was started."), "{why}");
        assert_eq!(f.running().len(), 1);
        assert_eq!(f.0.borrow().disk.next, None);
        // With room again, the same plan runs.
        f.0.borrow_mut().here = None;
        run(f, &two).unwrap();
        assert_eq!(f.running().len(), 2);
    };
    // After it was checked.
    let f = one_runs(|_| ());
    let mut r = f.runner();
    r.check(&two).unwrap();
    f.0.borrow_mut().here.as_mut().unwrap().disk = Some(checks::GB);
    whole(&f, r.apply().unwrap_err());
    // While its image came, which came whole; and one that did not.
    let f = one_runs(|_| ());
    f.0.borrow_mut().fills = Some((checks::GB, false));
    whole(&f, run(&f, &two).unwrap_err());
    let f = one_runs(|_| ());
    f.0.borrow_mut().fills = Some((checks::GB, true));
    let why = run(&f, &two).unwrap_err();
    assert!(
        why.starts_with("b needs 3 GB of free disk. This computer has 1 GB free."),
        "{why}"
    );
    // A pull that failed with room to spare says why itself.
    let f = one_runs(|_| ());
    f.0.borrow_mut().fills = Some((90 * checks::GB, true));
    assert!(run(&f, &two).unwrap_err().contains("was not pulled"));
}

fn order(put: Plan, going: &[&str], delete: &[&str]) -> Carry {
    let set = |of: &[&str]| of.iter().map(|id| id.to_string()).collect();
    Carry {
        put,
        going: set(going),
        delete: set(delete),
        fresh: BTreeSet::new(),
    }
}

#[test]
fn an_order_leaves_what_it_does_not_name() {
    let f = Fake::new();
    run(&f, &plan(&[("a", app("a", 'a')), ("b", app("b", 'b'))])).unwrap();
    // The home calls this computer something else by now.
    let mut put = plan(&[("c", app("c", 'c'))]);
    put.machine = "studio".into();
    f.runner().carry(&order(put, &[], &[])).unwrap();
    let all = [
        ("a", app("a", 'a')),
        ("b", app("b", 'b')),
        ("c", app("c", 'c')),
    ];
    holds_only(&f, &plan(&all), "put");
    let now = f.0.borrow().disk.current.clone().unwrap();
    assert_eq!(now.machine, "desk");
    let was = f.0.borrow().boxes["daedalus-a.web"].clone();
    f.runner().carry(&order(plan(&[]), &["c"], &[])).unwrap();
    holds_only(&f, &plan(&all[..2]), "taken off");
    assert!(f.0.borrow().folders.contains_key("/d/apps/c/data"));
    assert_eq!(
        f.0.borrow().boxes["daedalus-a.web"],
        was,
        "a noticed nothing"
    );
}

#[test]
fn a_folder_another_app_uses_is_not_deleted_and_nothing_stops() {
    let f = Fake::new();
    let mut c = app("c", 'c');
    c["folders"]["data"] = json!({"kind": "state", "owner": "b"});
    let p = plan(&[("b", app("b", 'b')), ("c", c)]);
    run(&f, &p).unwrap();
    let no = f.runner().carry(&order(plan(&[]), &["b"], &["b"]));
    assert_eq!(no.unwrap_err(), "c uses its folders. Nothing was removed.");
    holds_only(&f, &p, "refused");
    assert!(f.0.borrow().folders.contains_key("/d/apps/b/data"));
}

#[test]
fn deleted_is_gone_wherever_the_power_goes() {
    let both = plan(&[("a", locked("a", 'a')), ("b", locked("b", 'b'))]);
    let one = plan(&[("b", locked("b", 'b'))]);
    let before = || {
        let f = Fake::new();
        run(&f, &both).unwrap();
        f
    };
    let go = |f: &Fake| {
        let gone = order(plan(&[]), &["a"], &["a"]);
        f.runner().carry(&gone).unwrap();
    };
    cut_everywhere(&before, &go, &|f, at| {
        // The order is asked again until it is answered.
        go(f);
        holds_only(f, &one, at);
        let w = f.0.borrow();
        assert!(!w.folders.contains_key("/d/apps/a/data"), "{at}");
        assert!(w.folders.contains_key("/d/apps/b/data"), "{at}");
        let secrets: Vec<_> = w.secrets.keys().cloned().collect();
        assert_eq!(secrets, ["b/own"], "{at}");
        assert_eq!(w.notes.len(), 1, "{at}");
    });
}

#[test]
fn a_first_start_that_was_cut_begins_again_from_nothing() {
    let data = "/d/apps/c/data";
    let before = || {
        let f = Fake::new();
        run(&f, &plan(&[("a", app("a", 'a'))])).unwrap();
        f
    };
    let go = |f: &Fake| {
        let mut c = order(plan(&[("c", app("c", 'c'))]), &[], &[]);
        c.fresh = ["c".to_string()].into();
        f.runner().carry(&c).unwrap();
    };
    cut_everywhere(&before, &go, &|f, at| {
        let (runs, had) = {
            let mut w = f.0.borrow_mut();
            let now = w.disk.current.as_ref();
            let runs = now.is_some_and(|p| p.apps.contains_key("c"));
            let there = w.folders.get_mut(data);
            (runs, there.map(|o| std::mem::replace(o, "used".into())))
        };
        go(f);
        let both = [("a", app("a", 'a')), ("c", app("c", 'c'))];
        holds_only(f, &plan(&both), at);
        let w = f.0.borrow();
        // Once it ran, what is in it is somebody's.
        let used = w.folders[data] == "used";
        assert_eq!(used, runs && had.is_some(), "{at}");
        assert_eq!(w.folders["/d/apps/a/data"], "70:70", "{at}");
    });
}

#[test]
fn a_folder_a_person_chose_is_theirs_and_stays() {
    let f = Fake::new();
    let films = "/mnt/films/seen";
    f.0.borrow_mut()
        .folders
        .insert(films.into(), "alice".into());
    f.0.borrow_mut()
        .disks
        .insert("/mnt/films".into(), "films-1".into());
    f.runner().place("a", "data", Some(films)).unwrap();
    run(&f, &plan(&[("a", app("a", 'a'))])).unwrap();
    f.runner().carry(&order(plan(&[]), &["a"], &["a"])).unwrap();
    assert!(f.running().is_empty());
    assert!(f.0.borrow().folders.contains_key(films));
}

/// `a` with a secret and a picked folder beside `b`, which share nothing.
fn two_apps() -> Fake {
    let f = Fake::new();
    let mut a = locked("a", 'a');
    a["folders"]["films"] = json!({"kind": "library", "owner": "a"});
    f.0.borrow_mut()
        .folders
        .insert("/mnt/films".into(), "0:0".into());
    f.runner().place("a", "films", Some("/mnt/films")).unwrap();
    run(&f, &plan(&[("a", a), ("b", app("b", 'b'))])).unwrap();
    f
}

/// Nothing of `a` but what a person picked for it.
fn only_b(f: &Fake, at: &str) {
    holds_only(f, &plan(&[("b", app("b", 'b'))]), at);
    let w = f.0.borrow();
    let folders: Vec<&str> = w.folders.keys().map(String::as_str).collect();
    assert_eq!(folders, ["/d/apps/b/data", "/mnt/films"], "{at}");
    assert_eq!(w.images.len(), 1, "{at}: its image is nobody else's");
    assert!(w.secrets.is_empty() && w.notes.is_empty(), "{at}");
    assert!(w.places.is_empty(), "{at}");
    assert!(!w.disk.folders.values().any(|made| made.app == "a"), "{at}");
    assert_eq!((&w.disk.removing, &w.disk.previous), (&None, &None), "{at}");
}

#[test]
fn an_app_goes_and_its_data_stays_unless_it_is_said_too() {
    let f = two_apps();
    let mut r = f.runner();
    let said = r.goes("a").unwrap();
    assert!(said.contains("Its data is 1.0 GB in /d/apps/a."), "{said}");
    assert!(said.contains("passwords and keys of its own"), "{said}");
    assert!(said.contains("/mnt/films is yours and stays"), "{said}");
    assert_eq!(f.running().len(), 2, "to ask changes nothing");

    let was = f.0.borrow().secrets.clone();
    let said = r.remove_app("a", false).unwrap();
    assert!(said.contains("Its data is in /d/apps/a"), "{said}");
    holds_only(&f, &plan(&[("b", app("b", 'b'))]), "kept");
    assert!(f.0.borrow().folders.contains_key("/d/apps/a/data"));
    assert_eq!(f.0.borrow().secrets, was);
    assert_eq!(r.kept(), ["a"]);
    assert!(r.remove_app("a", false).unwrap_err().contains("was kept"));
    // It comes back on what it had.
    r.undo().unwrap();
    assert_eq!(f.0.borrow().secrets, was);
    assert_eq!((f.running().len(), f.0.borrow().minted), (2, 1));
    // Gone, then its data at a later word.
    r.remove_app("a", false).unwrap();
    let said = r.remove_app("a", true).unwrap();
    assert!(said.contains("/mnt/films is yours and was not touched"));
    only_b(&f, "later");
    assert!(r.kept().is_empty() && r.goes("a").is_err());
    assert!(r.undo().is_err(), "there is nothing to go back to");
}

#[test]
fn an_app_and_its_data_go_at_once_while_it_runs_wherever_the_power_goes() {
    let gone = |f: &Fake| drop(f.runner().remove_app("a", true).unwrap());
    let f = two_apps();
    gone(&f);
    only_b(&f, "whole");
    cut_everywhere(&two_apps, &gone, &|f, at| {
        // Said and not yet written down is not said; asked again, it goes on.
        if f.running().len() == 2 {
            gone(f);
        }
        only_b(f, at);
    });
    // Without its data, a cut never takes any.
    let kept = |f: &Fake| drop(f.runner().remove_app("a", false).unwrap());
    cut_everywhere(&two_apps, &kept, &|f, at| {
        let w = f.0.borrow();
        assert!(w.folders.contains_key("/d/apps/a/data"), "{at}");
        assert_eq!((w.secrets.len(), w.notes.len()), (1, 1), "{at}");
    });
}

#[test]
fn data_that_may_not_go_stops_nothing() {
    let refused = |f: &Fake, app: &str| {
        let was = f.0.borrow().disk.clone();
        let why = f.runner().remove_app(app, true).unwrap_err();
        assert_eq!(f.0.borrow().disk, was);
        assert_eq!(f.running().len(), was.current.unwrap().apps.len());
        why
    };
    // What is no app's name is never a path.
    for no in ["..", ".", "", "a/data", "../b", "a,b", "nobody"] {
        refused(&two_apps(), no);
    }
    // Its folder was made a link to somewhere else.
    let f = two_apps();
    f.0.borrow_mut()
        .folders
        .insert("/d/apps/a".into(), "link".into());
    assert!(refused(&f, "a").contains("goes through a link"));
    // Another disk is connected in it.
    let f = two_apps();
    (f.0.borrow_mut().disks).insert("/d/apps/a/data/usb".into(), "x".into());
    assert!(refused(&f, "a").contains("/d/apps/a/data/usb"));
    // Another app reads it.
    let f = Fake::new();
    let mut b = app("b", 'b');
    b["folders"]["data"]["owner"] = json!("a");
    let both = plan(&[("a", app("a", 'a')), ("b", b)]);
    if run(&f, &both).is_ok() {
        assert!(refused(&f, "a").contains("remove that one first"));
    }
}

/// Three versions of an app's image; the last is the newest a server proved.
/// `parts` has a database that stayed as it was, and nothing on arm64.
const LIST: &str = r#"{"images": {
  "a": {"repository": "example.org/app", "tag": "3", "digest": "sha256:C",
        "download": {"amd64": 9, "arm64": 8}, "before": ["sha256:B", "sha256:A"]},
  "parts": {"repository": "example.org/page", "tag": "6", "digest": "sha256:E",
        "download": {"amd64": 9}, "before": ["sha256:D"]},
  "parts-database": {"repository": "docker.io/library/postgres", "tag": "18", "digest": "sha256:F",
        "download": {"amd64": 9, "arm64": 8}},
  "other-database": {"repository": "docker.io/library/postgres", "tag": "19", "digest": "sha256:9",
        "download": {"amd64": 9, "arm64": 8}, "before": ["sha256:F"]}}}"#;

fn list() -> &'static tested::Tested {
    let mut text = LIST.to_string();
    for c in ["A", "B", "C", "D", "E", "F", "9"] {
        let digest = c.to_lowercase().repeat(64);
        text = text.replace(&format!("sha256:{c}\""), &format!("sha256:{digest}\""));
    }
    Box::leak(Box::new(serde_json::from_str(&text).unwrap()))
}

fn with_list(f: &Fake) -> Containers<Fake> {
    let mut r = f.runner();
    r.tested = list();
    r
}

fn move_on(f: &Fake) -> Result<(), String> {
    with_list(f).update("a")
}

fn runs(c: char) -> Plan {
    plan(&[("a", app("a", c))])
}

/// `runs`, as a computer that moved on has it: with the list's own tag.
fn moved() -> Plan {
    let mut a = app("a", 'c');
    a["runs"]["web"]["image"] = json!(image('c').replace("app@", "app:3@"));
    plan(&[("a", a)])
}

/// The list this agent ships, carried out: what podman is asked for is the
/// fingerprint, so a tag that moved since changes nothing.
#[test]
fn an_app_is_brought_by_its_fingerprint_and_never_by_its_tag() {
    let shipped = tested::tested().pin("myspeed").expect("a shipped version");
    let mut a = app("a", 'a');
    a["runs"]["web"]["image"] = json!(shipped.reference());
    let p = plan(&[("a", a)]);
    let f = Fake::new();
    run(&f, &p).unwrap();
    let exact = format!("{}@{}", shipped.repository, shipped.digest);
    let tagged = format!("{}:{}", shipped.repository, shipped.tag);
    let pulls = |f: &Fake| {
        let w = f.0.borrow();
        let all = w.did.iter().filter(|c| c.starts_with("pull"));
        all.cloned().collect::<Vec<_>>()
    };
    assert_eq!(pulls(&f), [format!("pull --quiet {exact}")]);
    assert!(!f.0.borrow().did.iter().any(|c| c.contains(&tagged)));
    // Asked again, on a boot or by the home: nothing is brought.
    run(&f, &p).unwrap();
    f.runner().keep().unwrap();
    assert_eq!(pulls(&f).len(), 1);
}

#[test]
fn an_app_says_its_version_and_the_newer_tested_one() {
    let f = Fake::new();
    let newer = |f: &Fake| {
        let now = super::report(&mut with_list(f), None);
        let a = now.apps[0].clone();
        (a.version, a.newer.map(|n| (n.version, n.changes_data)))
    };
    let old = Some("1".to_string());
    run(&f, &runs('a')).unwrap();
    assert_eq!(newer(&f), (old.clone(), Some(("3".into(), true))));
    // What it keeps can be made again: nothing to be said of it.
    let mut a = app("a", 'b');
    a["folders"]["data"]["kind"] = json!("cache");
    run(&f, &plan(&[("a", a)])).unwrap();
    assert_eq!(newer(&f), (old.clone(), Some(("3".into(), false))));
    // The newest already.
    run(&f, &runs('c')).unwrap();
    assert_eq!(newer(&f).1, None);
    // Not in the list: a home's own choice, or proven after this agent was
    // built. Never taken for an old one.
    run(&f, &runs('f')).unwrap();
    assert_eq!(newer(&f), (old, None));
    let ran = f.running();
    let why = move_on(&f).unwrap_err();
    assert_eq!(why, "There is no newer tested version of a.");
    assert!(with_list(&f).update("gone").is_err());
    assert_eq!(f.running(), ran);
}

/// Every part is known, or none moves; two apps with a database of one name
/// have each their own.
#[test]
fn the_parts_of_an_app_move_together() {
    let mut a = app("parts", 'd');
    let of = |name: &str, c: char| json!(format!("{name}@sha256:{}", c.to_string().repeat(64)));
    a["runs"]["web"]["image"] = of("example.org/page:5", 'd');
    a["runs"]["db"] = json!({"environment": {}, "mounts": []});
    a["runs"]["db"]["image"] = of("docker.io/library/postgres:18", 'f');
    let p = plan(&[("parts", a.clone())]);
    let to = list().updated(&p, "parts", "amd64").unwrap();
    let images = |p: &Plan| -> Vec<Value> {
        let runs = p.apps["parts"].runs.values();
        runs.map(|r| json!(r.image)).collect()
    };
    let database = of("docker.io/library/postgres:18", 'f');
    assert_eq!(images(&to), [database, of("example.org/page:6", 'e')]);
    // No build of the page for this one.
    assert!(list().updated(&p, "parts", "arm64").is_err());
    a["runs"]["db"]["image"] = of("docker.io/library/postgres:17", '1');
    let own = plan(&[("parts", a)]);
    assert!(list().updated(&own, "parts", "amd64").is_err());
}

#[test]
fn an_update_that_starts_stays_and_one_that_does_not_goes_back() {
    let f = Fake::new();
    let both = plan(&[("a", app("a", 'a')), ("b", app("b", 'b'))]);
    run(&f, &both).unwrap();
    let (ran, born) = (f.running(), f.born("daedalus-b.web"));
    f.0.borrow_mut().broken.insert(image('c'));
    let why = move_on(&f).unwrap_err();
    let start = "The new version did not start, so the one before runs again: a stops as soon";
    assert!(why.starts_with(start), "{why}");
    assert_eq!(f.running(), ran);
    assert_eq!(f.0.borrow().disk.current, Some(both.clone()));

    // It starts and never answers: the same.
    f.0.borrow_mut().broken.clear();
    f.0.borrow_mut().mute.insert(image('c'));
    assert!(move_on(&f)
        .unwrap_err()
        .starts_with("The new version did not start"));
    assert_eq!(f.running(), ran);

    f.0.borrow_mut().mute.clear();
    move_on(&f).unwrap();
    assert_eq!(f.running()["daedalus-a.web"].0, image('c'));
    // The other app did not notice any of it.
    assert_eq!(f.born("daedalus-b.web"), born);
    f.runner().undo().unwrap();
    assert_eq!(f.0.borrow().disk.current, Some(both));
}

/// The home's plan has the version from before the press for as long as its own
/// catalog does.
#[test]
fn an_order_of_the_home_takes_no_app_back_to_an_older_version() {
    let f = Fake::new();
    let mut put = runs('a');
    let ordered = |f: &Fake, put: &Plan, delete: &[&str]| {
        let going = if put.apps.is_empty() { &["a"][..] } else { &[] };
        with_list(f)
            .carry(&order(put.clone(), going, delete))
            .unwrap();
        f.running().get("daedalus-a.web").map(|a| a.0.clone())
    };
    assert_eq!(ordered(&f, &put, &[]), Some(image('a')));
    move_on(&f).unwrap();
    // It is still told what the home wants of it, on the version it has.
    let runs_on = |put: &mut Plan, value: &str| {
        let web = put.apps.get_mut("a").unwrap().runs.get_mut("web").unwrap();
        web.environment
            .insert("NEW".into(), serde_json::from_value(json!(value)).unwrap());
    };
    runs_on(&mut put, "1");
    assert_eq!(ordered(&f, &put, &[]), Some(image('c')));
    let has = |f: &Fake| f.0.borrow().disk.current.clone().unwrap().apps["a"].clone();
    assert!(has(&f).runs["web"].environment.contains_key("NEW"));
    // Off, with what it kept, and put here again.
    assert_eq!(ordered(&f, &plan(&[]), &[]), None);
    assert_eq!(ordered(&f, &put, &[]), Some(image('c')));
    // A version the list does not know is the home's to say.
    assert_eq!(ordered(&f, &runs('f'), &[]), Some(image('f')));
    // With what it kept gone, there is nothing an older one cannot read.
    assert_eq!(ordered(&f, &plan(&[]), &["a"]), None);
    assert_eq!(ordered(&f, &put, &[]), Some(image('a')));
    // Its owner went back: so it stays.
    move_on(&f).unwrap();
    f.runner().undo().unwrap();
    assert_eq!(ordered(&f, &put, &[]), Some(image('a')));
    ordered(&f, &plan(&[]), &[]);
    assert_eq!(ordered(&f, &put, &[]), Some(image('a')));
}

#[test]
fn a_power_cut_in_an_update_leaves_one_version_or_the_other() {
    let ran = || {
        let f = Fake::new();
        run(&f, &runs('a')).unwrap();
        f
    };
    cut_everywhere(&ran, &|f| move_on(f).unwrap(), &|f, at| {
        let current = f.0.borrow().disk.current.clone().unwrap();
        assert!(current == runs('a') || current == moved(), "{at}");
        holds_only(f, &current, at);
    });
}

#[test]
fn without_the_internet_an_update_touches_nothing() {
    let f = Fake::new();
    run(&f, &runs('a')).unwrap();
    let ran = f.running();
    let gone = Err("Dns Failed".into());
    f.0.borrow_mut().sizes.insert(image('c'), gone);
    let why = move_on(&f).unwrap_err();
    assert_eq!(
        why,
        "a could not be downloaded from example.org: Dns Failed. Nothing was started."
    );
    assert_eq!(f.running(), ran);
    assert!(!f
        .0
        .borrow()
        .did
        .iter()
        .any(|c| *c == format!("pull --quiet {}", image('c'))));
}

#[test]
fn an_app_with_no_build_for_this_processor_says_so_before_any_download() {
    let f = Fake::new();
    f.0.borrow_mut().arm = true;
    let page = |c: char| format!("example.org/page:6@sha256:{}", c.to_string().repeat(64));
    let mut a = app("parts", 'e');
    a["runs"]["web"]["image"] = json!(page('e'));
    let why = with_list(&f).may_add(&plan(&[("parts", a)])).unwrap_err();
    let no = "does not run on this computer: its maker has no build for its processor";
    assert_eq!(why, format!("parts {no} (arm64). Nothing was started."));
    assert!(f.0.borrow().did.is_empty(), "podman was not even asked");
    // One the list does not know: its registry says it, before a pull too.
    let none = Err(checks::NO_BUILD.into());
    f.0.borrow_mut().sizes.insert(image('f'), none);
    let why = run(&f, &runs('f')).unwrap_err();
    assert_eq!(why, format!("a {no} (amd64). Nothing was started."));
    assert!(!pulled(&f));
}
