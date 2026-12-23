use super::{may, need, read, write, Access::Owner, Action, Arg};

const APP: Arg = need(
    "app",
    r#"{"type":"string","minLength":1,"description":"The app name, as the registry spells it."}"#,
);
const BUILD: Arg = need(
    "id",
    r#"{"type":"string","minLength":1,"description":"The build id."}"#,
);
const LIMIT: Arg = may(
    "limit",
    r#"{"description":"How many rows. Default 25.","type":"integer","minimum":1,"maximum":100}"#,
);

pub(super) const ACTIONS: &[Action] = &[
    // Cancel a queued or running build.
    write("build.cancel", Owner)
        .takes("{ id: string; app: string }")
        .answers("CancelBuildResult")
        .browser("builds", "cancelBuildFn")
        .ai(
            14,
            "Stop a running build.",
            &[
                APP,
                BUILD,
            ],
        ),
    // Build now, under the identity the admin gate admitted.
    write("build.now", Owner)
        .takes("{ app: string }")
        .answers("BuildNowResult")
        .browser("builds", "buildNowFn")
        .ai(
            13,
            "Build the tip of an app's default branch now.",
            &[APP],
        ),
    // The app around a build page: one row, for the rail and the Build again button.
    read("builds.build_app", Owner)
        .takes("{ app: string }")
        .answers("BuildPageApp | null")
        .browser("builds", "fetchBuildApp")
        .keep(),
    // What a build was made of, asked of GitHub: its commit's words and the files it changed.
    read("builds.build_commit", Owner)
        .takes("{ app: string; sha: string }")
        .answers("BuildCommit | null")
        .browser("builds", "fetchBuildCommit"),
    // Apps › Builder's "Now" board: every queued and running build, re-read while one is
    // open.
    read("builds.builder_now", Owner)
        .answers("LiveBuild[]")
        .browser("builds", "fetchBuilderNow"),
    // Apps › Builder, the whole tab: fetched only while it is the open one.
    read("builds.builder_tab", Owner)
        .answers("BuilderData")
        .browser("builds", "fetchBuilderTab")
        .keep(),
    // One build as its page shows it: the row, its detection decoded, the cached warnings,
    // the log's last 64 KB, what became of the image, and a failed GitHub report while
    // there is one.
    read("builds.get", Owner)
        .takes("{ id: string; app: string }")
        .answers("BuildView | null")
        .browser("builds", "fetchBuild")
        .ai(
            5,
            "One build by id, with its detection, checks and timings.",
            &[BUILD],
        ),
    // The recent builds of one app, newest first.
    read("builds.list", Owner)
        .takes("{ app: string; limit?: number }")
        .answers("BuildSummary[] | null")
        .browser("builds", "fetchBuilds")
        .keep()
        .ai(
            4,
            "Recent builds of one app, newest first.",
            &[
                APP,
                LIMIT,
            ],
        ),
    read("builds.log", Owner)
        .ai(
            6,
            "The tail of a build's log, redacted.",
            &[
                BUILD,
                may("maxBytes", r#"{"description":"How much of the END of the log to read. Default 64000, max 1048576.","type":"integer","minimum":1,"maximum":1048576}"#),
            ],
        ),
    // Retry report: forget a build's failed GitHub report and post it now.
    write("builds.retry_report", Owner)
        .takes("{ id: string; app: string }")
        .answers("RetryReportResult")
        .browser("builds", "retryReportFn"),
    // Apps › <name> › Settings › Builds.
    write("builds.set_build_settings", Owner)
        .takes("{ app: string } & BuildSettingsPatch")
        .answers("BuildSettingsResult")
        .browser("builds", "setBuildSettingsFn"),
];
