use super::{read, Access::Owner, Action};

pub(super) const ACTIONS: &[Action] = &[
    // Everything that runs: each container and unit, whose it is, how it is.
    read("runs.list", Owner)
        .answers("RunList")
        .browser("runs", "fetchRuns"),
    // How each service and the home is, in a word and a sentence.
    read("runs.verdict", Owner)
        .answers("Verdict")
        .browser("runs", "fetchVerdict")
        .keep(),
    // What is going on this minute: games, films, people on a game server, work.
    read("runs.now", Owner)
        .answers("Playing")
        .browser("runs", "fetchPlaying"),
    // What waits for the owner: a restart, a computer, updates, changes, dates, setup.
    read("runs.waiting", Owner)
        .answers("WaitingList")
        .browser("runs", "fetchWaiting")
        .keep(),
    // The last month: when an address did not answer, each one's days, the machine's last day.
    read("runs.broke", Owner)
        .answers("Broke")
        .browser("runs", "fetchBroke")
        .keep(),
    // When each service's data was last copied, and what nothing copies.
    read("runs.copies", Owner)
        .answers("CopyList")
        .browser("runs", "fetchCopies")
        .keep(),
    // How one service was: thirty days of whether it answered, a day of its charts.
    read("runs.health", Owner)
        .takes("HealthAsk")
        .answers("HealthDays")
        .browser("runs", "fetchHealth")
        .keep(),
    // What happened, newest first: updates, deploys, builds, settings, restarts, joins.
    read("runs.activity", Owner)
        .takes("ActivityAsk")
        .answers("Activity")
        .browser("runs", "fetchActivity")
        .keep(),
    // What ends: the domain, certificates, keys and tokens.
    read("runs.dates", Owner)
        .answers("EndingList")
        .browser("runs", "fetchDates")
        .keep(),
];
