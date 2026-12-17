//! Card 6.8's surface and how much of each this crate decides. The table is
//! the honest answer to "what is ported": `Decided` means the whole decision
//! is here and replayed against Node's recorded exchanges; `Validated` means
//! the refusals are here but the write itself is a host effect still to come;
//! `Partial` names what is missing; `Open` is not started.
//!
//! The test pins the 36 ids against controller-core's browser catalog.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Read,
    Write,
    Route,
    Verb,
    Loop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Decided,
    Validated,
    Partial,
    Open,
}

pub struct Op {
    pub id: &'static str,
    pub kind: Kind,
    pub status: Status,
    pub note: &'static str,
}

const fn op(id: &'static str, kind: Kind, status: Status, note: &'static str) -> Op {
    Op {
        id,
        kind,
        status,
        note,
    }
}

use Kind::*;
use Status::*;

pub const SURFACE: &[Op] = &[
    // Reads (15)
    op(
        "apps.get",
        Read,
        Decided,
        "apps::detail over its host reads",
    ),
    op("apps.list", Read, Decided, "apps::list over its host reads"),
    op(
        "apps.variable_reveal",
        Read,
        Decided,
        "verbs::reveal: an owner read of a declared regular variable (spec 4), not Node's masked-only door",
    ),
    op(
        "builds.build_app",
        Read,
        Decided,
        "views::build_app",
    ),
    op(
        "builds.build_commit",
        Read,
        Decided,
        "views::build_commit over the host's GitHub read (the commit cache is the host's)",
    ),
    op(
        "builds.builder_now",
        Read,
        Decided,
        "views::builder_now over ledger::live_builds",
    ),
    op(
        "builds.builder_tab",
        Read,
        Decided,
        "builder::builder_tab (pins, image status, snapshot, Loki count: host reads placed as read)",
    ),
    op(
        "builds.get",
        Read,
        Decided,
        "views::build_page with detect::detection_from_status",
    ),
    op(
        "builds.list",
        Read,
        Decided,
        "views::recent over ledger::recent_builds",
    ),
    op(
        "offbox.get",
        Read,
        Decided,
        "offbox::detail over offbox::Cache (Pages and Vercel discovery, then the platform asked afresh)",
    ),
    op("registry.app_preflight", Read, Decided, "create::preflight, create::gated_reference"),
    op(
        "registry.app_tab",
        Read,
        Decided,
        "app_tab::app_tab; deployments::ingest (a write inside this read, as in Node); other areas' sections are host reads",
    ),
    op("registry.new_app_options", Read, Decided, "create::new_app_options"),
    op(
        "registry.offbox_site",
        Read,
        Decided,
        "offbox::find + offbox::site_with_icon (icons::site_icon's probe)",
    ),
    op(
        "settings.github_app_status",
        Read,
        Decided,
        "github_app::status",
    ),
    // Writes (21)
    op("build.cancel", Write, Decided, "actions::cancel_build"),
    op(
        "build.now",
        Write,
        Decided,
        "actions::build_now, with a durable request key",
    ),
    op(
        "builds.retry_report",
        Write,
        Decided,
        "actions::retry_report (the GitHub write is report.rs through the host)",
    ),
    op(
        "builds.set_build_settings",
        Write,
        Decided,
        "actions::set_build_settings",
    ),
    op(
        "deploy.trigger",
        Write,
        Decided,
        "actions::deploy_request (the deploy verb's request)",
    ),
    op(
        "registry.clone_workspace",
        Write,
        Decided,
        "verbs::workspace_clone (the allowlist, then the verb)",
    ),
    op(
        "registry.create_app",
        Write,
        Decided,
        "create::create_app (validate, create, link, register, first build)",
    ),
    op(
        "registry.delete_app",
        Write,
        Decided,
        "apps::delete_app (then apps::register_awaiting)",
    ),
    op(
        "registry.remove_app_secret",
        Write,
        Decided,
        "verbs::secret_request_error + secret_remove",
    ),
    op(
        "registry.retry_app_setup",
        Write,
        Decided,
        "apps::retry_setup",
    ),
    op("registry.run_task_now", Write, Decided, "verbs::task_run"),
    op(
        "registry.save_app",
        Write,
        Decided,
        "registry::save_app, the one writer (MCP app.update shares it)",
    ),
    op(
        "registry.set_app_secret",
        Write,
        Decided,
        "verbs::secret_request_error, the host seals, verbs::secret_set",
    ),
    op(
        "settings.discard_github_pending_apply",
        Write,
        Decided,
        "github_app::discard",
    ),
    op(
        "settings.github_install_landed",
        Write,
        Decided,
        "github_app::install_landed",
    ),
    op(
        "settings.paste_app_key",
        Write,
        Decided,
        "github_app::key_input + paste_key",
    ),
    op(
        "settings.retry_github_apply",
        Write,
        Decided,
        "github_app::retry",
    ),
    op(
        "settings.start_github_app",
        Write,
        Decided,
        "github_app::start_input + start",
    ),
    op(
        "settings.trust_account",
        Write,
        Decided,
        "github_app::trust_account",
    ),
    op(
        "settings.trust_installation",
        Write,
        Decided,
        "github_app::trust_installation",
    ),
    op(
        "settings.untrust_account",
        Write,
        Decided,
        "github_app::untrust_account",
    ),
    // Routes
    op(
        "POST /api/github/webhook",
        Route,
        Decided,
        "edge verifies; webhook::handle decides with the ledger",
    ),
    op(
        "GET /api/github/callback",
        Route,
        Decided,
        "github_app::callback (finish + the redirect)",
    ),
    op("GET app icon", Route, Decided, "icons::app_icon_route (fetches and the hour cache are the host's)"),
    op(
        "GET screenshot (two routes)",
        Route,
        Decided,
        "icons::deploy_shot_path / shot_run_path / serve_shot",
    ),
    // Verbs
    op(
        "build",
        Verb,
        Decided,
        "builds::build_request / serialize_build_request; status read back by decode_build_status",
    ),
    op("build-cancel", Verb, Decided, "actions::CancelAnswer"),
    op("deploy", Verb, Decided, "actions::DeployRequest"),
    op(
        "register",
        Verb,
        Decided,
        "apps::RegisterRequest, written by apps::register_awaiting",
    ),
    op("task-run", Verb, Decided, "verbs::task_run"),
    op("secret-set", Verb, Decided, "verbs::secret_set / secret_remove"),
    op("workspace-clone", Verb, Decided, "verbs::workspace_clone"),
    op("github-token", Verb, Decided, "verbs::token_refresh (minting stays in the root verb)"),
    // Loops
    op(
        "build scheduler (3 s busy / 30 s idle / hourly sweep)",
        Loop,
        Decided,
        "scheduler::run_tick, then apps::settle_new_apps; beat; sweep::run_sweep (retention, then the GitHub pass)",
    ),
    op("icon export", Loop, Decided, "icons::export_once every EXPORT_EVERY"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_36_ids_match_the_browser_catalog() {
        let catalog: Vec<Vec<String>> =
            serde_json::from_str(include_str!("../../controller-core/catalog/browser.json"))
                .unwrap();
        let ops: Vec<&Op> = SURFACE
            .iter()
            .filter(|o| matches!(o.kind, Read | Write))
            .collect();
        assert_eq!(ops.len(), 36);
        assert_eq!(ops.iter().filter(|o| o.kind == Read).count(), 15);
        for o in ops {
            let row = catalog
                .iter()
                .find(|r| r[0] == o.id)
                .unwrap_or_else(|| panic!("{} is not in the browser catalog", o.id));
            let rw = if o.kind == Read { "R" } else { "W" };
            assert_eq!(row[4], rw, "{}", o.id);
        }
    }
}
