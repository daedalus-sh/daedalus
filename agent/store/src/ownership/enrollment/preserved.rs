//! What is left of the devices from before the signed grants: the tunnel each
//! had, withdrawn once. Only a test makes such rows (`staging.rs`).
use super::*;

pub mod bindings;

#[cfg(all(test, target_os = "linux"))]
mod tests;
