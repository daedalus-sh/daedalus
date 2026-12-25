//! The image updater: host/image-update.sh (with image-lock.sh) and the
//! app's host/update-flow.ts, as one machine.
//!
//! ```text
//! validate ─▶ resolve (per member) ─▶ pull (per changed move) ─▶ lock ─▶ read lock ─▶ publish
//!    │            │ nothing changed: done/no-change                                    │
//!    ▼            ▼                                                                    ▼
//!  failed      failed                                   commit ─(nothing staged)▶ done/no-change
//!                                                          │
//!   build ─fail▶ revert ─▶ failed/building                 ▼
//!     │                                                  build
//!   reboot check ─reboot▶ revert ─▶ done/reboot-required
//!     │
//!   health baseline ─▶ switch ─fail▶ switch (20 s) ─fail▶ revert ─▶ switch back ─▶ failed/switching
//!                        │
//!                     verify images ─bad▶ revert ─▶ switch back ─▶ failed/verifying
//!                        │
//!                     await health (if a baseline) ─pending▶ revert ─▶ switch back ─▶ failed/verifying
//!                        │
//!                      push (failure logged) ─▶ done/complete
//! ```
use crate::policy::{self, Pin, Pins, Site};
use crate::{asked_by, Done, Effect, Machine, Next, Outcome, Phase, Reply};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const LOCK_PATH: &str = "site/images.lock.json";
/// How long verify waits for the baseline to be healthy again.
pub const HEALTH_WAIT: u32 = 300;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub container: String,
    /// Absent: re-resolve the tag the pin is on (a channel pin's update).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_tag: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub targets: Vec<Target>,
    pub actor: String,
}

/// One container this run moves, lockstep members included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Move {
    pub container: String,
    pub repo: String,
    pub from_tag: String,
    pub from_digest: String,
    pub to_tag: String,
    pub to_digest: String,
    pub changed: bool,
}

/// The lock file as read: its bytes, and whether git calls it tracked and
/// clean in both the work tree and the index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockFile {
    pub text: String,
    pub clean: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ScrapeTarget {
    pub instance: String,
    pub job: String,
}

/// What was healthy before the switch: scrape targets up, and probes with
/// their success count so far.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Baseline {
    pub targets: Vec<ScrapeTarget>,
    pub probes: BTreeMap<String, u64>,
}

/// What verify asks of one moved pin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Check {
    /// The container runs this digest (or its image is also named by it).
    Digest { container: String, digest: String },
    /// Each container's image carries `label = digest`; with no containers,
    /// some local image does.
    Local {
        pin: String,
        label: String,
        containers: Vec<String>,
        digest: String,
    },
}

// ── before a run exists (host/update-flow.ts) ─────────────────────────────

/// `runImageUpdate`'s structural check, asked before the busy check.
pub fn check(targets: &[Target]) -> Result<(), String> {
    if targets.is_empty() || targets.iter().any(|t| t.container.is_empty()) {
        return Err("no container named".into());
    }
    let names: Vec<&str> = targets.iter().map(|t| t.container.as_str()).collect();
    if let Some((_, dupe)) = names
        .iter()
        .enumerate()
        .find(|(i, n)| names.iter().position(|m| m == *n) != Some(*i))
    {
        return Err(format!("{dupe} is in this request twice"));
    }
    Ok(())
}

/// `untypedCeremony`: the refusal for the first target whose ceremony was
/// not typed, asked once the gate is open.
pub fn ceremony(targets: &[Target], confirm: &[String], pins: &Pins) -> Result<(), String> {
    for t in targets {
        let Some(pin) = pins.get(&t.container) else {
            continue;
        };
        let Some(c) = policy::ceremony_for(
            &pin.tag,
            pin.ceremony.as_deref(),
            pin.major_ceremony.as_deref(),
            t.to_tag.as_deref(),
        ) else {
            continue;
        };
        if !confirm
            .iter()
            .any(|typed| policy::ceremony_armed(&t.container, Some(&c), Some(typed)))
        {
            return Err(policy::ceremony_refusal(&t.container, &c));
        }
    }
    Ok(())
}

// ── the run ───────────────────────────────────────────────────────────────

/// A member to resolve: who, from where, to which tag.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Member {
    container: String,
    repo: String,
    from_tag: String,
    from_digest: String,
    to_tag: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Resolve(usize),
    Pull(usize),
    Lock,
    ReadLock,
    Publish { before: String, after: String },
    Commit,
    Build,
    Reboot,
    Baseline,
    Switch(u8),
    Verify,
    Health,
    Push,
    Revert { switch_back: bool, then: Outcome },
    SwitchBack(Outcome),
    End(Outcome),
}

#[derive(Clone, Debug)]
pub struct ImageUpdate {
    request: Request,
    pins: Pins,
    site: Site,
    /// The expansion, in the order the verb walks it, cut at its first refusal.
    members: Vec<Result<Member, String>>,
    moves: Vec<Move>,
    commit: Option<String>,
    baseline: Option<Baseline>,
    stage: Stage,
}

impl ImageUpdate {
    pub fn new(request: Request, pins: Pins, site: Site) -> Self {
        let mut run = ImageUpdate {
            members: Vec::new(),
            moves: Vec::new(),
            commit: None,
            baseline: None,
            stage: Stage::Resolve(0),
            request,
            pins,
            site,
        };
        match run.validate() {
            Err(e) => run.stage = Stage::End(Outcome::failed(Phase::Validating, e)),
            Ok(()) => run.members = run.expand(),
        }
        run
    }

    pub fn moves(&self) -> &[Move] {
        &self.moves
    }
    pub fn commit(&self) -> Option<&str> {
        self.commit.as_deref()
    }
    /// The containers the request named (the status's `targets`).
    pub fn targets(&self) -> Vec<&str> {
        self.request
            .targets
            .iter()
            .map(|t| t.container.as_str())
            .collect()
    }

    /// The whole request, before anything is pulled, edited or committed.
    fn validate(&self) -> Result<(), String> {
        if self.site.engine_override {
            return Err(policy::OVERRIDE.into());
        }
        let targets = &self.request.targets;
        if targets.is_empty() {
            return Err("no container named in the request".into());
        }
        let mut seen = BTreeMap::<&str, usize>::new();
        for t in targets {
            *seen.entry(&t.container).or_default() += 1;
        }
        let dupes: Vec<&str> = seen
            .iter()
            .filter(|(_, n)| **n > 1)
            .map(|(c, _)| *c)
            .collect();
        if !dupes.is_empty() {
            return Err(format!(
                "named more than once in one request: {}",
                dupes.join(", ")
            ));
        }
        for t in targets {
            let c = &t.container;
            if c.is_empty() {
                return Err("a target in this request names no container".into());
            }
            let Some(pin) = self.pins.get(c) else {
                return Err(format!(
                    "'{c}' has no digest-pinned image in this configuration"
                ));
            };
            if !pin.updatable {
                let at = &pin.pinned_in.path;
                return Err(if !pin.local {
                    format!("'{c}' is declared not updatable from daedalus (fleet.imageUpdates)")
                } else if pin.pinned_in.repo == "engine" {
                    format!("'{c}' is pinned in the engine ({at}): bump it with an engine commit, then Engine › Update")
                } else if pin.digest.is_empty() {
                    format!("'{c}' is not an image pin: bump it by hand in {at}")
                } else {
                    format!("'{c}' is not updatable from daedalus (fleet.imageUpdates, or its image is not built by mkLocalImage) — bump it by hand in {at}")
                });
            }
            let tag = target_tag(t, pin);
            if !policy::well_formed_tag(tag) {
                return Err(format!("'{tag}' is not a well-formed image tag"));
            }
        }
        Ok(())
    }

    /// Each target to itself and its lockstep. A member follows by its own
    /// tag with the primary's old tag replaced by the new one.
    fn expand(&self) -> Vec<Result<Member, String>> {
        let mut out = Vec::new();
        let mut covered: Vec<(String, String)> = Vec::new();
        for t in &self.request.targets {
            let c = &t.container;
            let pin = &self.pins[c];
            let from_tag = &pin.tag;
            let to_tag = target_tag(t, pin);
            for m in std::iter::once(c).chain(pin.lockstep.iter()) {
                if let Some((_, owner)) = covered.iter().find(|(member, _)| member == m) {
                    out.push(Err(format!("'{m}' is already moving in this request as part of '{owner}' — remove it and update '{owner}' alone")));
                    return out;
                }
                covered.push((m.clone(), c.clone()));
                let Some(mpin) = self.pins.get(m) else {
                    out.push(Err(format!("lockstep member '{m}' has no digest pin")));
                    return out;
                };
                if !(mpin.updatable
                    && mpin.pinned_in.repo == "config"
                    && mpin.pinned_in.path == LOCK_PATH)
                {
                    out.push(Err(format!("'{m}' is not an updatable site image pin")));
                    return out;
                }
                let m_tag = &mpin.tag;
                let new_tag = if m == c {
                    to_tag.to_string()
                } else if to_tag == from_tag {
                    m_tag.clone()
                } else if from_tag.is_empty() {
                    // bash `${x//""/y}` replaces nothing.
                    m_tag.clone()
                } else if m_tag.contains(from_tag.as_str()) {
                    m_tag.replace(from_tag.as_str(), to_tag)
                } else {
                    out.push(Err(format!("cannot derive a tag for '{m}': its tag '{m_tag}' does not contain '{from_tag}'")));
                    return out;
                };
                out.push(Ok(Member {
                    container: m.clone(),
                    repo: mpin.repo.clone(),
                    from_tag: m_tag.clone(),
                    from_digest: mpin.digest.clone(),
                    to_tag: new_tag,
                }));
            }
        }
        out
    }

    fn changed(&self) -> impl Iterator<Item = &Move> {
        self.moves.iter().filter(|m| m.changed)
    }

    /// The containers this run restarts on a new image, sorted and unique.
    pub fn moved_containers(&self) -> Vec<String> {
        let mut cs: Vec<String> = self
            .changed()
            .flat_map(|m| match self.pins.get(&m.container) {
                Some(p) if p.local => p.containers.clone(),
                _ => vec![m.container.clone()],
            })
            .collect();
        cs.sort();
        cs.dedup();
        cs
    }

    fn checks(&self) -> Vec<Check> {
        self.changed()
            .map(|m| match self.pins.get(&m.container) {
                Some(p) if p.local => Check::Local {
                    pin: m.container.clone(),
                    label: p.label.clone(),
                    containers: p.containers.clone(),
                    digest: m.to_digest.clone(),
                },
                _ => Check::Digest {
                    container: m.container.clone(),
                    digest: m.to_digest.clone(),
                },
            })
            .collect()
    }

    /// The commit message, paragraph by paragraph, as the verb's jq writes it.
    pub fn message(&self) -> Vec<String> {
        commit_message(&self.moves, &self.request.actor)
    }

    fn after_switch_failure(&mut self, then: Outcome) {
        self.stage = Stage::Revert {
            switch_back: true,
            then,
        };
    }
}

fn target_tag<'a>(t: &'a Target, pin: &'a Pin) -> &'a str {
    match t.to_tag.as_deref() {
        Some(tag) if !tag.is_empty() => tag,
        _ => &pin.tag,
    }
}

/// `printf '%s' "$out" | tail -n 1 | cut -c1-200`.
fn last_line(out: &str) -> &str {
    let out = out.trim_end_matches('\n');
    let line = out.rsplit('\n').next().unwrap_or("");
    let mut end = line.len().min(200);
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    &line[..end]
}

/// The verb's `SUMMARY` and `BODY` jq, and its attribution line.
pub fn commit_message(moves: &[Move], actor: &str) -> Vec<String> {
    let short = |d: &str| d.chars().skip(7).take(8).collect::<String>();
    let summary = moves
        .iter()
        .filter(|m| m.changed)
        .map(|m| {
            if m.from_tag == m.to_tag {
                format!(
                    "{}: {} re-pinned ({} → {})",
                    m.container,
                    m.to_tag,
                    short(&m.from_digest),
                    short(&m.to_digest)
                )
            } else {
                format!("{}: {} → {}", m.container, m.from_tag, m.to_tag)
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let body = moves
        .iter()
        .filter(|m| m.changed)
        .map(|m| {
            format!(
                "{}\n  {}:{}@{}\n  → {}:{}@{}",
                m.container, m.repo, m.from_tag, m.from_digest, m.repo, m.to_tag, m.to_digest
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    vec![
        format!("images: {summary}"),
        body,
        format!("Applied from daedalus by {}.", asked_by(actor)),
    ]
}

/// image-lock.sh's first jq: the changed moves, keyed by the lock entry they
/// write, one per entry. `Err` for a pin the site lock does not hold, or two
/// moves of one shared pin that disagree.
pub fn lock_moves(moves: &[Move], pins: &Pins) -> Result<Vec<Move>, String> {
    let mut keyed: Vec<Move> = Vec::new();
    for m in moves.iter().filter(|m| m.changed) {
        let source = pins
            .get(&m.container)
            .map(|p| &p.pinned_in)
            .ok_or_else(|| format!("unmanaged image pin: {}", m.container))?;
        if source.repo != "config" || source.path != LOCK_PATH {
            return Err(format!("unmanaged image pin: {}", m.container));
        }
        let mut m = m.clone();
        if let Some(id) = &source.pin_id {
            m.container = id.clone();
        }
        keyed.push(m);
    }
    keyed.sort_by(|a, b| a.container.cmp(&b.container));
    let mut out: Vec<Move> = Vec::new();
    for m in keyed {
        match out.last() {
            Some(prev) if prev.container == m.container => {
                let same = |x: &Move| {
                    (
                        x.repo.clone(),
                        x.from_tag.clone(),
                        x.from_digest.clone(),
                        x.to_tag.clone(),
                        x.to_digest.clone(),
                    )
                };
                if same(prev) != same(&m) {
                    return Err(format!("conflicting moves for {}", m.container));
                }
            }
            _ => out.push(m),
        }
    }
    Ok(out)
}

/// image-lock.sh's second jq and the header it writes: the lock with the
/// moves applied, byte for byte as published (jq -S, then the first line
/// replaced), or `Err` for an invalid lock or a stale pin.
pub fn apply_moves(before: &str, locked: &[Move]) -> Result<String, String> {
    let doc: Value = serde_json::from_str(before).map_err(|e| e.to_string())?;
    let obj = doc.as_object().ok_or("invalid image lock")?;
    let mut keys: Vec<&String> = obj.keys().collect();
    keys.sort();
    if obj.get("managedBy") != Some(&Value::String("daedalus".into()))
        || obj.get("version").and_then(Value::as_f64) != Some(1.0)
        || keys != ["images", "managedBy", "version"]
    {
        return Err("invalid image lock".into());
    }
    let mut images = obj.get("images").cloned().unwrap_or(Value::Null);
    for m in locked {
        let want =
            serde_json::json!({"repository": m.repo, "tag": m.from_tag, "digest": m.from_digest});
        let current = images.get(&m.container).cloned().unwrap_or(Value::Null);
        if current != want {
            return Err(format!("stale image pin: {}", m.container));
        }
        if !(policy::well_formed_digest(&m.to_digest) && policy::well_formed_tag(&m.to_tag)) {
            return Err(format!("invalid image pin: {}", m.container));
        }
        let entry = images
            .get_mut(&m.container)
            .and_then(Value::as_object_mut)
            .ok_or("invalid image lock")?;
        entry.insert("tag".into(), Value::String(m.to_tag.clone()));
        entry.insert("digest".into(), Value::String(m.to_digest.clone()));
    }
    let mut pretty = String::new();
    jq_sorted(&serde_json::json!({ "images": images }), 0, &mut pretty);
    let rest = pretty.split_once('\n').map_or("", |(_, r)| r);
    Ok(format!(
        "{{\"managedBy\":\"daedalus\",\"version\":1,\n{rest}\n"
    ))
}

/// `jq -S .`: two-space indent, keys sorted at every level.
fn jq_sorted(v: &Value, indent: usize, out: &mut String) {
    let pad = |n: usize| " ".repeat(n);
    match v {
        Value::Object(map) if !map.is_empty() => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push_str("{\n");
            for (i, (k, val)) in entries.iter().enumerate() {
                out.push_str(&pad(indent + 2));
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push_str(": ");
                jq_sorted(val, indent + 2, out);
                if i + 1 < entries.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&pad(indent));
            out.push('}');
        }
        Value::Array(items) if !items.is_empty() => {
            out.push_str("[\n");
            for (i, val) in items.iter().enumerate() {
                out.push_str(&pad(indent + 2));
                jq_sorted(val, indent + 2, out);
                if i + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&pad(indent));
            out.push(']');
        }
        other => out.push_str(&serde_json::to_string(other).unwrap_or_default()),
    }
}

impl Machine for ImageUpdate {
    fn next(&self) -> Next {
        let changed: Vec<&Move> = self.changed().collect();
        Next::Do(match &self.stage {
            Stage::End(o) => return Next::Finish(o.clone()),
            Stage::Resolve(i) => match self.members.get(*i) {
                Some(Ok(m)) => Effect::ResolveDigest {
                    repo: m.repo.clone(),
                    tag: m.to_tag.clone(),
                },
                Some(Err(e)) => return Next::Finish(Outcome::failed(Phase::Resolving, e)),
                None => unreachable_stage(),
            },
            Stage::Pull(i) => {
                let m = changed[*i];
                Effect::Pull {
                    container: m.container.clone(),
                    reference: format!("{}:{}@{}", m.repo, m.to_tag, m.to_digest),
                }
            }
            Stage::Lock => Effect::AcquireRebuildLock,
            Stage::ReadLock => Effect::ReadImageLock,
            Stage::Publish { before, after } => Effect::PublishImageLock {
                before: before.clone(),
                after: after.clone(),
            },
            Stage::Commit => Effect::Commit {
                repo: crate::Repo::Config,
                paths: vec![LOCK_PATH.into()],
                message: self.message(),
            },
            Stage::Build => Effect::Build,
            Stage::Reboot => Effect::RebootCheck,
            Stage::Baseline => Effect::HealthBaseline {
                containers: self.moved_containers(),
            },
            Stage::Switch(n) => Effect::Switch { attempt: *n },
            Stage::Verify => Effect::VerifyImages {
                checks: self.checks(),
            },
            Stage::Health => Effect::AwaitHealth {
                baseline: self.baseline.clone().unwrap_or_default(),
                wait_secs: HEALTH_WAIT,
            },
            Stage::Push => Effect::Push {
                repo: crate::Repo::Config,
                branch: None,
            },
            Stage::Revert { .. } => Effect::Revert {
                commit: self.commit.clone().unwrap_or_default(),
            },
            Stage::SwitchBack(_) => Effect::SwitchBack,
        })
    }

    fn absorb(&mut self, _effect: &Effect, reply: Reply) {
        let stage = std::mem::replace(&mut self.stage, Stage::Lock);
        self.stage = match (stage, reply) {
            (Stage::Resolve(i), Reply::Text(digest)) => {
                let Some(Ok(m)) = self.members.get(i).cloned() else {
                    unreachable_stage()
                };
                let changed = !(m.to_tag == m.from_tag && digest == m.from_digest);
                self.moves.push(Move {
                    container: m.container,
                    repo: m.repo,
                    from_tag: m.from_tag,
                    from_digest: m.from_digest,
                    to_tag: m.to_tag,
                    to_digest: digest,
                    changed,
                });
                if i + 1 < self.members.len() {
                    Stage::Resolve(i + 1)
                } else if self.changed().next().is_none() {
                    Stage::End(Outcome::done(Done::NoChange))
                } else {
                    Stage::Pull(0)
                }
            }
            (Stage::Resolve(i), r) => {
                let Some(Ok(m)) = self.members.get(i) else {
                    unreachable_stage()
                };
                Stage::End(Outcome::failed(
                    Phase::Resolving,
                    format!(
                        "the registry would not resolve {}:{} — {}",
                        m.repo,
                        m.to_tag,
                        last_line(&r.err_text())
                    ),
                ))
            }
            (Stage::Pull(i), r) => {
                let changed: Vec<&Move> = self.changed().collect();
                let m = changed[i];
                if !r.is_ok() {
                    Stage::End(Outcome::failed(
                        Phase::Pulling,
                        format!(
                            "could not pull {}:{}@{} for '{}' — nothing was changed",
                            m.repo, m.to_tag, m.to_digest, m.container
                        ),
                    ))
                } else if i + 1 < changed.len() {
                    Stage::Pull(i + 1)
                } else {
                    Stage::Lock
                }
            }
            (Stage::Lock, r) if r.is_ok() => match lock_moves(&self.moves, &self.pins) {
                Err(_) => Stage::End(Outcome::failed(
                    Phase::Writing,
                    "unmanaged or conflicting image pins",
                )),
                Ok(locked) if locked.is_empty() => Stage::Commit,
                Ok(_) => Stage::ReadLock,
            },
            (Stage::Lock, _) => Stage::End(Outcome::failed(
                Phase::Waiting,
                format!("another rebuild held {} for 20 minutes (flake-autoupgrade, or a manual nixos-rebuild). Nothing was changed.", self.site_lockfile()),
            )),
            (Stage::ReadLock, Reply::Lock(LockFile { clean: false, .. })) => Stage::End(
                Outcome::failed(Phase::Writing, format!("{LOCK_PATH} has uncommitted edits or is missing")),
            ),
            (Stage::ReadLock, Reply::Lock(LockFile { text, .. })) => {
                let locked = lock_moves(&self.moves, &self.pins).unwrap_or_default();
                match apply_moves(&text, &locked) {
                    Ok(after) => Stage::Publish {
                        before: text,
                        after,
                    },
                    Err(_) => Stage::End(Outcome::failed(
                        Phase::Writing,
                        format!("invalid or stale pin in {LOCK_PATH}"),
                    )),
                }
            }
            (Stage::ReadLock, _) => Stage::End(Outcome::failed(
                Phase::Writing,
                format!("cannot read {LOCK_PATH}"),
            )),
            (Stage::Publish { .. }, r) => {
                if r.is_ok() {
                    Stage::Commit
                } else {
                    Stage::End(Outcome::failed(Phase::Writing, r.err_text()))
                }
            }
            (Stage::Commit, Reply::Sha(sha)) => {
                self.commit = Some(sha);
                Stage::Build
            }
            (Stage::Commit, Reply::NothingStaged) => Stage::End(Outcome::done(Done::NoChange)),
            (Stage::Commit, _) => {
                Stage::End(Outcome::failed(Phase::Committing, "git commit failed"))
            }
            (Stage::Build, r) if r.is_ok() => Stage::Reboot,
            (Stage::Build, r) => Stage::Revert {
                switch_back: false,
                then: Outcome::failed(Phase::Building, r.err_text()),
            },
            (Stage::Reboot, Reply::Reboot(Some(reasons))) => Stage::Revert {
                switch_back: false,
                then: Outcome::Done {
                    phase: Done::RebootRequired,
                    note: self.site.reboot_note(&reasons, "This computer is already waiting for a reboot, so nothing was activated and the pin commit was reverted; update again after the reboot."),
                },
            },
            (Stage::Reboot, _) => Stage::Baseline,
            (Stage::Baseline, Reply::Baseline(b)) => {
                self.baseline = b.filter(|b| !b.targets.is_empty() || !b.probes.is_empty());
                Stage::Switch(1)
            }
            (Stage::Baseline, _) => Stage::Switch(1),
            (Stage::Switch(_), r) if r.is_ok() => Stage::Verify,
            (Stage::Switch(1), _) => Stage::Switch(2),
            (Stage::Switch(_), r) => {
                self.after_switch_failure(Outcome::failed(Phase::Switching, r.err_text()));
                return;
            }
            (Stage::Verify, Reply::List(bad)) if !bad.is_empty() => {
                let bad: String = bad.iter().map(|b| format!(" {b}")).collect();
                self.after_switch_failure(Outcome::failed(
                    Phase::Verifying,
                    format!("the switch succeeded but these are not running the new image:{bad} — rolled back"),
                ));
                return;
            }
            (Stage::Verify, Reply::List(_)) if self.baseline.is_some() => Stage::Health,
            (Stage::Verify, Reply::List(_)) => Stage::Push,
            (Stage::Verify, r) => {
                self.after_switch_failure(Outcome::failed(
                    Phase::Verifying,
                    format!("the switch succeeded but these are not running the new image: {} — rolled back", r.err_text()),
                ));
                return;
            }
            (Stage::Health, Reply::List(pending)) if pending.is_empty() => Stage::Push,
            (Stage::Health, r) => {
                let pending = match r {
                    Reply::List(p) => p.join(", "),
                    other => other.err_text(),
                };
                self.after_switch_failure(Outcome::failed(
                    Phase::Verifying,
                    format!("on the new image, but not healthy again {HEALTH_WAIT}s after the switch: {pending} — rolled back"),
                ));
                return;
            }
            (Stage::Push, _) => Stage::End(Outcome::done(Done::Complete)),
            // A failed revert is logged and the run goes on, as the verb's `||`.
            (Stage::Revert { switch_back, then }, _) => {
                self.commit = None;
                if switch_back {
                    Stage::SwitchBack(then)
                } else {
                    Stage::End(then)
                }
            }
            (Stage::SwitchBack(then), _) => Stage::End(then),
            (Stage::End(o), _) => Stage::End(o),
        };
    }

    fn phase(&self) -> Phase {
        match &self.stage {
            Stage::Resolve(_) => Phase::Resolving,
            Stage::Pull(_) => Phase::Pulling,
            Stage::Lock => Phase::Waiting,
            Stage::ReadLock | Stage::Publish { .. } => Phase::Writing,
            Stage::Commit => Phase::Committing,
            // The baseline is read before the verb writes `switching`.
            Stage::Build | Stage::Reboot | Stage::Baseline => Phase::Building,
            Stage::Switch(_) => Phase::Switching,
            // The verb writes no phase while it reverts: the status keeps the
            // one that failed.
            Stage::Revert { then, .. } | Stage::SwitchBack(then) => match then {
                Outcome::Failed { phase, .. } => *phase,
                _ => Phase::Building,
            },
            Stage::Verify | Stage::Health => Phase::Verifying,
            Stage::Push => Phase::Pushing,
            Stage::End(_) => Phase::Validating,
        }
    }
}

impl ImageUpdate {
    fn site_lockfile(&self) -> &str {
        &self.site.lockfile
    }
}

fn unreachable_stage() -> ! {
    // Only reachable if a journal replays an effect the machine never asked
    // for, which `Driver::resume` refuses.
    panic!("image update: stage out of step with its members")
}
