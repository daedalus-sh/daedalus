//! The real runner on the machine of maps, kept in a file: what a computer's
//! process of a test has for its containers (controller/line/tests/orders.rs).

use super::*;
use crate::node::orders::Runs;
use crate::orders::step;

impl World {
    /// As it is on the disk of a machine whose power goes now.
    pub(super) fn begun(&self) {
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
    pub(super) fn keep(&self) {
        self.write(&serde_json::to_value(self).unwrap());
        step();
    }
    fn write(&self, what: &Value) {
        let file = self.file.as_ref().unwrap();
        write_atomic(file, what.to_string().as_bytes(), Access::Private).unwrap();
    }
}

#[derive(Clone)]
pub(crate) struct Alone {
    dir: PathBuf,
    now: Arc<Mutex<Now>>,
    /// What `say` read, and of when the file was.
    said: Arc<Mutex<(Option<SystemTime>, String)>>,
}

#[derive(Default)]
struct Now {
    asked: u32,
    doing: bool,
    last: Option<(u32, bool, String)>,
}

impl Alone {
    /// The machine starts: nothing runs, until the runner looks.
    pub fn start(dir: &Path) -> Self {
        let this = Self {
            dir: dir.into(),
            now: Arc::default(),
            said: Arc::default(),
        };
        let f = fake(dir);
        f.0.borrow_mut()
            .boxes
            .values_mut()
            .for_each(|b| b.running = false);
        let mut r = f.runner();
        r.recover().unwrap();
        r.keep().unwrap();
        this
    }

    pub fn told(&self, what: &str, with: &str) -> bool {
        let mark = |name: &str| self.dir.join(name);
        match what {
            "apps_on" => std::fs::write(mark("on"), "").unwrap(),
            "apps_off" => {
                std::fs::remove_file(mark("on")).unwrap();
                while self.now.lock_ok().doing {
                    std::thread::sleep(Duration::from_millis(5));
                }
                fake(&self.dir).runner().off().unwrap();
            }
            // What this computer has too little of, or is not.
            "lacks" => std::fs::write(mark("lacks"), with).unwrap(),
            _ => return false,
        }
        true
    }

    /// What runs, how often each was started, and what is kept. Asked all the
    /// time, so its file is read again only once it changed.
    pub fn say(&self) -> String {
        let file = std::fs::metadata(self.dir.join("world.json"));
        let at = file.ok().and_then(|f| f.modified().ok());
        // Two writes can share a moment: a young one is read again.
        let old = |at: SystemTime| at.elapsed().is_ok_and(|e| e > Duration::from_millis(200));
        let mut said = self.said.lock_ok();
        if at.is_none_or(|at| !old(at)) || said.0 != at {
            *said = (at.filter(|at| old(*at)), self.look());
        }
        said.1.clone()
    }

    fn look(&self) -> String {
        let w = world(&self.dir);
        let runs = w.boxes.iter().filter(|(_, b)| b.running).map(|(name, _)| {
            let of = format!("--name={name} ");
            let starts = w.did.iter().filter(|d| d.contains(&of)).count();
            format!("{name}x{starts}")
        });
        let runs: Vec<_> = runs.collect();
        let folders: Vec<_> = w.folders.keys().cloned().collect();
        let secrets: Vec<_> = w.secrets.keys().cloned().collect();
        format!(
            "runs {} folders {} secrets {} made {}",
            runs.join(","),
            folders.join(","),
            secrets.join(","),
            w.minted
        )
    }
}

fn world(dir: &Path) -> World {
    let text = std::fs::read(dir.join("world.json")).ok();
    let mut w: World = text.map_or_else(World::default, |t| serde_json::from_slice(&t).unwrap());
    w.controllers = ["cpu", "memory", "pids"].map(String::from).to_vec();
    w.file = Some(dir.join("world.json"));
    let lacks = std::fs::read_to_string(dir.join("lacks")).unwrap_or_default();
    let mut here = checks::Here::plenty();
    match lacks.as_str() {
        "memory" => here.memory_for_apps = Some(100 << 20),
        "disk" => here.disk = Some(100 << 20),
        "image" => w.foreign.extend(('a'..='f').map(image)),
        _ => {}
    }
    w.here = Some(here);
    w
}

fn fake(dir: &Path) -> Fake {
    Fake(Rc::new(RefCell::new(world(dir))))
}

impl Runs for Alone {
    fn on(&self) -> Option<SystemTime> {
        std::fs::metadata(self.dir.join("on")).ok()?.modified().ok()
    }
    fn free(&self) -> bool {
        self.on().is_some() && !self.now.lock_ok().doing
    }
    fn ask(&self, c: Carry) -> Result<u32, String> {
        let mut now = self.now.lock_ok();
        now.asked += 1;
        now.doing = true;
        let (id, dir, all) = (now.asked, self.dir.clone(), self.now.clone());
        std::thread::spawn(move || {
            let mut r = fake(&dir).runner();
            let plan = r.merged(&c);
            let did = r
                .may_add(&plan)
                .and_then(|()| r.recover().map(|_| ()))
                .and_then(|()| r.carry(&c));
            let mut now = all.lock_ok();
            now.doing = false;
            now.last = Some((id, did.is_ok(), did.err().unwrap_or_default()));
        });
        Ok(id)
    }
    fn answer(&self, id: u32) -> Option<(bool, String)> {
        let last = self.now.lock_ok().last.clone()?;
        (last.0 == id).then_some((last.1, last.2))
    }
    fn doing(&self) -> Option<String> {
        self.now.lock_ok().doing.then(|| "Starting".into())
    }
    fn bare(&self) -> bool {
        let current = world(&self.dir).disk.current;
        self.free() && current.is_none_or(|p| p.apps.is_empty())
    }
    fn put_secret(&self, app: &str, name: &str, lines: &str) -> Result<bool, String> {
        let f = fake(&self.dir);
        let had = f.step(|w| w.secrets.insert(format!("{app}/{name}"), lines.into()));
        Ok(had.is_none())
    }
    fn drop_secret(&self, app: &str, name: &str) {
        fake(&self.dir).step(|w| w.secrets.remove(&format!("{app}/{name}")));
    }
    fn keeps(&self, app: &str) -> bool {
        let made = world(&self.dir).disk.folders;
        made.values().any(|m| m.app == app)
    }
}

/// The plan of one app with a database part, a value a person enters and one
/// the computer makes.
pub(crate) fn notes(id: &str, computer: &str) -> Plan {
    let mut a = app(id, 'a');
    a["secrets"] = json!({
        "key": {"source": "entered", "variable": "KEY"},
        "db": {"source": "generated", "variable": "DB"},
    });
    a["folders"]["db"] = json!({"kind": "state", "owner": id, "user": 70});
    a["runs"]["web"]["secrets"] = json!(["key", "db"]);
    a["runs"]["web"]["dependsOn"] = json!(["db"]);
    a["runs"]["db"] = json!({
        "image": image('b').replace("app@", "app:1@"),
        "environment": {},
        "mounts": [{"folder": "db", "target": "/db"}],
        "secrets": ["db"],
        "limits": {"memoryMb": 200},
        "ready": {"port": 5432},
    });
    let mut p = plan(&[(id, a)]);
    p.machine = computer.into();
    p
}
