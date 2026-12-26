//! Every browser operation's handler, by operation id. A handler runs only
//! after the front allowed that very request (`mod.rs`); it never authorizes
//! anything.
//!
//! The reply is `{ version, requestId, value }`, keys in that order, and
//! a failure is `{ error }`: one of the fixed sentences below, with its status.
//! A handler returns its value already serialized, so a typed output keeps its
//! key order. An error names its kind alone: nothing from the input, an
//! upstream's answer or a path is echoed or logged.
use crate::ipc::rpc::{ApiError, ErrorCode};
use hyper::StatusCode;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{value::RawValue, Value};
use std::{collections::HashSet, future::Future, path::PathBuf, pin::Pin};
use tokio::io::AsyncReadExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpError {
    /// The input is not the handler's type: nothing ran.
    Invalid,
    /// The box said no to an input it understood.
    Refused,
    /// What it names is gone.
    Missing,
    /// Offered, but not now.
    Unavailable,
    /// The handler could not produce its value.
    Failed,
}
impl OpError {
    pub(super) fn status(self) -> StatusCode {
        match self {
            Self::Invalid => StatusCode::BAD_REQUEST,
            Self::Refused => StatusCode::CONFLICT,
            Self::Missing => StatusCode::NOT_FOUND,
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            Self::Failed => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
    /// What the person is told. Only `Invalid` says nothing was done: the
    /// others may come from a handler that had begun.
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::Invalid => "Your home did not accept this request, so nothing was done. Reload the page and try again.",
            Self::Refused => "Your home refused this. Reload the page and look at the current state before trying again.",
            Self::Missing => "That is no longer there. Reload the page.",
            Self::Unavailable => "Your home cannot do that right now. Look at the current state, then try again in a minute.",
            Self::Failed => "Your home could not finish this. Look at the current state before trying again.",
        }
    }
}
/// The controller's own refusal, by its code alone: its message may quote what
/// an upstream or the host said.
impl From<ErrorCode> for OpError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::BadRequest | ErrorCode::TooLarge => Self::Invalid,
            ErrorCode::NotFound => Self::Missing,
            ErrorCode::Busy | ErrorCode::Unavailable => Self::Unavailable,
            ErrorCode::Unsupported
            | ErrorCode::Forbidden
            | ErrorCode::Revoked
            | ErrorCode::SantreeOff
            | ErrorCode::HostKeyChanged
            | ErrorCode::Refused => Self::Refused,
            ErrorCode::Version
            | ErrorCode::UnknownMethod
            | ErrorCode::Internal
            | ErrorCode::Unknown => Self::Failed,
        }
    }
}
impl From<ApiError> for OpError {
    fn from(e: ApiError) -> Self {
        e.code.into()
    }
}
pub(crate) type Reply = Result<Box<RawValue>, OpError>;
pub(crate) type Handler =
    for<'a> fn(&'a Context, Value) -> Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

/// What handlers may read, fixed when the server starts.
#[derive(Clone)]
pub(crate) struct Context {
    /// `/run/daedalus-export`: the host's published files, the directory the
    /// app sees as `/export`.
    pub(crate) export: Option<PathBuf>,
    /// The host's tzdata.
    pub(crate) zoneinfo: PathBuf,
    /// The image labels snapshot (`/run/daedalus-images/labels.json`), the
    /// file the app reads as `IMAGE_LABELS_PATH`.
    pub(crate) labels: Option<PathBuf>,
    /// The feed reader's socket, when the host runs one.
    pub(crate) feeds: Option<PathBuf>,
    /// The status file Proton Mail Bridge's supervisor writes, as the host
    /// path of the file the app reads as `PROTON_BRIDGE_STATUS_FILE`.
    pub(crate) bridge_status: Option<PathBuf>,
    /// The Matrix stack helper's, as the app's `MATRIX_STATUS_FILE`.
    pub(crate) matrix_status: Option<PathBuf>,
}
impl Context {
    pub(crate) fn configured() -> Self {
        Self {
            export: std::env::var_os("DAEDALUS_CONTROLLER_EXPORT").map(PathBuf::from),
            zoneinfo: "/etc/zoneinfo".into(),
            labels: std::env::var_os("DAEDALUS_CONTROLLER_IMAGE_LABELS").map(PathBuf::from),
            feeds: std::env::var_os("DAEDALUS_FEED_SOCKET").map(PathBuf::from),
            bridge_status: absolute("DAEDALUS_PROTON_BRIDGE_STATUS_FILE"),
            matrix_status: absolute("DAEDALUS_MATRIX_STATUS_FILE"),
        }
    }
}
fn absolute(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// Every handler, by operation id (a test holds the catalog to it).
const HANDLERS: &[(&str, Handler)] = &[
    // The first page of a home without NixOS (card 10.5).
    ("home.own", super::own_home::own_entry),
    ("home.add_app", super::own_home::add_app_entry),
    ("home.set_models", super::own_home::set_models_entry),
    // What the machine runs, and how it is (card 7.7).
    ("runs.list", super::runs::list_entry),
    ("runs.broke", super::broke::list_entry),
    ("runs.copies", super::copies::list_entry),
    ("runs.health", super::health_days::health_entry),
    ("runs.activity", super::activity::list_entry),
    ("runs.dates", super::ends::list_entry),
    ("runs.verdict", super::verdict::verdict_entry),
    ("runs.now", super::playing::list_entry),
    ("runs.waiting", super::waiting::list_entry),
    // The deploy platform (card 6.8).
    ("apply.discard", super::deploy::writes::discard_entry),
    // The site and the Apply bar (card 6.5, wave 6.5.6): the controller
    // holds the draft, plans the Apply and keeps the preferences.
    ("apply.status", super::site::status_entry),
    ("apply.preview", super::site::preview_entry),
    ("apply", super::site::apply_entry),
    ("site.get", super::site::site_entry),
    ("site.engine_override", super::site::engine_override_entry),
    ("site.site_state", super::site::site_state_entry),
    ("site.site_edit", super::site::site_edit_entry),
    ("site.save_site_edit", super::site::save_site_edit_entry),
    ("site.set_site_commit", super::site::set_site_commit_entry),
    ("settings.box_settings", super::site::box_settings_entry),
    ("settings.theme", super::site::theme_entry),
    ("settings.save_theme", super::site::save_theme_entry),
    // What a machine is built of (wave 7.9).
    ("parts.choose", super::parts::choose_entry),
    ("parts.list", super::parts::list_entry),
    ("parts.remove", super::parts::remove_entry),
    ("parts.remove_picture", super::parts::remove_picture_entry),
    ("parts.save", super::parts::save_entry),
    ("parts.set_picture", super::parts::set_picture_entry),
    ("settings.zones", super::site::zones_entry),
    (
        "settings.integration_status",
        super::site::integration_status_entry,
    ),
    (
        "settings.replace_cloudflare_token",
        super::site::replace_cloudflare_entry,
    ),
    (
        "settings.replace_vercel_token",
        super::site::replace_vercel_entry,
    ),
    ("shell.controller_link", super::site::controller_link_entry),
    ("shell.shell", super::site::shell_entry),
    // The login page's read, signed in or not (6.4.5).
    ("shell.login_shell", super::site::login_shell_entry),
    ("shell.palette", super::site::palette_entry),
    ("shell.rail_badges", super::site::rail_badges_entry),
    ("players.add_player", super::site::add_player_entry),
    ("players.remove_player", super::site::remove_player_entry),
    ("players.set_player_op", super::site::set_player_op_entry),
    (
        "t3code.set_t3_project_shown",
        super::site::set_project_shown_entry,
    ),
    ("builds.list", super::deploy::builds_list_entry),
    ("builds.builder_now", super::deploy::builder_now_entry),
    ("builds.build_app", super::deploy::build_app_entry),
    ("builds.get", super::deploy::builds_get_entry),
    (
        "builds.builder_tab",
        super::deploy::builder::builder_tab_entry,
    ),
    ("apps.list", super::deploy::reads::apps_list_entry),
    ("apps.get", super::deploy::reads::apps_get_entry),
    ("registry.app_tab", super::deploy::tab::app_tab_entry),
    (
        "apps.variable_reveal",
        super::deploy::tab::variable_reveal_entry,
    ),
    (
        "registry.offbox_site",
        super::deploy::sites::offbox_site_entry,
    ),
    ("offbox.get", super::deploy::sites::offbox_get_entry),
    (
        "registry.new_app_options",
        super::deploy::create::new_app_options_entry,
    ),
    (
        "registry.app_preflight",
        super::deploy::create::app_preflight_entry,
    ),
    (
        "builds.build_commit",
        super::deploy::github::build_commit_entry,
    ),
    (
        "settings.github_app_status",
        super::deploy::github::github_app_status_entry,
    ),
    ("build.now", super::deploy::writes::build_now_entry),
    ("build.cancel", super::deploy::writes::cancel_build_entry),
    (
        "builds.retry_report",
        super::deploy::writes::retry_report_entry,
    ),
    (
        "builds.set_build_settings",
        super::deploy::writes::set_build_settings_entry,
    ),
    (
        "deploy.trigger",
        super::deploy::writes::deploy_trigger_entry,
    ),
    (
        "registry.clone_workspace",
        super::deploy::writes::clone_workspace_entry,
    ),
    (
        "registry.delete_app",
        super::deploy::writes::delete_app_entry,
    ),
    (
        "registry.remove_app_secret",
        super::deploy::writes::remove_app_secret_entry,
    ),
    (
        "registry.retry_app_setup",
        super::deploy::writes::retry_app_setup_entry,
    ),
    (
        "registry.run_task_now",
        super::deploy::writes::run_task_now_entry,
    ),
    (
        "registry.set_app_secret",
        super::deploy::writes::set_app_secret_entry,
    ),
    (
        "settings.discard_github_pending_apply",
        super::deploy::writes::discard_github_pending_apply_entry,
    ),
    (
        "settings.github_install_landed",
        super::deploy::writes::github_install_landed_entry,
    ),
    (
        "settings.paste_app_key",
        super::deploy::writes::paste_app_key_entry,
    ),
    (
        "settings.retry_github_apply",
        super::deploy::writes::retry_github_apply_entry,
    ),
    (
        "settings.start_github_app",
        super::deploy::writes::start_github_app_entry,
    ),
    (
        "settings.trust_account",
        super::deploy::writes::trust_account_entry,
    ),
    (
        "settings.trust_installation",
        super::deploy::writes::trust_installation_entry,
    ),
    (
        "settings.untrust_account",
        super::deploy::writes::untrust_account_entry,
    ),
    (
        "registry.create_app",
        super::deploy::writes::create_app_entry,
    ),
    ("registry.save_app", super::deploy::writes::save_app_entry),
    ("settings.timezones", timezones_entry),
    // The MCP tokens once the store holds them (wave 6.9.4).
    ("settings.mcp_tokens", super::mcp::settings::list_entry),
    ("settings.mint_mcp_token", super::mcp::settings::mint_entry),
    (
        "settings.revoke_mcp_token",
        super::mcp::settings::revoke_entry,
    ),
    ("updates.changelog", changelog_entry),
    ("updates.nixos_release", nixos_release_entry),
    // The Updates page (6.7.7): the statuses are reads; every write
    // refuses under a comparison, so `rust` only (mcp/browser.rs).
    (
        "updates.image_update_status",
        super::mcp::browser::image_status_entry,
    ),
    (
        "updates.engine_update_status",
        super::mcp::browser::engine_status_entry,
    ),
    (
        "tools.update_status",
        super::mcp::browser::tools_status_entry,
    ),
    ("tools.page", super::tools::page_entry),
    ("tools.change", super::tools::change_entry),
    ("tools.update_copy", super::tools::copy_entry),
    (
        "versions.version_update_status",
        super::mcp::browser::version_status_entry,
    ),
    ("image.update", super::mcp::browser::image_update_entry),
    ("updates.queue_add", super::mcp::browser::queue_add_entry),
    (
        "updates.queue_remove",
        super::mcp::browser::queue_remove_entry,
    ),
    (
        "updates.queue_clear",
        super::mcp::browser::queue_clear_entry,
    ),
    ("engine.update", super::mcp::browser::engine_update_entry),
    ("updates.check", super::mcp::browser::check_entry),
    ("version.update", super::mcp::browser::version_update_entry),
    ("host.request_reboot", super::mcp::browser::reboot_entry),
    ("communications.bridge_report", bridge_report_entry),
    ("communications.matrix_report", matrix_report_entry),
    ("t3code.t3_restart_confirm", t3_restart_confirm_entry),
    ("claude.action", super::machines::claude_action_entry),
    ("nodes.session_host", super::machines::session_host_entry),
    (
        "providers.provider_action",
        super::machines::provider_action_entry,
    ),
    ("machines.machine_nodes", super::nodes::machine_nodes_entry),
    ("machine.list", super::nodes::machine_list_entry),
    ("claude.node_claude", super::nodes::node_claude_entry),
    ("nodes.nodes_change", super::nodes::nodes_change_entry),
    ("machine.report", super::nodes::machine_report_entry),
    (
        "machines.accessory_system",
        super::nodes::accessory_system_entry,
    ),
    ("nodes.provider_models", super::nodes::provider_models_entry),
    ("machines.box_head", super::nodes::box_head_entry),
    ("machines.inventory", super::inventory::entry),
    (
        "providers.provider_notes",
        super::nodes::provider_notes_entry,
    ),
    ("nodes.box_providers", super::nodes::box_providers_entry),
    // The machine decisions.
    ("nodes.revoke_node", super::machine_writes::revoke_entry),
    ("nodes.forget_node", super::machine_writes::forget_entry),
    ("machine.policy", super::machine_writes::policy_entry),
    (
        "nodes.save_accessory_name",
        super::machine_writes::accessory_name_entry,
    ),
    (
        "nodes.grant_santree",
        super::machine_writes::grant_santree_entry,
    ),
    (
        "nodes.restart_session_host",
        super::machine_writes::restart_session_host_entry,
    ),
    (
        "nodes.run_gateway_sync",
        super::machine_writes::run_gateway_sync_entry,
    ),
    (
        "nodes.save_box_providers",
        super::machine_writes::save_box_providers_entry,
    ),
    // Lemonade's lifecycle on a machine (host/providers/lifecycle.ts).
    (
        "provider.install",
        super::machine_writes::provider_install_entry,
    ),
    (
        "provider.power",
        super::machine_writes::provider_power_entry,
    ),
    (
        "provider.always_on",
        super::machine_writes::provider_always_on_entry,
    ),
    // The machine verbs and a model's residency (6.3.4).
    ("machine.command", super::machine_writes::command_entry),
    (
        "claude.session",
        super::machine_writes::claude_session_entry,
    ),
    (
        "claude.restart",
        super::machine_writes::claude_restart_entry,
    ),
    (
        "nodes.rotate_controller_key",
        super::machine_writes::rotate_entry,
    ),
    (
        "providers.load_provider_model",
        super::machine_writes::load_model_entry,
    ),
    (
        "providers.unload_provider_model",
        super::machine_writes::unload_model_entry,
    ),
    (
        "nodes.gateway_sync",
        super::machine_writes::gateway_sync_entry,
    ),
    ("modules.active_modules", super::site::active_modules_entry),
    (
        "modules.module_switches",
        super::site::module_switches_entry,
    ),
    ("modules.module_switch", super::site::module_switch_entry),
    (
        "modules.set_module_enabled",
        super::site::set_module_enabled_entry,
    ),
    ("modules.set_module_web", super::site::set_module_web_entry),
    (
        "integrations.forget",
        super::machine_writes::forget_history_entry,
    ),
    ("integrations.screen", super::frames::screen_entry),
    ("modules.tabs", super::tabs::tabs_entry),
    ("modules.page", super::module_page::page_entry),
    ("modules.action_preview", super::module_page::preview_entry),
    ("modules.action_run", super::module_page::run_entry),
    // An app on another computer (card 11.6).
    ("apps.placed", super::placing::placed_entry),
    ("apps.places", super::placing::places_entry),
    ("apps.put", super::placing::put_entry),
    ("apps.take_off", super::placing::take_off_entry),
    ("apps.forget_place", super::placing::forget_entry),
    ("roles.list", super::infrastructure::roles_entry),
    ("accounts.list", super::infrastructure::accounts_entry),
    ("network.effective", super::connectivity::effective_entry),
    // The catalog and Devices › What each does (wave 6.6.6).
    ("catalog.list", super::infrastructure::catalog::list_entry),
    ("setup.steps", super::infrastructure::catalog::steps_entry),
    ("sources.list", super::nodes::sources::list_entry),
    ("sources.models", super::nodes::sources::models_entry),
    ("sources.check", super::nodes::sources::check_entry),
    ("sources.add", super::nodes::sources::add_entry),
    ("sources.change", super::nodes::sources::change_entry),
    ("sources.key", super::nodes::sources::key_entry),
    ("sources.switch", super::nodes::sources::switch_entry),
    ("sources.remove", super::nodes::sources::remove_entry),
    ("sources.try", super::nodes::sources::try_entry),
    ("placement.get", super::nodes::placement::get_entry),
    ("placement.assign", super::nodes::placement::assign_entry),
    (
        "placement.withdraw",
        super::nodes::placement::withdraw_entry,
    ),
    // The doors the app answered last (stream G, 2026-12-21): site/doors.rs,
    // site/network_edit.rs and the module page's dots.
    ("modules.probe_health", super::site::probe_health_entry),
    ("network.draft", super::site::network_draft_entry),
    (
        "network.save_network_edit",
        super::site::save_network_edit_entry,
    ),
    ("registry.images_tab", super::site::images_tab_entry),
    ("registry.packages_tab", super::site::packages_tab_entry),
    (
        "settings.test_oidc_issuer",
        super::site::test_oidc_issuer_entry,
    ),
    ("t3code.restart_t3_code", super::site::restart_t3_code_entry),
    ("tab_status.tab_status", super::site::tab_status_entry),
    // Settings › You (stream L, 2026-12-21): the signed-in person's linked
    // Pocket ID account, through the services reader (site/profile.rs).
    ("profile.account", super::site::account_entry),
    ("profile.operator", super::site::operator_entry),
    ("profile.profile", super::site::profile_entry),
    (
        "profile.reset_profile_picture",
        super::site::reset_profile_picture_entry,
    ),
    ("profile.save_profile", super::site::save_profile_entry),
    (
        "profile.upload_profile_picture",
        super::site::upload_profile_picture_entry,
    ),
    // The module boards, per tab (stream T, 2026-12-21).
    ("tab.read", super::boards::tab_read_entry),
];

pub(crate) fn handler(id: &str) -> Option<Handler> {
    HANDLERS
        .iter()
        .find(|(key, _)| *key == id)
        .map(|(_, h)| *h)
        .or_else(|| super::integrations::operation(id))
}

/// The input as the handler's type. The serde error is dropped: it can quote
/// the input.
/// The input of a read Node declares none for: its handler never reads
/// what it is given (callers send things), so neither does this one.
pub(crate) fn ignored(_: Value) {}
pub(super) fn input<T: DeserializeOwned>(value: Value) -> Result<T, OpError> {
    serde_json::from_value(value).map_err(|_| OpError::Invalid)
}
pub(super) fn output<T: Serialize>(value: &T) -> Reply {
    serde_json::value::to_raw_value(value).map_err(|_| OpError::Failed)
}
/// The success body, byte for byte what Node writes.
pub(crate) fn envelope(request_id: &str, value: &RawValue) -> Result<Vec<u8>, OpError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Envelope<'a> {
        version: u32,
        request_id: &'a str,
        value: &'a RawValue,
    }
    serde_json::to_vec(&Envelope {
        version: 1,
        request_id,
        value,
    })
    .map_err(|_| OpError::Failed)
}

fn changelog_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(super::feeds::changelog(ctx, input))
}
fn nixos_release_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(super::feeds::nixos_release(ctx, input))
}

fn bridge_report_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(report(
        ctx.bridge_status.as_deref(),
        super::reports::Report::Bridge,
        input,
    ))
}
fn matrix_report_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(report(
        ctx.matrix_status.as_deref(),
        super::reports::Report::Matrix,
        input,
    ))
}
fn t3_restart_confirm_entry(
    _: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + 'static>> {
    Box::pin(t3_restart_confirm(input))
}
/// `t3code.t3_restart_confirm` (`ui/src/server/t3code.ts`): what the Restart
/// confirm says, from T3 Code's status file read now (`reports::t3`). The
/// file is the host path of the app's `T3CODE_STATUS_FILE`; none is a box
/// that mounts none, which is no reading. Node declares no input.
async fn t3_restart_confirm(value: Value) -> Reply {
    ignored(value);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| OpError::Failed)?
        .as_millis() as f64;
    let bytes = match absolute("DAEDALUS_T3CODE_STATUS_FILE") {
        Some(path) => read_bounded(&path, super::reports::MAX_FILE).await,
        None => None,
    };
    output(&super::reports::t3::restart_confirm(bytes.as_deref(), now))
}
/// `communications.bridge_report` and `communications.matrix_report`
/// (`ui/src/server/communications.ts`): the status file, read now. Node
/// declares no input, as for the time zones.
async fn report(
    path: Option<&std::path::Path>,
    which: super::reports::Report,
    value: Value,
) -> Reply {
    ignored(value);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| OpError::Failed)?
        .as_millis() as f64;
    super::reports::read(which, path, now).await
}

fn timezones_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(timezones(ctx, input))
}
/// `settings.timezones` (`app/src/core/settings/timezones.ts`): the zone
/// names of the tzdata the host publishes. Node reads the same file, through
/// its `/export` mount. Its fallback is the container's own tzdata; the
/// controller's is the host's, which is the file the export copies. Node
/// declares no input, and ignores what it is given; so does this.
async fn timezones(ctx: &Context, value: Value) -> Reply {
    ignored(value);
    let sources = ctx.export.iter().map(|dir| dir.join("zone.tab"));
    for path in sources.chain([ctx.zoneinfo.join("zone.tab")]) {
        if let Some(bytes) = read_bounded(&path, 1024 * 1024).await {
            return output(&parse_zone_tab(&String::from_utf8_lossy(&bytes)));
        }
    }
    output(&Vec::<String>::new())
}
pub(super) async fn read_bounded(path: &std::path::Path, limit: u64) -> Option<Vec<u8>> {
    let file = tokio::fs::File::open(path).await.ok()?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).await.ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}
/// `parseZoneTab` (`ui/src/lib/timezones.ts`), to the code unit: JavaScript's
/// `trim` (which strips U+FEFF and keeps U+0085, unlike `str::trim`) and its
/// UTF-16 sort.
pub(super) fn parse_zone_tab(body: &str) -> Vec<String> {
    let trim = |s: &str| {
        s.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
            .to_owned()
    };
    let mut names = HashSet::from(["UTC".to_owned()]);
    for line in body.split('\n') {
        if line.starts_with('#') {
            continue;
        }
        let name = trim(line.split('\t').nth(2).unwrap_or(""));
        if !name.is_empty() {
            names.insert(name);
        }
    }
    let mut names: Vec<_> = names.into_iter().collect();
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every browser operation has a handler, and no handler is for an
    /// operation the catalog lacks.
    #[test]
    fn every_browser_operation_has_a_handler() {
        use daedalus_controller_core::operations::{all, find};
        let without: Vec<&str> = all()
            .filter(|a| a.browser.is_some())
            .map(|a| a.id)
            .filter(|id| handler(id).is_none())
            .collect();
        assert!(without.is_empty(), "{without:?}");
        for (id, _) in HANDLERS {
            assert!(find(id).is_some_and(|a| a.browser.is_some()), "{id}");
        }
    }

    /// Expected values are Node's own: `fixtures/timezones.json` was written by
    /// running the real `parseZoneTab` over each fixture, decoded as
    /// `readTimezones` decodes it, and `JSON.stringify` of the reply `invoke`
    /// sends.
    #[tokio::test]
    async fn timezones_match_node() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/service/web/fixtures");
        let expected: Value =
            serde_json::from_slice(&std::fs::read(dir.join("timezones.json")).unwrap()).unwrap();
        for (name, path) in [
            ("zone.tab", "export/zone.tab"),
            ("zone-edge.tab", "zone-edge.tab"),
        ] {
            let body = std::fs::read(dir.join(path)).unwrap();
            let names = parse_zone_tab(&String::from_utf8_lossy(&body));
            assert_eq!(
                serde_json::to_value(&names).unwrap(),
                expected[name]["value"],
                "{name}"
            );
        }
        // The whole reply, through the handler: the export file first.
        let ctx = Context {
            export: Some(dir.join("export")),
            zoneinfo: dir.join("absent"),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        };
        let value = handler("settings.timezones").unwrap()(&ctx, Value::Null)
            .await
            .unwrap();
        let body = envelope(expected["requestId"].as_str().unwrap(), &value).unwrap();
        assert_eq!(
            String::from_utf8(body).unwrap(),
            expected["zone.tab"]["reply"].as_str().unwrap()
        );
        // Neither source: an empty list, as Node answers.
        let ctx = Context {
            export: None,
            zoneinfo: dir.join("absent"),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        };
        let value = handler("settings.timezones").unwrap()(&ctx, Value::Null)
            .await
            .unwrap();
        assert_eq!(value.get(), "[]");
        // The fallback when the export has not been published yet.
        let ctx = Context {
            export: Some(dir.join("absent")),
            zoneinfo: dir.join("export"),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        };
        let fallback = handler("settings.timezones").unwrap()(&ctx, Value::Null)
            .await
            .unwrap();
        assert_eq!(fallback.get(), expected["zone.tab"]["value"].to_string());
    }

    #[tokio::test]
    async fn invalid_input_is_told_apart_and_nothing_is_echoed() {
        let ctx = Context {
            export: None,
            zoneinfo: "/nonexistent".into(),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        };
        // A read that takes input refuses what is not it.
        let run = handler("updates.changelog").unwrap();
        for value in [
            serde_json::json!({"secret": "x"}),
            serde_json::json!("x"),
            serde_json::json!([]),
        ] {
            assert_eq!(run(&ctx, value).await.unwrap_err(), OpError::Invalid);
        }
        // One that takes none ignores what it is given, as Node does.
        let zones = handler("settings.timezones").unwrap();
        for value in [serde_json::json!({"secret": "x"}), serde_json::json!("x")] {
            assert!(zones(&ctx, value).await.is_ok());
        }
        assert_eq!(OpError::Invalid.status(), StatusCode::BAD_REQUEST);
        // The controller's words stay in the controller: its code is all that
        // reaches a page.
        let said = ApiError {
            code: ErrorCode::Unavailable,
            msg: "open /run/secrets/x: denied".into(),
            supported: None,
        };
        let told = OpError::from(said);
        assert_eq!(told.status(), StatusCode::SERVICE_UNAVAILABLE);
        for e in [
            OpError::Invalid,
            OpError::Refused,
            OpError::Missing,
            told,
            OpError::Failed,
        ] {
            assert!(!e.reason().contains('/') && e.reason().len() < 200);
        }
    }
}
