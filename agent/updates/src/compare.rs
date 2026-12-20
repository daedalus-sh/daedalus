//! Wave 6.7.2: the updaters planned beside the bash verbs.
//!
//! [`Header`] and [`Line`] are what every driver reads its request from
//! (controller/image_update.rs). The replay below is now the tests' oracle
//! for the runs the bash verbs recorded (fixtures/*.trace.jsonl): the verbs,
//! their live comparison and `updates-compare` were removed in wave 6.7.7.
//! While they ran, each one also wrote a trace of its run: a header with the request and
//! the facts it read at its start, then every step it took, in this crate's
//! own words ([`Effect`] and the [`Reply`] it got). Once the run has ended,
//! the trace is replayed here against the machine the same request builds:
//! at every step the machine must ask for exactly the effect the verb ran
//! (the same pin, the same commit, the same command, argument for argument),
//! and the run must end as the verb's status file says it ended.
//!
//! The replay is [`Driver::resume`], the same code that picks a run up after
//! `core` restarts: a trace is a journal some other executor wrote. Nothing
//! here touches the box; the verdict is a category and the first step where
//! the two disagree.
use crate::claude::{self, ClaudeCodeUpdate};
use crate::engine::{self, EngineUpdate, Watchdog};
use crate::image::{self, ImageUpdate};
use crate::policy::{Pins, Site};
use crate::version::{self, Matcher, VersionUpdate};
use crate::{status_line, Driver, Effect, Entry, JournalError, Machine, Next, Outcome, Reply};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The trace's first line: what the run was asked and what it read first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Header {
    Image {
        id: String,
        request: image::Request,
        pins: Pins,
        site: Site,
    },
    Version {
        id: String,
        request: version::Request,
        pins: BTreeMap<String, version::Pin>,
        site: Site,
    },
    Engine {
        id: String,
        request: engine::Request,
        site: Site,
        url: String,
    },
    ClaudeCode {
        id: String,
        request: claude::Request,
        site: Site,
        url: String,
    },
}

impl Header {
    pub fn id(&self) -> &str {
        match self {
            Header::Image { id, .. }
            | Header::Version { id, .. }
            | Header::Engine { id, .. }
            | Header::ClaudeCode { id, .. } => id,
        }
    }
    pub fn kind(&self) -> crate::Kind {
        match self {
            Header::Image { .. } => crate::Kind::Image,
            Header::Version { .. } => crate::Kind::Version,
            Header::Engine { .. } => crate::Kind::Engine,
            Header::ClaudeCode { .. } => crate::Kind::ClaudeCode,
        }
    }
}

/// One line of a trace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "kebab-case")]
pub enum Line {
    Header(Header),
    /// A step the verb took, and what it got.
    Step {
        effect: Effect,
        reply: Reply,
    },
    /// A step inside [`Effect::Watchdog`]: the engine verb's switch, probe
    /// and revert, which root's unit takes for `core`. Written before the
    /// watchdog's own step line, which carries its report.
    Watch {
        effect: Effect,
        reply: Reply,
    },
}

/// How a run ended, as its status file says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub error: String,
}

/// The status files a run may end in: the verb's, and for a Claude Code
/// run whose pin moved, the engine update's that follows it.
#[derive(Clone, Debug, Default)]
pub struct Statuses {
    pub own: Option<Status>,
    pub engine: Option<Status>,
}

/// The comparison's answer. Only categories and positions leave it: the
/// detail names effects by their kind and the field that differs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "verdict", rename_all = "kebab-case")]
pub enum Verdict {
    /// Every step the verb took is the one the machine asked for, and the
    /// run ended as the machine says it would.
    Match { steps: usize },
    /// They disagree at step `at` (from 0, counting the verb's steps).
    Differ { at: usize, detail: String },
    /// The verb stopped before the machine was done: killed, timed out, or
    /// dead on a line under `set -e` that wrote no step. Not a plan
    /// difference; the run itself is unfinished.
    Cut { at: usize, detail: String },
    /// The trace or status cannot be read as a run.
    Invalid { detail: String },
}

impl Verdict {
    pub fn name(&self) -> &'static str {
        match self {
            Verdict::Match { .. } => "match",
            Verdict::Differ { .. } => "differ",
            Verdict::Cut { .. } => "cut",
            Verdict::Invalid { .. } => "invalid",
        }
    }
}

/// Parse a trace: the header, then its lines in order.
pub fn parse(trace: &str) -> Result<(Header, Vec<Line>), String> {
    let mut header = None;
    let mut lines = Vec::new();
    for (n, raw) in trace.lines().enumerate() {
        if raw.trim().is_empty() {
            continue;
        }
        let line: Line = serde_json::from_str(raw).map_err(|e| format!("line {}: {e}", n + 1))?;
        match line {
            Line::Header(h) if header.is_none() && lines.is_empty() => header = Some(h),
            Line::Header(_) => return Err(format!("line {}: a second header", n + 1)),
            other if header.is_none() => {
                let _ = other;
                return Err("the trace does not start with its header".into());
            }
            other => lines.push(other),
        }
    }
    Ok((header.ok_or("an empty trace")?, lines))
}

/// Compare a finished run's trace with the plan the machine makes for the
/// same request. `matcher` is the anchored ERE match a version pin's pattern
/// is held to (the box's regex engine, injected).
pub fn compare(trace: &str, statuses: &Statuses, matcher: Matcher) -> Verdict {
    let (header, lines) = match parse(trace) {
        Ok(p) => p,
        Err(detail) => return Verdict::Invalid { detail },
    };
    let (steps, watches) = match split(&lines) {
        Ok(s) => s,
        Err(detail) => return Verdict::Invalid { detail },
    };
    let ended = |s: &Option<Status>| -> Result<Status, Verdict> {
        match s {
            Some(s) if s.id == header.id() => Ok(s.clone()),
            Some(_) => Err(Verdict::Invalid {
                detail: "the status file names another run".into(),
            }),
            None => Err(Verdict::Invalid {
                detail: "no status file".into(),
            }),
        }
    };
    match header.clone() {
        Header::Image {
            request,
            pins,
            site,
            ..
        } => match ended(&statuses.own) {
            Ok(st) => replay(ImageUpdate::new(request, pins, site), &steps, &watches, &st),
            Err(v) => v,
        },
        Header::Version {
            request,
            pins,
            site,
            ..
        } => {
            let stamp = version_stamp(&request, &pins, &steps);
            match ended(&statuses.own) {
                Ok(st) => replay(
                    VersionUpdate::new(request, &pins, site, stamp, matcher),
                    &steps,
                    &watches,
                    &st,
                ),
                Err(v) => v,
            }
        }
        Header::Engine {
            request, site, url, ..
        } => match ended(&statuses.own) {
            Ok(st) => replay(EngineUpdate::new(request, site, url), &steps, &watches, &st),
            Err(v) => v,
        },
        Header::ClaudeCode {
            request, site, url, ..
        } => {
            let machine = ClaudeCodeUpdate::new(request, site, url);
            // The pin's status names the run; the engine half's, when the
            // pin moved, names how it ended.
            let pin = match ended(&statuses.own) {
                Ok(st) => st,
                Err(v) => return v,
            };
            let last = if pin.state == "done" && pin.phase == "complete" {
                match ended(&statuses.engine) {
                    Ok(st) => st,
                    Err(v) => return v,
                }
            } else {
                pin
            };
            replay(machine, &steps, &watches, &last)
        }
    }
}

/// The verb's steps, and for each watchdog step the watch lines before it.
type Split = (Vec<(Effect, Reply)>, BTreeMap<usize, Vec<(Effect, Reply)>>);

fn split(lines: &[Line]) -> Result<Split, String> {
    let mut steps = Vec::new();
    let mut watches = BTreeMap::new();
    let mut pending: Vec<(Effect, Reply)> = Vec::new();
    for line in lines {
        match line {
            Line::Watch { effect, reply } => pending.push((effect.clone(), reply.clone())),
            Line::Step { effect, reply } => {
                if matches!(effect, Effect::Watchdog(_)) {
                    watches.insert(steps.len(), std::mem::take(&mut pending));
                } else if !pending.is_empty() {
                    return Err("watch lines outside a watchdog step".into());
                }
                steps.push((effect.clone(), reply.clone()));
            }
            Line::Header(_) => return Err("a second header".into()),
        }
    }
    if !pending.is_empty() {
        // The engine verb died between its switch and its report: the
        // watchdog step never got its line. Kept as a last step with no
        // reply, so the replay reports the run as cut there.
        watches.insert(steps.len(), pending);
    }
    Ok((steps, watches))
}

/// The snapshot name's time, as the verb took it: the machine takes the
/// stamp as an input (the verb reads the clock right before the snapshot).
fn version_stamp(
    request: &version::Request,
    pins: &BTreeMap<String, version::Pin>,
    steps: &[(Effect, Reply)],
) -> String {
    let dataset = pins
        .get(&request.target)
        .and_then(|p| p.dataset.clone())
        .unwrap_or_default();
    let prefix = format!("{dataset}@daedalus-pre-{}-", request.target);
    steps
        .iter()
        .find_map(|(e, _)| match e {
            Effect::Snapshot { name } => name.strip_prefix(&prefix).map(str::to_string),
            _ => None,
        })
        .unwrap_or_default()
}

/// What an effect is, for a verdict's detail: its kind, never its payload.
fn kind(e: &Effect) -> String {
    serde_json::to_value(e)
        .ok()
        .and_then(|v| v.get("effect").and_then(|k| k.as_str()).map(str::to_string))
        .unwrap_or_else(|| "?".into())
}

/// The fields of two effects of one kind that differ, by name.
fn fields(a: &Effect, b: &Effect) -> String {
    let (Ok(serde_json::Value::Object(a)), Ok(serde_json::Value::Object(b))) =
        (serde_json::to_value(a), serde_json::to_value(b))
    else {
        return String::new();
    };
    let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter(|k| a.get(*k) != b.get(*k))
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

fn describe(want: &Effect, got: &Effect) -> String {
    let (w, g) = (kind(want), kind(got));
    if w == g {
        format!("{w}: {} differ", fields(want, got))
    } else {
        format!("the machine asks for {w}, the verb ran {g}")
    }
}

/// Replay `steps` against `machine` and hold its end against `status`.
fn replay<M: Machine + Clone>(
    machine: M,
    steps: &[(Effect, Reply)],
    watches: &BTreeMap<usize, Vec<(Effect, Reply)>>,
    status: &Status,
) -> Verdict {
    let mut journal = Vec::with_capacity(steps.len() * 2);
    for (e, r) in steps {
        journal.push(Entry::Started(e.clone()));
        journal.push(Entry::Replied(r.clone()));
    }
    // Where the machine and the verb part: the first step the replay
    // refuses, with what each wanted.
    let driver = match Driver::resume(machine.clone(), journal) {
        Ok(d) => d,
        Err(JournalError::Diverged { at } | JournalError::PastEnd { at }) => {
            let step = at / 2;
            let want = want_at(machine, steps, step);
            let got = &steps[step].0;
            return Verdict::Differ {
                at: step,
                detail: match want {
                    Some(w) => describe(&w, got),
                    None => format!("the machine had ended; the verb ran {}", kind(got)),
                },
            };
        }
        Err(JournalError::Malformed { at }) => {
            return Verdict::Invalid {
                detail: format!("journal entry {at} out of order"),
            }
        }
    };
    // Each watchdog step: its own steps against root's machine.
    for (at, inner) in watches {
        let Some((Effect::Watchdog(watch), reply)) = steps.get(*at) else {
            return Verdict::Cut {
                at: *at,
                detail: "the verb ended inside its switch, before the watchdog's report".into(),
            };
        };
        if let Some(v) = replay_watch(watch, inner, reply, *at) {
            return v;
        }
    }
    let machine = driver.machine();
    match machine.next() {
        Next::Do(want) => Verdict::Cut {
            at: steps.len(),
            detail: format!(
                "the verb stopped where the machine asks for {}",
                kind(&want)
            ),
        },
        Next::Finish(outcome) => ended_as(&outcome, status, steps.len()),
    }
}

/// The machine's end against the status file's.
fn ended_as(outcome: &Outcome, status: &Status, steps: usize) -> Verdict {
    let (state, phase, error) = status_line(Some(outcome), crate::Phase::Validating);
    let died = matches!(outcome, Outcome::Died { .. });
    if state != status.state || phase != status.phase {
        return Verdict::Differ {
            at: steps,
            detail: format!(
                "the machine ends {state}/{phase}, the verb {}/{}",
                status.state, status.phase
            ),
        };
    }
    // A run that died has the reaper's sentence, not the verb's.
    if !died && error != status.error {
        return Verdict::Differ {
            at: steps,
            detail: format!("both end {state}/{phase}, with different messages"),
        };
    }
    Verdict::Match { steps }
}

fn replay_watch(
    watch: &engine::Watch,
    inner: &[(Effect, Reply)],
    reply: &Reply,
    at: usize,
) -> Option<Verdict> {
    let mut journal = Vec::new();
    for (e, r) in inner {
        journal.push(Entry::Started(e.clone()));
        journal.push(Entry::Replied(r.clone()));
    }
    let driver = match Driver::resume(Watchdog::new(watch.clone()), journal) {
        Ok(d) => d,
        Err(JournalError::Diverged { at: j } | JournalError::PastEnd { at: j }) => {
            return Some(Verdict::Differ {
                at,
                detail: format!(
                    "inside the watchdog, at its step {}: the verb ran {}",
                    j / 2,
                    kind(&inner[j / 2].0)
                ),
            })
        }
        Err(JournalError::Malformed { .. }) => {
            return Some(Verdict::Invalid {
                detail: "the watchdog's steps are out of order".into(),
            })
        }
    };
    match (driver.machine().report(), reply) {
        (Some(report), Reply::Watch(said)) if &report == said => None,
        (Some(_), _) => Some(Verdict::Differ {
            at,
            detail: "the watchdog's report differs from the verb's".into(),
        }),
        (None, _) => Some(Verdict::Cut {
            at,
            detail: "the watchdog's steps stop before its end".into(),
        }),
    }
}

/// The effect the machine wants at `step`, replaying the steps before it.
fn want_at<M: Machine>(mut machine: M, steps: &[(Effect, Reply)], step: usize) -> Option<Effect> {
    for (e, r) in &steps[..step] {
        machine.absorb(e, r.clone());
    }
    match machine.next() {
        Next::Do(e) => Some(e),
        Next::Finish(_) => None,
    }
}
