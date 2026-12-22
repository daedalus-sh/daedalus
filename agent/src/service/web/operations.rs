//! The Rust handlers the web front may serve in place of Node, by operation
//! id. A handler only runs for an id the host moved to Rust
//! (`rust` in `site/dispatch.json`), and only after Node granted that very
//! request (authorize-only, `mod.rs`); or beside Node (`both`), after Node
//! served the request itself, to compare. It never authorizes anything.
//!
//! The browser must not be able to tell who answered: the reply is the bytes
//! `dispatch.ts` `invoke` writes (`Response.json({ version, requestId, value })`,
//! keys in that order), and every failure is its empty 500 — Node's validator
//! and handler throw into the same catch. A handler therefore returns its
//! value already serialized, so a typed output keeps Node's key order, and an
//! error carries no text: nothing from the input is echoed or logged.
use hyper::StatusCode;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{value::RawValue, Value};
use std::{collections::HashSet, future::Future, path::PathBuf, pin::Pin};
use tokio::io::AsyncReadExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OpError {
    /// The input is not the handler's type.
    Invalid,
    /// The handler could not produce its value.
    Failed,
}
impl OpError {
    pub(super) fn status(self) -> StatusCode {
        match self {
            Self::Invalid | Self::Failed => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}
pub(super) type Reply = Result<Box<RawValue>, OpError>;
pub(super) type Handler =
    for<'a> fn(&'a Context, Value) -> Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

/// What handlers may read, fixed when the server starts.
#[derive(Clone)]
pub(super) struct Context {
    /// `/run/daedalus-export`: the host's published files, the directory the
    /// app sees as `/export`.
    pub(super) export: Option<PathBuf>,
    /// The host's tzdata.
    pub(super) zoneinfo: PathBuf,
    /// The image labels snapshot (`/run/daedalus-images/labels.json`), the
    /// file the app reads as `IMAGE_LABELS_PATH`.
    pub(super) labels: Option<PathBuf>,
    /// The feed reader's socket, when the host runs one.
    pub(super) feeds: Option<PathBuf>,
    /// The status file Proton Mail Bridge's supervisor writes, as the host
    /// path of the file the app reads as `PROTON_BRIDGE_STATUS_FILE`.
    pub(super) bridge_status: Option<PathBuf>,
    /// The Matrix stack helper's, as the app's `MATRIX_STATUS_FILE`.
    pub(super) matrix_status: Option<PathBuf>,
}
impl Context {
    pub(super) fn configured() -> Self {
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

/// Every handler, by operation id. `catalog/rust-handlers.json` lists the
/// same ids (a test holds them equal): it is what `site/dispatch.json` is checked
/// against when the configuration evaluates.
const HANDLERS: &[(&str, Handler)] = &[
    // The deploy platform (card 6.8): beside Node, from the passive copy.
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
    // The login page's read: assignable only with the legacy sign-in off
    // (6.4.5; mod.rs `has_handler`, controller-core `rust_sign_in`).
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
        "claude.claude_code_update_status",
        super::mcp::browser::claude_status_entry,
    ),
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
    (
        "claude_code.update",
        super::mcp::browser::claude_code_update_entry,
    ),
    ("version.update", super::mcp::browser::version_update_entry),
    ("host.request_reboot", super::mcp::browser::reboot_entry),
    ("communications.bridge_report", bridge_report_entry),
    ("communications.matrix_report", matrix_report_entry),
    ("t3code.t3_restart_confirm", t3_restart_confirm_entry),
    ("claude.action", super::machines::claude_action_entry),
    ("league.history", super::machines::league_history_entry),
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
    (
        "providers.provider_notes",
        super::nodes::provider_notes_entry,
    ),
    ("nodes.box_providers", super::nodes::box_providers_entry),
    ("league.league_key", super::frames::league_key_entry),
    ("league.screen", super::frames::league_screen_entry),
    ("league.now", super::frames::league_now_entry),
    ("league.match", super::frames::league_match_entry),
    ("aoe.now", super::frames::aoe_now_entry),
    ("aoe.history", super::frames::aoe_history_entry),
    ("aoe.match", super::frames::aoe_match_entry),
    // The machine decisions, once Rust owns the machines (6.3.4): writes,
    // so `rust` only, and refused while the family is Node's.
    ("nodes.approve_node", super::machine_writes::approve_entry),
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
    ("aoe.name", super::machine_writes::aoe_name_entry),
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
    ("modules.tabs", super::tabs::tabs_entry),
    ("modules.page", super::module_page::page_entry),
    ("modules.action_preview", super::module_page::preview_entry),
    ("modules.action_run", super::module_page::run_entry),
    ("roles.list", super::infrastructure::roles_entry),
    ("accounts.list", super::infrastructure::accounts_entry),
    ("network.effective", super::connectivity::effective_entry),
    // The catalog and Settings › Features (wave 6.6.6).
    ("catalog.list", super::infrastructure::catalog::list_entry),
    ("setup.steps", super::infrastructure::catalog::steps_entry),
    ("placement.get", super::nodes::placement::get_entry),
    ("placement.assign", super::nodes::placement::assign_entry),
    (
        "placement.withdraw",
        super::nodes::placement::withdraw_entry,
    ),
    // The doors the app answered last (stream G, 2026-12-21): site/doors.rs,
    // site/enroll.rs, site/network_edit.rs and the module page's dots.
    ("enroll.confirm_enroll", super::site::confirm_enroll_entry),
    ("enroll.enroll_page", super::site::enroll_page_entry),
    ("modules.probe_health", super::site::probe_health_entry),
    ("network.draft", super::site::network_draft_entry),
    (
        "network.save_network_edit",
        super::site::save_network_edit_entry,
    ),
    ("nodes.add_phone", super::site::add_phone_entry),
    ("registry.images_tab", super::site::images_tab_entry),
    ("registry.packages_tab", super::site::packages_tab_entry),
    (
        "settings.test_oidc_issuer",
        super::site::test_oidc_issuer_entry,
    ),
    ("t3code.restart_t3_code", super::site::restart_t3_code_entry),
    ("tab_status.tab_status", super::site::tab_status_entry),
    // Settings › Profile (stream L, 2026-12-21): the signed-in person's linked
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

pub(super) fn handler(id: &str) -> Option<Handler> {
    HANDLERS.iter().find(|(key, _)| *key == id).map(|(_, h)| *h)
}

/// The input as the handler's type. The serde error is dropped: it can quote
/// the input.
/// The input of a read Node declares none for: its handler never reads
/// what it is given (callers send things), so neither does this one.
pub(super) fn ignored(_: Value) {}
pub(super) fn input<T: DeserializeOwned>(value: Value) -> Result<T, OpError> {
    serde_json::from_value(value).map_err(|_| OpError::Invalid)
}
pub(super) fn output<T: Serialize>(value: &T) -> Reply {
    serde_json::value::to_raw_value(value).map_err(|_| OpError::Failed)
}
/// The success body, byte for byte what Node writes.
pub(super) fn envelope(request_id: &str, value: &RawValue) -> Result<Vec<u8>, OpError> {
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

/// `both`: Node's reply, as it went to the browser, against the reply the
/// handler makes for the same request. Byte for byte, since the Rust reply
/// must be indistinguishable. Only this word is ever logged.
pub(super) fn verdict(id: &str, legacy: &[u8], request_id: &str, rust: Reply) -> &'static str {
    match rust.and_then(|value| envelope(request_id, &value)) {
        Ok(body)
            if (!HASHED.contains(&id) && body == legacy)
                || hashed_equal(id, &body, legacy)
                || on_their_clocks(id, &body, legacy)
                || in_host_words(id, &body, legacy)
                || super::deploy::sites::status_rows_in_any_order(id, &body, legacy)
                || super::machines::own_fields(id, &body, legacy)
                || super::nodes::own_fields(id, &body, legacy) =>
        {
            "match"
        }
        Ok(_) => "mismatch",
        Err(OpError::Invalid) => "rust-refused-input",
        Err(OpError::Failed) => "rust-failed",
    }
}
/// The operations whose value is a secret's: their two replies are compared
/// as sha256 digests, so no value is held beside the other past the hash.
const HASHED: &[&str] = &["apps.variable_reveal"];

fn hashed_equal(id: &str, body: &[u8], legacy: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    HASHED.contains(&id) && Sha256::digest(body) == Sha256::digest(legacy)
}
/// Fields of an operation's value that are each side's own clock when it
/// answered (`updates.nixos_release`'s `checkedAt`: Node's `new Date()`, the
/// feed reader's `now`): two separate reads a moment apart never agree to the
/// millisecond.
const CLOCKS: &[(&str, &str)] = &[("updates.nixos_release", "checkedAt")];
/// How far apart two clock readings of one request may be: Node's is taken
/// as its handler starts, the handler's after Node replied, within the
/// comparison's ten seconds.
pub(super) const CLOCK_SKEW_MS: i64 = 30_000;

/// Fields that are a root verb's own words (a `RootAnswer`'s `detail`: the unit's
/// last line), which no plan can know. The plan (deploy/writes.rs)
/// answers the verb as run, with no words; the comparison takes Node's words
/// for them and compares everything else, the outcome included, as sent.
const HOST_WORDS: &[(&str, &str)] = &[
    ("deploy.trigger", "detail"),
    ("registry.clone_workspace", "detail"),
    ("registry.remove_app_secret", "detail"),
    ("registry.run_task_now", "detail"),
    ("registry.set_app_secret", "detail"),
];

fn in_host_words(id: &str, rust: &[u8], legacy: &[u8]) -> bool {
    let Some((_, field)) = HOST_WORDS.iter().find(|(op, _)| *op == id) else {
        return false;
    };
    let Ok(theirs) = serde_json::from_slice::<Value>(legacy) else {
        return false;
    };
    let Some(Ok(words)) = theirs["value"][field].as_str().map(serde_json::to_string) else {
        return false;
    };
    let from = format!("\"{field}\":\"\"");
    let mut body = rust.to_vec();
    let Some(at) = body.windows(from.len()).position(|w| w == from.as_bytes()) else {
        return false;
    };
    body.splice(
        at..at + from.len(),
        format!("\"{field}\":{words}").into_bytes(),
    );
    body == legacy
}

/// The handler's body with each clock field of `id` set to Node's reading,
/// when both are timestamps within `CLOCK_SKEW_MS`, is Node's byte for byte.
/// Everything else, key order included, is still compared as sent.
fn on_their_clocks(id: &str, rust: &[u8], legacy: &[u8]) -> bool {
    let fields: Vec<&str> = CLOCKS
        .iter()
        .filter(|(op, _)| *op == id)
        .map(|(_, field)| *field)
        .collect();
    if fields.is_empty() {
        return false;
    }
    let (Ok(ours), Ok(theirs)) = (
        serde_json::from_slice::<Value>(rust),
        serde_json::from_slice::<Value>(legacy),
    ) else {
        return false;
    };
    let mut body = rust.to_vec();
    for field in fields {
        let (Some(a), Some(b)) = (
            ours["value"][field].as_str(),
            theirs["value"][field].as_str(),
        ) else {
            return false;
        };
        let (Ok(at), Ok(bt)) = (
            chrono::DateTime::parse_from_rfc3339(a),
            chrono::DateTime::parse_from_rfc3339(b),
        ) else {
            return false;
        };
        if (at - bt).num_milliseconds().abs() > CLOCK_SKEW_MS {
            return false;
        }
        // Both are plain timestamps: serialized as written, no escapes.
        let from = format!("\"{field}\":\"{a}\"");
        let to = format!("\"{field}\":\"{b}\"");
        let Some(at) = body.windows(from.len()).position(|w| w == from.as_bytes()) else {
            return false;
        };
        body.splice(at..at + from.len(), to.bytes());
    }
    body == legacy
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
/// `t3code.t3_restart_confirm` (`app/src/server/t3code.ts`): what the Restart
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
/// (`app/src/server/communications.ts`): the status file, read now. Node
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
/// `parseZoneTab` (`app/src/lib/timezones.ts`), to the code unit: JavaScript's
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

/// The most places a mismatch line names.
const DIFFERENCES: usize = 6;
/// Where a mismatched pair parts, as paths below the envelope
/// (`value.machines[2].sync`, `value (key order)`), at most `DIFFERENCES`
/// of them: key names, indices and kinds only, never a value, so the log can
/// say where without saying what. All of them, not the first: a field the
/// operation's own masking forgives may come before the one that failed.
pub(super) fn differences(rust: &[u8], legacy: &[u8]) -> String {
    use super::reports::parse;
    let side = |b: &[u8]| std::str::from_utf8(b).ok().and_then(parse);
    let (Some(a), Some(b)) = (side(rust), side(legacy)) else {
        return "a body is no JSON".into();
    };
    let mut found = Vec::new();
    walk(&a, &b, "", &mut found);
    if found.is_empty() {
        return "none once parsed (spacing or number form)".into();
    }
    found.join(", ")
}
fn walk(a: &super::reports::J, b: &super::reports::J, at: &str, found: &mut Vec<String>) {
    use super::reports::J;
    if found.len() >= DIFFERENCES {
        return;
    }
    let here = || {
        if at.is_empty() {
            "the body".to_owned()
        } else {
            at.to_owned()
        }
    };
    let kind = |v: &J| match v {
        J::Null => "null",
        J::Bool(_) => "boolean",
        J::Num(_) => "number",
        J::Str(_) => "string",
        J::Arr(_) => "array",
        J::Obj(_) => "object",
    };
    match (a, b) {
        (J::Obj(x), J::Obj(y)) => {
            let path = |k: &[u16]| {
                let name = String::from_utf16_lossy(k);
                if at.is_empty() {
                    name
                } else {
                    format!("{at}.{name}")
                }
            };
            for (k, v) in x {
                match y.iter().find(|(l, _)| l == k) {
                    Some((_, w)) => walk(v, w, &path(k), found),
                    None => found.push(format!("{} (Rust only)", path(k))),
                }
            }
            for (k, _) in y.iter().filter(|(k, _)| !x.iter().any(|(l, _)| l == k)) {
                found.push(format!("{} (Node only)", path(k)));
            }
            let shared = |m: &[(Vec<u16>, J)], o: &[(Vec<u16>, J)]| {
                m.iter()
                    .filter(|(k, _)| o.iter().any(|(l, _)| l == k))
                    .map(|(k, _)| k.clone())
                    .collect::<Vec<_>>()
            };
            if shared(x, y) != shared(y, x) {
                found.push(format!("{} (key order)", here()));
            }
        }
        (J::Arr(x), J::Arr(y)) => {
            for (i, (v, w)) in x.iter().zip(y).enumerate() {
                walk(v, w, &format!("{at}[{i}]"), found);
            }
            if x.len() != y.len() {
                found.push(format!(
                    "{} (length {} vs Node's {})",
                    here(),
                    x.len(),
                    y.len()
                ));
            }
        }
        _ if a == b => {}
        _ if kind(a) != kind(b) => {
            found.push(format!("{} ({} vs Node's {})", here(), kind(a), kind(b)));
        }
        _ => found.push(here()),
    }
    found.truncate(DIFFERENCES);
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_controller_core::operations::RUST_HANDLERS;

    #[test]
    fn registry_matches_the_exported_list() {
        let exported: Vec<String> = serde_json::from_str(RUST_HANDLERS).unwrap();
        let ids: Vec<_> = HANDLERS.iter().map(|(id, _)| id.to_string()).collect();
        assert_eq!(ids, exported);
        assert!(handler("apply").is_some());
        assert!(handler("site.site_commit").is_none());
    }

    /// Expected values are Node's own: `fixtures/timezones.json` is written by
    /// running the real `parseZoneTab` over each fixture, decoded as
    /// `readTimezones` decodes it, and `JSON.stringify` of the reply `invoke`
    /// sends: `fixtures/timezones.sh` writes it.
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

    #[test]
    fn comparison_is_byte_for_byte() {
        let value = || output(&["UTC"]);
        let node = br#"{"version":1,"requestId":"r","value":["UTC"]}"#;
        let id = "settings.timezones";
        assert_eq!(verdict(id, node, "r", value()), "match");
        assert_eq!(verdict(id, node, "other", value()), "mismatch");
        // Same value, another key order: the browser could tell them apart.
        let reordered = br#"{"requestId":"r","version":1,"value":["UTC"]}"#;
        assert_eq!(verdict(id, reordered, "r", value()), "mismatch");
        assert_eq!(
            verdict(id, node, "r", Err(OpError::Invalid)),
            "rust-refused-input"
        );
        assert_eq!(verdict(id, node, "r", Err(OpError::Failed)), "rust-failed");
    }

    #[test]
    fn a_mismatch_says_where_and_never_what() {
        let rust = br#"{"value":{"a":[1,2],"b":"secret-r","c":null,"r":1,"o":{"x":1,"y":2}}}"#;
        let node = br#"{"value":{"a":[1,3,4],"b":"secret-n","c":"s","n":1,"o":{"y":2,"x":1}}}"#;
        let at = differences(rust, node);
        assert_eq!(
            at,
            "value.a[1], value.a (length 2 vs Node's 3), value.b, \
             value.c (null vs Node's string), value.r (Rust only), value.o (key order)"
        );
        assert!(!at.contains("secret"));
        assert_eq!(
            differences(br#"{"a":1.0}"#, br#"{"a":1}"#),
            "none once parsed (spacing or number form)"
        );
        assert_eq!(differences(b"{", b"{}"), "a body is no JSON");
    }

    #[test]
    fn clock_fields_are_each_sides_own() {
        let id = "updates.nixos_release";
        let rust = |at: &str, note: &str| {
            Ok(RawValue::from_string(format!(
                r#"{{"checkedAt":"{at}","running":null,"note":"{note}"}}"#
            ))
            .unwrap())
        };
        let node = br#"{"version":1,"requestId":"r","value":{"checkedAt":"2026-12-17T17:34:01.507Z","running":null,"note":"x"}}"#;
        assert_eq!(
            verdict(id, node, "r", rust("2026-12-17T17:34:09.912Z", "x")),
            "match"
        );
        // Another field differs: still a mismatch.
        assert_eq!(
            verdict(id, node, "r", rust("2026-12-17T17:34:09.912Z", "y")),
            "mismatch"
        );
        // Readings too far apart, or not a time.
        assert_eq!(
            verdict(id, node, "r", rust("2026-12-17T17:40:01.507Z", "x")),
            "mismatch"
        );
        assert_eq!(verdict(id, node, "r", rust("soon", "x")), "mismatch");
        // Another operation has no clock field.
        assert_eq!(
            verdict(
                "updates.changelog",
                node,
                "r",
                rust("2026-12-17T17:34:09.912Z", "x")
            ),
            "mismatch"
        );
    }

    #[tokio::test]
    async fn invalid_input_is_an_opaque_failure() {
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
        assert_eq!(OpError::Invalid.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
