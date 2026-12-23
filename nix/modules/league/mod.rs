//! League of Legends, as one integration: compiled into the agent by its
//! line in agent/src/integrations/mod.rs.
//!
//! - `module.json`: its manifest. `wire.rs`: the body of its messages.
//! - `machine/`: the reader of the client's and the game's own APIs.
//! - `controller/`: what the box keeps, reads and answers.
//! - `actions.rs`, `datasets.rs`: its actions and the public item list it
//!   reads, compiled into controller-core and the edge the same way.
//! - `page/`: its page.

#[cfg(feature = "controller")]
pub mod controller;
pub mod machine;
pub mod wire;

pub static INTEGRATION: crate::integrations::Integration = crate::integrations::Integration {
    id: "league",
    manifest: include_str!("module.json"),
    reader: machine::READER,
    #[cfg(feature = "controller")]
    controller: controller::PART,
};
