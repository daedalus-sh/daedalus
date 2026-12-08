//! Where the client is and how to ask it: the install directory, its
//! lockfile, and a GET on each of the two loopback APIs.
//!
//! **The install.** Riot's launcher records it in the product settings it
//! keeps beside every install (`product_install_full_path` in
//! `league_of_legends.live.product_settings.yaml`, under ProgramData on
//! Windows and /Users/Shared on macOS); the default directory is the
//! fallback when that file says nothing. The client writes
//! `<install>/lockfile` while it runs: `name:pid:port:password:protocol`.
//! A lockfile whose pid is not alive is a client that crashed: no client.
//!
//! **TLS.** Both APIs present certificates under Riot's own root
//! (riotgames.pem, "LoL Game Engineering Certificate Authority", valid to
//! 2043), issued to no name a connection to 127.0.0.1 could match. The
//! root is an X.509 v1 certificate signed with SHA-1, which some TLS stacks
//! refuse as an anchor whatever is pinned. So a connection is tried against
//! that root first, hostname aside; if the handshake fails, it is made
//! without verification — still only to 127.0.0.1, on the port the
//! lockfile named — and the client frame says which (`tls`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use serde_json::Value;

/// One request's budget: loopback answers fast or not at all.
#[cfg(any(windows, target_os = "macos"))]
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);
/// The game's API port, fixed by Riot.
const LIVE_PORT: u16 = 2999;
/// The most of a body read (the link's line is the real bound: mod.rs).
const MAX_READ: u64 = 4 * 1024 * 1024;

/// Why a GET gave no body.
pub enum Miss {
    /// 404 or the like: nothing there now.
    Absent,
    /// It could not be asked, or answered with something that is not JSON.
    Failed(String),
}

const UNKNOWN: u8 = 0;
const PINNED: u8 = 1;
const UNVERIFIED: u8 = 2;

/// A running client, as its lockfile names it.
pub struct Found {
    pub pid: u32,
    pub port: u16,
    pub install: String,
    password: String,
    tls: Arc<Tls>,
}

/// The two ways to connect and which one works, shared by both APIs.
struct Tls {
    mode: AtomicU8,
    pinned: Option<ureq::Agent>,
    unverified: Option<ureq::Agent>,
}

pub struct Lcu {
    base: String,
    auth: String,
    tls: Arc<Tls>,
}

pub struct Live {
    base: String,
    tls: Arc<Tls>,
}

impl Found {
    pub fn alive(&self) -> bool {
        crate::os::pid_alive(self.pid)
    }

    pub fn lcu(&self) -> Lcu {
        Lcu {
            base: format!("https://127.0.0.1:{}", self.port),
            auth: format!("Basic {}", basic(&format!("riot:{}", self.password))),
            tls: self.tls.clone(),
        }
    }

    pub fn live(&self) -> Live {
        Live {
            base: format!("https://127.0.0.1:{LIVE_PORT}"),
            tls: self.tls.clone(),
        }
    }

    pub fn tls_mode(&self) -> &'static str {
        match self.tls.mode.load(Ordering::Relaxed) {
            PINNED => "pinned",
            UNVERIFIED => "unverified",
            _ => "unknown",
        }
    }
}

impl Lcu {
    pub fn get(&self, path: &str) -> Result<Value, Miss> {
        self.tls
            .get(&format!("{}{path}", self.base), Some(&self.auth))
    }
}

impl Live {
    pub fn get(&self, path: &str) -> Result<Value, Miss> {
        self.tls.get(&format!("{}{path}", self.base), None)
    }
}

impl Tls {
    fn new() -> Self {
        Self {
            mode: AtomicU8::new(UNKNOWN),
            pinned: agent(true),
            unverified: agent(false),
        }
    }

    fn get(&self, url: &str, auth: Option<&str>) -> Result<Value, Miss> {
        let mode = self.mode.load(Ordering::Relaxed);
        if mode != UNVERIFIED {
            if let Some(a) = &self.pinned {
                match call(a, url, auth) {
                    Err(Miss::Failed(e)) if e.starts_with("transport") => {
                        if mode == PINNED {
                            return Err(Miss::Failed(e));
                        }
                        // Not yet known to work: try the other way below.
                    }
                    r => {
                        self.mode.store(PINNED, Ordering::Relaxed);
                        return r;
                    }
                }
            }
        }
        let Some(a) = &self.unverified else {
            return Err(Miss::Failed("no TLS connector could be built".into()));
        };
        let r = call(a, url, auth);
        if !matches!(&r, Err(Miss::Failed(e)) if e.starts_with("transport")) && mode != UNVERIFIED {
            tracing::info!("league: Riot's root is refused here; loopback reads go unverified");
            self.mode.store(UNVERIFIED, Ordering::Relaxed);
        }
        r
    }
}

fn call(agent: &ureq::Agent, url: &str, auth: Option<&str>) -> Result<Value, Miss> {
    use std::io::Read;
    let mut req = agent.get(url).set("Accept", "application/json");
    if let Some(a) = auth {
        req = req.set("Authorization", a);
    }
    match req.call() {
        Ok(res) => {
            let mut buf = Vec::new();
            res.into_reader()
                .take(MAX_READ)
                .read_to_end(&mut buf)
                .map_err(|e| Miss::Failed(format!("read: {e}")))?;
            if buf.iter().all(u8::is_ascii_whitespace) {
                return Ok(Value::Null);
            }
            serde_json::from_slice(&buf).map_err(|e| Miss::Failed(format!("not JSON: {e}")))
        }
        Err(ureq::Error::Status(404 | 400 | 405 | 501 | 503, _)) => Err(Miss::Absent),
        Err(ureq::Error::Status(code, _)) => Err(Miss::Failed(format!("HTTP {code}"))),
        Err(ureq::Error::Transport(t)) => Err(Miss::Failed(format!("transport: {t}"))),
    }
}

/// A ureq agent for loopback: against Riot's root when `pinned`, unverified
/// otherwise; never a name check (module doc).
#[cfg(any(windows, target_os = "macos"))]
fn agent(pinned: bool) -> Option<ureq::Agent> {
    let mut b = native_tls::TlsConnector::builder();
    b.danger_accept_invalid_hostnames(true);
    if pinned {
        let root = native_tls::Certificate::from_pem(include_bytes!("riotgames.pem")).ok()?;
        b.add_root_certificate(root);
        b.disable_built_in_roots(true);
    } else {
        b.danger_accept_invalid_certs(true);
    }
    let tls = b.build().ok()?;
    Some(
        ureq::AgentBuilder::new()
            .timeout(TIMEOUT)
            .tls_connector(Arc::new(tls))
            .build(),
    )
}

/// League has no Linux client.
#[cfg(not(any(windows, target_os = "macos")))]
fn agent(_pinned: bool) -> Option<ureq::Agent> {
    None
}

/// The client, if one is running.
pub fn find() -> Option<Found> {
    installs().into_iter().find_map(|dir| at(&dir))
}

fn at(dir: &Path) -> Option<Found> {
    let text = std::fs::read_to_string(dir.join("lockfile")).ok()?;
    let mut parts = text.trim().split(':');
    let (_name, pid, port, password) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let found = Found {
        pid: pid.parse().ok()?,
        port: port.parse().ok()?,
        install: dir.display().to_string(),
        password: password.to_string(),
        tls: Arc::new(Tls::new()),
    };
    found.alive().then_some(found)
}

/// Where League may be installed: what Riot's launcher recorded, then the
/// default.
fn installs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(p) = recorded() {
        out.push(p);
    }
    for d in DEFAULTS {
        let d = PathBuf::from(d);
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

#[cfg(windows)]
const DEFAULTS: &[&str] = &[r"C:\Riot Games\League of Legends"];
#[cfg(target_os = "macos")]
const DEFAULTS: &[&str] = &["/Applications/League of Legends.app/Contents/LoL"];
#[cfg(not(any(windows, target_os = "macos")))]
const DEFAULTS: &[&str] = &[];

#[cfg(any(windows, target_os = "macos"))]
const SETTINGS: &str = "league_of_legends.live/league_of_legends.live.product_settings.yaml";

fn settings_file() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let pd = std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into());
        Some(
            PathBuf::from(pd)
                .join(r"Riot Games\Metadata")
                .join(SETTINGS),
        )
    }
    #[cfg(target_os = "macos")]
    {
        Some(PathBuf::from("/Users/Shared/Riot Games/Metadata").join(SETTINGS))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

fn recorded() -> Option<PathBuf> {
    let text = std::fs::read_to_string(settings_file()?).ok()?;
    install_path(&text).map(|p| {
        let p = PathBuf::from(p);
        // On macOS the record names the .app; the lockfile is inside it.
        if p.extension().is_some_and(|e| e == "app") {
            p.join("Contents/LoL")
        } else {
            p
        }
    })
}

/// `product_install_full_path: "C:/Riot Games/League of Legends"`, the one
/// line of the YAML read.
fn install_path(yaml: &str) -> Option<String> {
    yaml.lines().find_map(|l| {
        let v = l.trim().strip_prefix("product_install_full_path:")?.trim();
        let v = v.trim_matches(|c| c == '"' || c == '\'');
        (!v.is_empty()).then(|| v.to_string())
    })
}

/// RFC 4648 base64, for one header: no crate for twelve lines.
fn basic(s: &str) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let b = s.as_bytes();
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_install_is_read_from_the_launchers_record() {
        let yaml = "product_install_full_path: \"C:/Riot Games/League of Legends\"\nproduct_install_root: \"C:/Riot Games\"\n";
        assert_eq!(
            install_path(yaml).as_deref(),
            Some("C:/Riot Games/League of Legends")
        );
        assert_eq!(install_path("other: 1\n"), None);
    }

    #[test]
    fn basic_auth_is_base64() {
        assert_eq!(basic("riot:abc"), "cmlvdDphYmM=");
        assert_eq!(basic("riot:ab"), "cmlvdDphYg==");
        assert_eq!(basic("riot:a"), "cmlvdDph");
    }

    #[test]
    fn a_lockfile_of_a_dead_client_is_no_client() {
        let dir = std::env::temp_dir().join(format!("league-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lockfile"), "LeagueClient:4000000:54321:pw:https").unwrap();
        assert!(at(&dir).is_none());
        std::fs::write(
            dir.join("lockfile"),
            format!("LeagueClient:{}:54321:pw:https", std::process::id()),
        )
        .unwrap();
        let f = at(&dir).unwrap();
        assert_eq!(f.port, 54321);
        assert!(f.lcu().auth.starts_with("Basic "));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
