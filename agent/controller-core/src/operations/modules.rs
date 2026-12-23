use super::{read, write, Access::Owner, Action};

pub(super) const ACTIONS: &[Action] = &[
    read("catalog.list", Owner)
        .answers("Catalog | null")
        .browser("catalog", "fetchCatalog"),
    read("communications.bridge_report", Owner)
        .answers("BridgeReport")
        .browser("communications", "fetchBridgeReportFn"),
    read("communications.matrix_report", Owner)
        .answers("MatrixReport")
        .browser("communications", "fetchMatrixReportFn"),
    // Everything an integration kept, deleted: on or off.
    write("integrations.forget", Owner)
        .takes("{ id: string }")
        .answers("{ ok: true }")
        .browser("modules", "forgetIntegrationFn"),
    // The newest picture of an integration's window on a machine, as a data
    // URL, or null when it is still the one taken at `since`.
    read("integrations.screen", Owner)
        .takes("{ node: string; integration: string; since: string | null }")
        .answers("{ at: string; width: number; height: number; src: string } | null")
        .browser("modules", "fetchScreenFn"),
    // A module's named action as its manifest declares it (module_page.rs).
    read("modules.action_preview", Owner)
        .takes("{ module: string; action: string }")
        .answers("ActionPreview | null")
        .browser("modules", "previewModuleAction"),
    // Run a named action: the controller recomputes the binding from the manifests it
    // reads at that moment and refuses any change since the preview.
    write("modules.action_run", Owner)
        .takes("{ module: string; action: string; binding: string }")
        .answers("RootAnswer")
        .browser("modules", "runModuleAction"),
    // The modules the rail should offer, with the tabs each one still has.
    read("modules.active_modules", Owner)
        .answers("ModuleManifest[]")
        .browser("modules", "fetchActiveModules"),
    // The switches a page's tab fronts, by nix module id.
    read("modules.module_switch", Owner)
        .takes("{ ids: string[] }")
        .answers("ModuleSwitch[]")
        .browser("modules", "fetchModuleSwitchFn"),
    // Every switch the box declares, with what a move would take.
    read("modules.module_switches", Owner)
        .answers("ModuleSwitch[]")
        .browser("modules", "fetchModuleSwitches"),
    // A generic page's subject, from the modules' manifests (module_page.rs).
    read("modules.page", Owner)
        .takes("{ category: string; page: string }")
        .answers("ModulePage | null")
        .browser("modules", "fetchModulePage"),
    read("modules.probe_health", Owner)
        .takes("{ probes: string[] }")
        .answers("Record<string, boolean | null>")
        .browser("modules", "fetchProbeHealth"),
    write("modules.set_module_enabled", Owner)
        .takes("{ id: string; enabled: boolean }")
        .answers("{ ok: true } | { ok: false; reason: string }")
        .browser("modules", "setModuleEnabledFn"),
    write("modules.set_module_web", Owner)
        .takes("{ id: string; name: string; label?: string | null; public?: boolean | null }")
        .answers("{ ok: true } | { ok: false; reason: string }")
        .browser("modules", "setModuleWebFn"),
    read("modules.tabs", Owner)
        .answers("ModuleTabs")
        .browser("modules", "fetchModuleTabs"),
    read("setup.steps", Owner)
        .takes("{ module: string }")
        .answers("SetupSteps | null")
        .browser("catalog", "fetchSetupSteps"),
    // Old tabs have no preview binding.
    write("t3code.restart_t3_code", Owner)
        .answers("never")
        .browser("t3code", "restartT3CodeFn"),
    // Show or hide one project in T3 Code.
    write("t3code.set_t3_project_shown", Owner)
        .takes("{ root: string; shown: boolean }")
        .answers("{ ok: true } | { ok: false; reason: string }")
        .browser("t3code", "setT3ProjectShownFn"),
    // What a restart would end, read now: the confirm asks as it arms.
    read("t3code.t3_restart_confirm", Owner)
        .answers("string")
        .browser("t3code", "fetchT3RestartConfirmFn"),
    read("tab.read", Owner)
        .takes("{ module: string; tab: string }")
        .answers("ModulePayload")
        .browser("modules", "fetchModuleBoards"),
    read("tab_status.tab_status", Owner)
        .takes("{ module: string }")
        .answers("TabStatus")
        .browser("tab-status", "fetchTabStatus"),
];
