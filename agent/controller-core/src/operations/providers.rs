use super::{may, need, read, write, Access::Owner, Action, Arg};

const MACHINE: Arg = need(
    "machine",
    r#"{"type":"string","minLength":1,"description":"The machine's node id, as Computers › Add and manage shows it."}"#,
);

pub(super) const ACTIONS: &[Action] = &[
    read("accounts.list", Owner)
        .answers("Accounts | null")
        .browser("infrastructure", "fetchAccounts"),
    // The computers that may answer for `alias`, the first one first, and its two
    // switches: the only way an alias moves.
    write("placement.assign", Owner)
        .takes("{ alias: string; revision: number; computers: { machine: string; kind: string; model: string }[]; wake: boolean; outside: string | null }")
        .answers("PlacementAnswer")
        .browser("placement", "assignPlacementFn"),
    read("placement.get", Owner)
        .answers("Placement | null")
        .browser("placement", "fetchPlacement")
        .keep(),
    // Stop serving `alias` from every machine that offers it.
    write("placement.withdraw", Owner)
        .takes("{ alias: string; revision: number }")
        .answers("PlacementAnswer")
        .browser("placement", "withdrawPlacementFn"),
    // Start Lemonade on its own with the logon (Windows) or the boot, or not.
    write("provider.always_on", Owner)
        .takes("{ machine: string; on: boolean }")
        .answers("Result<null>")
        .browser("providers", "setProviderAlwaysOnFn")
        .ai(
            22,
            "Have Lemonade start on its own at logon or boot on a machine, or not.",
            &[
                MACHINE,
                need("on", r#"{"type":"boolean","description":"Start on its own, or not."}"#),
            ],
        ),
    // Install or update Lemonade to `version`, or the newest release: the request id to
    // follow.
    write("provider.install", Owner)
        .takes("{ machine: string; version?: string }")
        .answers("ModelActionResult")
        .browser("providers", "installProviderFn")
        .ai(
            20,
            "Install or update Lemonade on a machine to a release (the newest when none is named), pinned.",
            &[
                MACHINE,
                may("version", r#"{"description":"The release tag (v2026.40.0). Omit for the newest stable release.","type":"string"}"#),
            ],
        ),
    // Start or stop Lemonade, and keep it so: the request id to follow.
    write("provider.power", Owner)
        .takes("{ machine: string; wanted: 'stop' | 'start' }")
        .answers("ModelActionResult")
        .browser("providers", "powerProviderFn")
        .ai(
            21,
            "Start or stop Lemonade on a machine, and keep it so.",
            &[
                MACHINE,
                need("wanted", r#"{"type":"string","enum":["start","stop"],"description":"Run it, or not."}"#),
            ],
        ),
    // Put a different model of the same kind into the slot.
    write("providers.load_provider_model", Owner)
        .takes("{ pinned: boolean; replacing?: string | null; kind: ProviderKind; machine: string; model: string }")
        .answers("ModelActionResult")
        .browser("providers", "loadProviderModelFn"),
    // How one residency request stands: its ending, or null while it is not listed yet.
    read("providers.provider_action", Owner)
        .takes("{ machine: string; request: string }")
        .answers("ActionOutcome | null")
        .browser("providers", "fetchProviderActionFn"),
    // Lemonade's release notes from the running version up, on demand.
    read("providers.provider_notes", Owner)
        .takes("{ installed: string | null }")
        .answers("VersionGap")
        .browser("providers", "fetchProviderNotesFn"),
    // Put a model down, freeing its accelerator memory and its file handle.
    write("providers.unload_provider_model", Owner)
        .takes("{ kind: ProviderKind; machine: string; model: string }")
        .answers("ModelActionResult")
        .browser("providers", "unloadProviderModelFn"),
    read("roles.list", Owner)
        .answers("Roles | null")
        .browser("infrastructure", "fetchRoles")
        .keep(),
];
