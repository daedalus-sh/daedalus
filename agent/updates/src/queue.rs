//! The update queue (lib/update-queue.ts, core/update-queue.ts, the MCP
//! `enqueue`/`runQueue`) and the one scheduler every door goes through.
//!
//! One scheduler, per handoff.md: a run starts only here, a queued batch is
//! claimed at most once, and a worker whose ownership generation is not the
//! current one is refused at start and at finish ("reject late workers").
//! Whether a run may start is decided in the flows' order: the structural
//! check (refused even while busy), then busy, then what reads the box.
use crate::image::{self, Target};
use crate::policy::{self, Pins, Site};
use crate::{version, Done, Kind, Outcome};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One queued pin: what its row had decided when it was added.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub container: String,
    /// `None`: re-pull the tag it is on.
    pub to_tag: Option<String>,
    pub tag: String,
    pub lockstep: Vec<String>,
    pub ceremony: Option<String>,
    /// The ceremony's typed confirmation, which the batch is run with.
    pub typed: String,
}

/// `withItem`: replacing any earlier entry for the same pin, appended last.
pub fn with_item(queue: &[QueueItem], item: QueueItem) -> Vec<QueueItem> {
    let mut out: Vec<QueueItem> = queue
        .iter()
        .filter(|q| q.container != item.container)
        .cloned()
        .collect();
    out.push(item);
    out
}

/// `withoutItem`.
pub fn without_item(queue: &[QueueItem], container: &str) -> Vec<QueueItem> {
    queue
        .iter()
        .filter(|q| q.container != container)
        .cloned()
        .collect()
}

/// `coveredBy`: the queued pin that already moves this one in lockstep.
pub fn covered_by<'a>(queue: &'a [QueueItem], container: &str) -> Option<&'a str> {
    queue
        .iter()
        .find(|q| q.lockstep.iter().any(|m| m == container))
        .map(|q| q.container.as_str())
}

/// A row of System › Updates, as `enqueue` reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub container: String,
    pub tag: Option<String>,
    pub lockstep: Vec<String>,
    pub ceremony: Option<String>,
    pub major_ceremony: Option<String>,
    /// A `manual` row (a build base or a hand-moved pin).
    pub manual: bool,
    pub updatable: bool,
}

/// `enqueue`: the queue with this pin on it, or the sentence why not.
pub fn enqueue(
    queue: &[QueueItem],
    rows: &[Row],
    container: &str,
    to_tag: Option<&str>,
    typed: &str,
) -> Result<Vec<QueueItem>, String> {
    let row = rows
        .iter()
        .find(|r| r.container == container)
        .ok_or_else(|| format!("{container} has no pin on System › Updates."))?;
    if row.manual && !row.updatable {
        return Err(format!("{container} is moved by hand, not from the queue."));
    }
    if let Some(owner) = covered_by(queue, container) {
        return Err(format!("{container} already moves with {owner}."));
    }
    let tag = row.tag.clone().unwrap_or_default();
    Ok(with_item(
        queue,
        QueueItem {
            container: container.into(),
            to_tag: to_tag.map(str::to_string),
            ceremony: policy::ceremony_for(
                &tag,
                row.ceremony.as_deref(),
                row.major_ceremony.as_deref(),
                to_tag,
            ),
            tag,
            lockstep: row.lockstep.clone(),
            typed: typed.into(),
        },
    ))
}

/// A run's start refused, with the flows' codes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Refused(String),
    Busy(String),
    /// The caller's ownership generation is not the current one.
    Stale,
}

/// The root helper runs one run per unit; the Claude Code pin runs in the
/// engine update's unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    Image,
    Version,
    Engine,
}

fn slot(kind: Kind) -> Slot {
    match kind {
        Kind::Image => Slot::Image,
        Kind::Version => Slot::Version,
        Kind::Engine | Kind::ClaudeCode => Slot::Engine,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Active {
    run: String,
    kind: Kind,
    /// What the busy sentence names: the targets, or the version target.
    names: Vec<String>,
    phase: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Claim {
    run: String,
    items: Vec<QueueItem>,
}

#[derive(Clone, Debug)]
pub struct Scheduler {
    generation: u64,
    queue: Vec<QueueItem>,
    claim: Option<Claim>,
    active: BTreeMap<Slot, Active>,
}

impl Scheduler {
    pub fn new(generation: u64, queue: Vec<QueueItem>) -> Self {
        Scheduler {
            generation,
            queue,
            claim: None,
            active: BTreeMap::new(),
        }
    }
    pub fn queue(&self) -> &[QueueItem] {
        &self.queue
    }
    /// The run holding the queued batch, if one does.
    pub fn claimed_by(&self) -> Option<&str> {
        self.claim.as_ref().map(|c| c.run.as_str())
    }

    pub fn add(
        &mut self,
        rows: &[Row],
        container: &str,
        to_tag: Option<&str>,
        typed: &str,
    ) -> Result<&[QueueItem], String> {
        self.queue = enqueue(&self.queue, rows, container, to_tag, typed)?;
        Ok(&self.queue)
    }
    pub fn remove(&mut self, container: &str) -> &[QueueItem] {
        self.queue = without_item(&self.queue, container);
        &self.queue
    }
    pub fn clear(&mut self) {
        self.queue.clear();
    }

    fn fenced(&self, generation: u64) -> Result<(), Refusal> {
        if generation == self.generation {
            Ok(())
        } else {
            Err(Refusal::Stale)
        }
    }

    fn busy(&self, kind: Kind) -> Option<Refusal> {
        let a = self.active.get(&slot(kind))?;
        let what = match a.kind {
            Kind::Image if a.names.len() > 1 => {
                format!("an update of {} containers", a.names.len())
            }
            Kind::Image => format!(
                "an update of {}",
                a.names.first().map_or("one container", String::as_str)
            ),
            Kind::Version => format!(
                "an update of {}",
                a.names.first().map_or("", String::as_str)
            ),
            Kind::Engine => "an engine update".into(),
            Kind::ClaudeCode => "a Claude Code pin".into(),
        };
        Some(Refusal::Busy(format!(
            "{what} is already running ({})",
            a.phase
        )))
    }

    fn take(&mut self, run: &str, kind: Kind, names: Vec<String>) {
        self.active.insert(
            slot(kind),
            Active {
                run: run.into(),
                kind,
                names,
                phase: String::new(),
            },
        );
    }

    /// The Update button and `image.update`: the targets, as one run.
    pub fn start_image(
        &mut self,
        run: &str,
        generation: u64,
        targets: &[Target],
        confirm: &[String],
        pins: &Pins,
    ) -> Result<(), Refusal> {
        self.fenced(generation)?;
        image::check(targets).map_err(Refusal::Refused)?;
        if let Some(busy) = self.busy(Kind::Image) {
            return Err(busy);
        }
        image::ceremony(targets, confirm, pins).map_err(Refusal::Refused)?;
        self.take(
            run,
            Kind::Image,
            targets.iter().map(|t| t.container.clone()).collect(),
        );
        Ok(())
    }

    /// `updates.queue_run` and the queue panel: the queue as one image run,
    /// claimed by `run` until it finishes. Never claimed twice.
    pub fn claim_queue(
        &mut self,
        run: &str,
        generation: u64,
        pins: &Pins,
    ) -> Result<Vec<Target>, Refusal> {
        self.fenced(generation)?;
        if let Some(c) = &self.claim {
            return Err(Refusal::Busy(format!(
                "the queue is already claimed by run {}",
                c.run
            )));
        }
        if self.queue.is_empty() {
            return Err(Refusal::Refused("The queue is empty.".into()));
        }
        let targets: Vec<Target> = self
            .queue
            .iter()
            .map(|q| Target {
                container: q.container.clone(),
                to_tag: q.to_tag.clone(),
            })
            .collect();
        let confirm: Vec<String> = self
            .queue
            .iter()
            .map(|q| q.typed.clone())
            .filter(|t| !t.is_empty())
            .collect();
        self.start_image(run, generation, &targets, &confirm, pins)?;
        self.claim = Some(Claim {
            run: run.into(),
            items: self.queue.clone(),
        });
        Ok(targets)
    }

    pub fn start_version(
        &mut self,
        run: &str,
        generation: u64,
        request: &version::Request,
    ) -> Result<(), Refusal> {
        self.fenced(generation)?;
        version::check(request).map_err(Refusal::Refused)?;
        if let Some(busy) = self.busy(Kind::Version) {
            return Err(busy);
        }
        self.take(run, Kind::Version, vec![request.target.clone()]);
        Ok(())
    }

    pub fn start_engine(&mut self, run: &str, generation: u64, site: &Site) -> Result<(), Refusal> {
        self.fenced(generation)?;
        if let Some(busy) = self.busy(Kind::Engine) {
            return Err(busy);
        }
        crate::engine::check(site).map_err(Refusal::Refused)?;
        self.take(run, Kind::Engine, Vec::new());
        Ok(())
    }

    pub fn start_claude_code(
        &mut self,
        run: &str,
        generation: u64,
        site: &Site,
    ) -> Result<(), Refusal> {
        self.fenced(generation)?;
        let slot_holder = self.active.get(&Slot::Engine).cloned();
        match slot_holder {
            Some(a) if a.kind == Kind::ClaudeCode => {
                return Err(self.busy(Kind::ClaudeCode).unwrap_or(Refusal::Stale))
            }
            Some(a) => crate::claude::check(site, Some(&a.phase)).map_err(Refusal::Refused)?,
            None => crate::claude::check(site, None).map_err(Refusal::Refused)?,
        }
        self.take(run, Kind::ClaudeCode, Vec::new());
        Ok(())
    }

    /// The phase a busy refusal names.
    pub fn progress(&mut self, run: &str, phase: &str) {
        if let Some(a) = self.active.values_mut().find(|a| a.run == run) {
            a.phase = phase.into();
        }
    }

    /// A run ended. A claimed batch leaves the queue only when it landed or
    /// had nothing to do; a failed or reverted one (reboot-required reverts
    /// an image batch) stays queued, exactly as the operator chose it. Items
    /// queued or changed while it ran stay either way.
    pub fn finish(&mut self, run: &str, generation: u64, outcome: &Outcome) -> Result<(), Refusal> {
        self.fenced(generation)?;
        let Some(slot) = self
            .active
            .iter()
            .find(|(_, a)| a.run == run)
            .map(|(s, _)| *s)
        else {
            return Err(Refusal::Stale);
        };
        self.active.remove(&slot);
        if self.claim.as_ref().is_some_and(|c| c.run == run) {
            let claim = self.claim.take().expect("checked");
            let landed = matches!(
                outcome,
                Outcome::Done {
                    phase: Done::Complete | Done::NoChange,
                    ..
                }
            );
            if landed {
                self.queue.retain(|q| !claim.items.contains(q));
            }
        }
        Ok(())
    }

    /// A new owner took over (6.7.3's handoff): runs and claims of the old
    /// generation are no longer this scheduler's to finish.
    pub fn transfer(&mut self, generation: u64) {
        assert!(generation > self.generation, "generations only increase");
        self.generation = generation;
    }
}
