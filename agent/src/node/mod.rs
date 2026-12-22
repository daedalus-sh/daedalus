//! What a machine runs to be one of the box's: the link to the controller
//! (link.rs), its pairing (pair.rs), leaving the box (enroll.rs), its own tunnel
//! (tunnel/), the awake hold (power.rs), the settings it may ask for
//! (settings.rs), the providers it reads (providers/), santree's door
//! (santree.rs) and its own updates (update/).

// Leaving the box, and a tunnel of this machine's own (tunnel/).
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub mod enroll;
// League of Legends, read on loopback and pushed to the box (league/).
pub mod league;
// Age of Empires II recordings, read as the game writes them (aoe/).
pub mod aoe;
pub mod link;
pub mod pair;
// What each game reader looks at now, for the window (playing.rs).
pub mod playing;
pub mod power;
pub mod providers;
pub mod runners;
#[cfg(unix)]
pub mod santree;
pub mod settings;
// The machine's own WireGuard tunnel to the box (macOS and Linux: none on
// Windows in this version).
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub mod tunnel;
pub mod update;
