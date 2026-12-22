//! The controller: the agent on the box, built with the `controller`
//! feature (a node's binary carries none of this). The app's door (controller/api/),
//! the listener and registry of the machines' links (link/) under keys it
//! can rotate (rotation.rs), the session host it follows
//! (session_host.rs), the relay to the root helper and the helper itself
//! (root/), and the metrics page Prometheus scrapes (metrics_page.rs).

#[cfg(target_os = "linux")]
pub mod access_repair;
pub mod actions_watched;
pub(crate) mod admission;
pub mod api;
pub mod apply_run;
#[cfg(target_os = "linux")]
pub mod authority;
pub mod console_code;
pub mod decisions;
pub mod enrollment;
#[cfg(target_os = "linux")]
pub mod first_start;
pub mod image_update;
pub mod link;
pub mod machines;
#[cfg(target_os = "linux")]
pub mod mcp_reseal;
pub mod metrics_page;
pub mod nixos_runner;
pub mod providers;
pub mod root;
pub mod roster;
pub mod rotation;
pub mod session_host;
#[cfg(target_os = "linux")]
pub mod vpn;
