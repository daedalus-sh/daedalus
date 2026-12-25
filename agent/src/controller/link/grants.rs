//! One enrollment per TLS connection. Check the proved full key under the
//! independent authority at admission, for every message and while idle.
//! A legacy machine may keep exactly the right recorded when enrollment began. No error
//! in the signed path can select the legacy path.
//!
//! A machine's key nothing was ever decided about waits (`Binding::Waiting`):
//! its connection has no right at all, and ends as soon as the key is
//! decided. Waiting is the store's answer (`unknown_machine`), never what a
//! failure falls back to.
use crate::identity::{node_id_of, Identity};
use crate::service::faults;
use anyhow::Result;
use daedalus_store::{ownership::machines::Image, Store};
use serde_json::Value;
use {
    super::device::{device_facts, same_device},
    crate::controller::{authority::Authority, enrollment::host::Host},
    anyhow::{ensure, Context},
    daedalus_core::invitation::Purpose,
    serde_json::json,
    std::{env::var_os, path::PathBuf},
};

#[cfg(all(feature = "testing", not(debug_assertions)))]
compile_error!("`testing` lets machines link without an authority: never in a release build");

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Binding {
    /// The link's own tests, which run without an authority.
    #[cfg(any(test, feature = "testing"))]
    Unmigrated,
    /// Nothing decided: shown to the owner, and nothing else.
    Waiting,
    Preserved,
    Enrolled([u8; 32]),
    Device {
        key: [u8; 32],
        exchange: [u8; 32],
    },
}

impl Binding {
    pub(super) fn device(self) -> bool {
        matches!(self, Self::Device { .. })
    }
    pub(super) fn waits(self) -> bool {
        self == Self::Waiting
    }
}

#[cfg_attr(not(any(test, feature = "testing")), derive(Default))]
pub(super) struct Guard {
    pub(super) host: Option<HostConfig>,
    /// The link's own tests run without an authority; `new` never does.
    #[cfg(any(test, feature = "testing"))]
    open: bool,
}

#[cfg(any(test, feature = "testing"))]
impl Default for Guard {
    fn default() -> Self {
        Self {
            host: None,
            #[cfg(any(test, feature = "testing"))]
            open: true,
        }
    }
}

pub(super) struct HostConfig {
    pub(super) authority: PathBuf,
    pub(super) witness: PathBuf,
    pub(super) file: PathBuf,
    /// Any key this home had since the record: the words lead there.
    pub(super) identity: Identity,
}

impl HostConfig {
    fn configured(identity: Identity) -> Result<Self> {
        let path = |name: &str| {
            var_os(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .context("missing enrollment path")
        };
        Ok(Self {
            identity,
            authority: path("DAEDALUS_ENROLLMENT_AUTHORITY")?,
            witness: path("DAEDALUS_ENROLLMENT_WITNESS")?,
            file: path("DAEDALUS_CONTROLLER_STORE")?,
        })
    }
    pub(super) fn session<'a>(&'a self, store: &'a mut Store) -> Host<'a> {
        Host {
            authority: &self.authority,
            witness: &self.witness,
            identity: &self.identity,
            store,
        }
    }
    fn binding(&self, key: &[u8; 32], opening: Option<Purpose>) -> Result<(Binding, bool)> {
        let mut store = Store::enrollment_reader(&self.file)?;
        self.session(&mut store).inspect(|c, now| {
            if c.store.preserved_link(c.epoch, &node_id_of(key), key)? {
                if let Some(purpose) = opening {
                    let row = c
                        .store
                        .machine(&node_id_of(key))?
                        .context("missing preserved machine")?;
                    let os = row
                        .get("os")
                        .and_then(|v| v.as_str())
                        .context("missing preserved OS")?;
                    ensure!(
                        (purpose == Purpose::Device) == matches!(os, "ios" | "ipados"),
                        "wrong preserved purpose"
                    );
                }
                return Ok((Binding::Preserved, false));
            }
            if opening == Some(Purpose::Device) {
                let link = c.open_link(*key, Purpose::Device, now)?;
                return Ok((
                    Binding::Device {
                        key: *key,
                        exchange: link.exchange(),
                    },
                    false,
                ));
            }
            if opening.is_some() && c.store.unknown_machine(c.epoch, &node_id_of(key), key)? {
                return Ok((Binding::Waiting, false));
            }
            let link = c.open_link(*key, Purpose::Machine, now)?;
            let row = c.store.machine(&node_id_of(key))?;
            if let Some(row) = &row {
                ensure!(
                    row.get("state").and_then(|v| v.as_str()) == Some("approved")
                        && row
                            .get("public_key")
                            .and_then(|v| v.as_str())
                            .is_some_and(|s| s.eq_ignore_ascii_case(&hex::encode(key))),
                    "machine approval unavailable"
                );
            } else {
                ensure!(opening.is_some(), "waiting for first machine hello");
            }
            Ok((Binding::Enrolled(link.exchange()), row.is_none()))
        })
    }
    fn waits(&self, key: &[u8; 32]) -> Result<bool> {
        let mut store = Store::enrollment_reader(&self.file)?;
        self.session(&mut store)
            .inspect(|c, _| c.store.unknown_machine(c.epoch, &node_id_of(key), key))
    }
    pub(super) fn write(
        &self,
        store: &mut Store,
        run: i64,
        rows: &[(String, Option<Image>)],
    ) -> Result<()> {
        let a = Authority::load(&self.authority, &self.identity)?;
        store.write_enrolled_machines(&self.witness, a.epoch(), run, rows)
    }
}

impl HostConfig {
    /// One decision about a machine, in the store that is there: never one
    /// made for it.
    fn decide(
        &self,
        write: impl FnOnce(
            &mut Store,
            &daedalus_store::ownership::enrollment::grants::Authority,
        ) -> Result<()>,
    ) -> Result<()> {
        let a = Authority::load(&self.authority, &self.identity)?;
        let scope = daedalus_store::ownership::enrollment::grants::Authority {
            epoch: a.epoch(),
            site: &a.site,
            controller: a.controller,
        };
        ensure!(
            self.file.symlink_metadata()?.is_file(),
            "missing machine store"
        );
        write(&mut Store::open(&self.file)?, &scope)
    }
}

fn facts<'a>(
    exchange: [u8; 32],
    key: &[u8; 32],
    hello: &'a crate::link::wire::Hello,
) -> daedalus_store::ownership::machines::join::Hello<'a> {
    daedalus_store::ownership::machines::join::Hello {
        exchange,
        key: *key,
        id: &hello.node_id,
        hostname: &hello.hostname,
        os: &hello.os,
        arch: &hello.arch,
        version: &hello.agent_version,
        mac: hello.mac.as_deref(),
        lan_ip: hello.lan_ip.as_deref(),
    }
}

fn rfc3339(at: i64) -> Result<String> {
    Ok(chrono::DateTime::from_timestamp(at, 0)
        .context("a time out of range")?
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

fn phone_row(p: &daedalus_store::ownership::enrollment::grants::facts::Phone) -> Result<Value> {
    let facts: Value = serde_json::from_str(&p.facts)?;
    Ok(json!({
        "id": node_id_of(&p.subject),
        "public_key": hex::encode(p.subject),
        "state": "approved",
        "paired": true,
        "hostname": p.name,
        "os": facts["os"],
        "arch": facts["arch"],
        "agent_version": facts["agent_version"],
        "mac": null,
        "lan_ip": facts["lan_ip"],
        "first_seen_at": rfc3339(p.started)?,
        "last_seen_at": rfc3339(p.seen.unwrap_or(p.activated))?,
        "approved_at": rfc3339(p.activated)?,
        "approved_by": null,
        "revoked_at": null,
        "policy": {},
        "policy_changed_by": null,
        "policy_changed_at": null,
        "device": facts["device"],
    }))
}

fn configured() -> bool {
    [
        "DAEDALUS_ENROLLMENT_AUTHORITY",
        "DAEDALUS_ENROLLMENT_WITNESS",
    ]
    .iter()
    .any(|n| var_os(n).is_some())
}

impl Guard {
    pub(super) fn new(identity: Identity) -> Result<Self> {
        if configured() {
            let host = HostConfig::configured(identity)?;
            let a = Authority::load(&host.authority, &host.identity)?;
            Store::enrollment_reader(&host.file)?.with_current_sessions(
                &host.witness,
                a.epoch(),
                |_| Ok(()),
            )?;
            return Ok(Self {
                host: Some(host),
                #[cfg(any(test, feature = "testing"))]
                open: false,
            });
        }
        if let Some(file) = var_os("DAEDALUS_CONTROLLER_STORE").map(PathBuf::from) {
            if file.try_exists()? {
                ensure!(
                    !Store::enrollment_reader(&file)?.has_enrollment_witness()?,
                    "missing machine authority"
                );
            }
        }
        Ok(Self::none())
    }
    fn none() -> Self {
        Self {
            host: None,
            #[cfg(any(test, feature = "testing"))]
            open: false,
        }
    }
    /// The answer where the host names no enrollment authority: nobody links.
    fn unguarded(&self) -> Result<Binding> {
        #[cfg(any(test, feature = "testing"))]
        if self.open {
            return Ok(Binding::Unmigrated);
        }
        anyhow::bail!("no enrollment authority on this host")
    }
    /// The link's own tests: the app's set decides alone.
    #[cfg(any(test, feature = "testing"))]
    pub(super) fn open(&self) -> bool {
        self.host.is_none() && self.open
    }
    pub(super) fn enabled(&self) -> bool {
        self.host.is_some()
    }
    /// Who belongs now, for the list the home signs (controller/who.rs).
    /// Without an authority nobody does.
    pub(super) fn belonging(
        &self,
    ) -> Result<Vec<daedalus_store::ownership::enrollment::grants::belonging::Belongs>> {
        let Some(h) = &self.host else {
            return Ok(vec![]);
        };
        patient(|| {
            let mut db = Store::enrollment_reader(&h.file)?;
            h.session(&mut db).inspect(|c, now| {
                let a = c.authority();
                c.store.belonging(&a, now)
            })
        })
    }
    pub(super) fn binding(&self, key: &[u8; 32]) -> Result<Binding> {
        if let Some(h) = &self.host {
            return h.binding(key, None).map(|v| v.0);
        }
        self.unguarded()
    }

    /// Whether this is the key of a phone of the home.
    pub(super) fn phone(&self, key: &[u8; 32]) -> bool {
        #[cfg(any(test, feature = "testing"))]
        if self.host.is_none() {
            return false;
        }
        let Some(h) = &self.host else { return false };
        let found = patient(|| h.binding(key, Some(Purpose::Device)));
        matches!(found, Ok((Binding::Device { .. } | Binding::Preserved, _)))
    }

    // The greeting comes from the TLS client that proved this exact key.
    // Ordinary grant checks, including queued commands, cannot create a row.
    pub(super) fn opening(
        &self,
        key: &[u8; 32],
        hello: &crate::link::wire::Hello,
    ) -> Result<(Binding, bool)> {
        if let Some(h) = &self.host {
            use crate::link::wire::NodeKind;
            let light = hello.kind == Some(NodeKind::Light);
            ensure!(
                hello.node_id == node_id_of(key)
                    && light == matches!(hello.os.as_str(), "ios" | "ipados"),
                "wrong link greeting"
            );
            let (binding, missing) = h.binding(
                key,
                Some(if light {
                    Purpose::Device
                } else {
                    Purpose::Machine
                }),
            )?;
            if matches!(binding, Binding::Enrolled(_) | Binding::Waiting) {
                ensure!(
                    matches!(hello.kind, None | Some(NodeKind::Agent))
                        && matches!(hello.os.as_str(), "macos" | "windows" | "linux"),
                    "wrong machine hello"
                );
            }
            if let (Binding::Enrolled(exchange), true) = (binding, missing) {
                h.decide(|store, scope| {
                    store.join_machine(&h.witness, scope, facts(exchange, key, hello))
                })?;
            }
            return Ok((binding, missing));
        }
        Ok((self.unguarded()?, false))
    }

    /// The owner behind `session` approved the waiting `key`; the machine's
    /// facts are the ones it said in its own hello. The store checks the
    /// session, the key and that nothing was decided meanwhile.
    pub(super) fn approve(
        &self,
        key: &[u8; 32],
        hello: &crate::link::wire::Hello,
        session: &[u8; 32],
    ) -> Result<()> {
        let h = self.host.as_ref().context("no machine authority")?;
        let mut exchange = [0; 32];
        rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut exchange);
        let now = i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs(),
        )?;
        h.decide(|store, scope| {
            store.approve_machine(
                &h.witness,
                scope,
                session,
                facts(exchange, key, hello),
                now,
                daedalus_people::TIMING,
            )
        })
    }

    /// Whether an owner may let `key` in ahead of its first line: true while
    /// nothing was decided about it, false when it is already in.
    pub(super) fn may_expect(&self, key: &[u8; 32]) -> Result<bool> {
        let h = self.host.as_ref().context("no machine authority")?;
        if patient(|| h.waits(key))? {
            return Ok(true);
        }
        patient(|| h.binding(key, None))
            .map(|_| false)
            .context("this computer was removed: forget it first, then join it again")
    }

    /// The six digits for a waiting connection of `key`, and the nonce they
    /// come from: drawn now, so after the key was proved. `served` is the
    /// home's key that connection saw.
    pub(super) fn pairing(&self, key: &[u8; 32], served: &[u8; 32]) -> Option<(String, String)> {
        if self.host.is_some() {
            let mut nonce = [0; 32];
            rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut nonce);
            let code = daedalus_core::pairing_code::pairing_code(served, key, &nonce);
            return Some((hex::encode(nonce), code));
        }
        None
    }

    pub(super) fn device_report<T>(
        &self,
        key: &[u8; 32],
        exchange: &[u8; 32],
        record: impl FnOnce() -> T,
    ) -> Result<T> {
        let h = self.host.as_ref().context("no device authority")?;
        let mut record = Some(record);
        patient(|| {
            let mut db = Store::enrollment_reader(&h.file)?;
            h.session(&mut db).inspect(|c, now| {
                let link = c.open_link(*key, Purpose::Device, now)?;
                ensure!(link.exchange() == *exchange, "obsolete device enrollment");
                Ok(record.take().context("recorded already")?())
            })
        })
    }

    /// What the phone behind this exact grant last said, kept for its page,
    /// and when it was heard. `detail` is the registry's (`NodeDetail`).
    pub(super) fn keep_phone(&self, exchange: &[u8; 32], detail: &Value) -> Result<()> {
        let h = self.host.as_ref().context("no device authority")?;
        patient(|| {
            ensure!(h.file.symlink_metadata()?.is_file(), "missing device store");
            let mut db = Store::open(&h.file)?;
            h.session(&mut db).inspect(|c, now| {
                let prior = match c.store.phone_facts(exchange)? {
                    Some(text) => serde_json::from_str(&text)?,
                    None => Value::Null,
                };
                let kept = prior.get("device");
                if let Some(device) = device_facts(detail, kept, &rfc3339(now)?) {
                    let facts = json!({
                        "os": detail["os"],
                        "arch": detail["arch"],
                        "agent_version": detail["agent_version"],
                        "lan_ip": detail["lan_ip"],
                        "device": kept.filter(|_| same_device(&device, kept)).unwrap_or(&device),
                    });
                    if facts != prior {
                        let a = c.authority();
                        c.store
                            .keep_phone_facts(&a, exchange, &facts.to_string(), now)?;
                    }
                }
                c.store.touch_device(exchange, now)
            })
        })
    }

    /// Every phone paired with a code that has reported, as a row of the
    /// machines table reads, so one page draws both. It is no row of that
    /// table: nothing that decides or sends anything for a machine sees it.
    pub(super) fn phones(&self) -> Result<Vec<Value>> {
        if let Some(h) = &self.host {
            return patient(|| {
                let mut db = Store::enrollment_reader(&h.file)?;
                let phones = h.session(&mut db).inspect(|c, now| {
                    let a = c.authority();
                    c.store.reported_phones(&a, now)
                })?;
                phones.iter().map(phone_row).collect()
            });
        }
        Ok(vec![])
    }

    /// The tunnel an approved machine asks for over its link, for the
    /// enrollment it was admitted under. A machine kept from before the
    /// grants has none to hang a tunnel on.
    pub(super) fn tunnel(
        &self,
        key: &[u8; 32],
        binding: Binding,
        peer: &str,
    ) -> Result<daedalus_core::wireguard::Remote> {
        let h = self.host.as_ref().context("no machine authority")?;
        let Binding::Enrolled(exchange) = binding else {
            anyhow::bail!("not an enrolled machine");
        };
        let provider = crate::controller::vpn::Provider::configured()?
            .context("the VPN is off on this box")?;
        ensure!(
            h.file.symlink_metadata()?.is_file(),
            "missing machine store"
        );
        let mut db = Store::open(&h.file)?;
        h.session(&mut db)
            .machine_tunnel(key, &exchange, peer, &provider)
    }

    pub(super) fn leave_device(&self, key: &[u8; 32], exchange: &[u8; 32]) -> Result<()> {
        let h = self.host.as_ref().context("no device authority")?;
        ensure!(h.file.symlink_metadata()?.is_file(), "missing device store");
        let mut db = Store::open(&h.file)?;
        h.session(&mut db).leave_device(key, exchange)
    }

    pub(super) fn current(&self, key: &[u8; 32], binding: Binding) -> bool {
        #[cfg(any(test, feature = "testing"))]
        if binding == Binding::Unmigrated {
            return true;
        }
        let checked = match binding {
            Binding::Device {
                key: peer,
                exchange,
            } => {
                if *key != peer {
                    return false;
                }
                self.device_report(key, &exchange, || binding)
            }
            Binding::Waiting => {
                let host = || self.host.as_ref().context("no machine authority");
                match patient(|| host()?.waits(key)) {
                    Ok(true) => return true,
                    // Decided meanwhile, either way: the link ends, and the
                    // machine's next one is under what was decided.
                    Ok(false) => return false,
                    Err(e) => Err(e),
                }
            }
            _ => patient(|| self.binding(key)),
        };
        match checked {
            Ok(b) => b == binding,
            Err(e) => {
                if daedalus_store::from_store(&e) {
                    faults::store_error("link");
                }
                tracing::warn!(node = %node_id_of(key), error = %format!("{e:#}"), "link: the enrollment does not hold");
                false
            }
        }
    }
}

/// Asks again for up to 8 s while the answer is only that something else
/// holds the store: a provisioning writer in its bounded provider call (the
/// witness lock), or another connection's commit (SQLite). Never send or
/// process a message on a cached decision meanwhile; every ask re-checks the
/// original exchange. Any other answer, a revocation first, is given at once.
fn patient<T>(mut ask: impl FnMut() -> Result<T>) -> Result<T> {
    let start = std::time::Instant::now();
    loop {
        match ask() {
            Err(e)
                if (matches!(
                    e.downcast_ref::<std::fs::TryLockError>(),
                    Some(std::fs::TryLockError::WouldBlock)
                ) || daedalus_store::busy(&e))
                    && start.elapsed() < std::time::Duration::from_secs(8) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            answer => return answer,
        }
    }
}

/// Every machine write goes through here. The store rejects an unguarded one
/// where enrollment is witnessed.
pub(crate) fn write_machines(
    store: &mut Store,
    run: i64,
    rows: &[(String, Option<Image>)],
) -> Result<()> {
    if configured() {
        let id =
            crate::identity::load_at(&crate::core::paths::data_dir().join(crate::identity::FILE))?;
        return HostConfig::configured(id)?.write(store, run, rows);
    }
    store.write_machines(run, rows)
}
