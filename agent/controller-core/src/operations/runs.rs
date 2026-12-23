use super::{read, Access::Owner, Action};

pub(super) const ACTIONS: &[Action] = &[
    // Everything that runs: each container and unit, whose it is, how it is.
    read("runs.list", Owner)
        .answers("RunList")
        .browser("runs", "fetchRuns"),
];
