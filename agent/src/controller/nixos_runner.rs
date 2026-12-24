//! The NixOS runner (plan/src/document.rs): this machine's plan carried out by
//! building and activating a NixOS generation. Each verb is one step of
//! host/apply-run.sh, which runs `fleet-runner` (nix/platform/runner/nixos.sh),
//! the only thing that calls `nixos-rebuild`.
//!
//! It is given a plan to refuse or not, and builds from the checkout that
//! plan was read from: nix has the document resolved and builds from it in one
//! evaluation, and refuses it by the same rule (nix/lib/plan/check.nix).
use super::apply_run::{ask, Reply, Steps};
use daedalus_controller_core::Unsupported;
use daedalus_plan::document::{Checked, Need, Observed, Plan, Probe, Runner};
use serde::Deserialize;
use serde_json::{json, Value};

/// Whether this system can be a NixOS host at all.
pub fn here() -> Result<(), Unsupported> {
    if cfg!(target_os = "linux") {
        Ok(())
    } else {
        Err(Unsupported("run a NixOS host's update"))
    }
}

/// How a generation is made live here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    /// `switch`, or `test`: live, and not the next boot.
    pub action: &'static str,
    /// Build from the engine clone, the lock left alone.
    pub engine: bool,
}

pub struct Nixos<'a, S: Steps> {
    pub steps: &'a mut S,
    pub mode: Mode,
}

impl<S: Steps> Nixos<'_, S> {
    /// This machine's document, as the checkout stands.
    pub fn plan(&mut self) -> Result<Plan, String> {
        match self.ask(json!({"step": "plan", "engine": self.mode.engine})) {
            Reply::Value(v) => Plan::read(&v),
            Reply::Err(why) => Err(why),
            Reply::Ok => Err("the plan step answered no plan".into()),
        }
    }
    fn ask(&mut self, effect: Value) -> Reply {
        ask(self.steps, &effect)
    }
    fn act(&mut self, effect: Value) -> Result<(), String> {
        match self.ask(effect) {
            Reply::Err(why) => Err(why),
            _ => Ok(()),
        }
    }
}

impl<S: Steps> Runner for Nixos<'_, S> {
    fn name(&self) -> &'static str {
        "nixos"
    }
    /// All of it: every optional field has its rendering in
    /// nix/lib/plan/nixos.nix, and an app's own module comes with the catalog.
    fn supports(&self, _: Need) -> bool {
        true
    }
    fn prepare(&mut self, _: &Plan) -> Result<Checked, String> {
        self.act(json!({"step": "check", "engine": self.mode.engine}))?;
        // Never activated into what may need a reboot.
        match self.ask(json!({"step": "reboot-check"})) {
            Reply::Value(v) => Ok(Checked {
                at_boot: v["reasons"].as_str().map(str::to_owned),
            }),
            _ => Err("whether this needs a reboot could not be checked".into()),
        }
    }
    fn apply(&mut self) -> Result<(), String> {
        let Mode { action, engine } = self.mode;
        self.act(json!({"step": "apply", "action": action, "engine": engine}))
    }
    fn observe(
        &mut self,
        known: &[String],
        probes: &[Probe],
        settle: bool,
    ) -> Result<Observed, String> {
        let effect = json!({"step": "observe", "known": known, "probes": probes, "settle": settle});
        match self.ask(effect) {
            Reply::Value(v) => Observed::deserialize(v).map_err(|e| e.to_string()),
            Reply::Err(why) => Err(why),
            Reply::Ok => Err("the observe step answered nothing".into()),
        }
    }
    /// The caller put the files back; this makes them run.
    fn undo(&mut self) -> Result<(), String> {
        let Mode { action, engine } = self.mode;
        self.act(json!({"step": "undo", "action": action, "engine": engine}))
    }
}
