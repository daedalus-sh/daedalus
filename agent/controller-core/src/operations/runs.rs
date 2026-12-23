use super::{read, Access::Owner, Action};

pub(super) const ACTIONS: &[Action] = &[
    // Everything that runs: each container and unit, whose it is, how it is.
    read("runs.list", Owner)
        .answers("RunList")
        .browser("runs", "fetchRuns"),
    // How each service and the home is, in a word and a sentence.
    read("runs.verdict", Owner)
        .answers("Verdict")
        .browser("runs", "fetchVerdict"),
    // When each service's data was last copied, and what nothing copies.
    read("runs.copies", Owner)
        .answers("CopyList")
        .browser("runs", "fetchCopies"),
    // What happened, newest first: updates, deploys, builds, settings, restarts, joins.
    read("runs.activity", Owner)
        .takes("ActivityAsk")
        .answers("Activity")
        .browser("runs", "fetchActivity"),
    // What ends: the domain, certificates, keys and tokens.
    read("runs.dates", Owner)
        .answers("EndingList")
        .browser("runs", "fetchDates"),
];
