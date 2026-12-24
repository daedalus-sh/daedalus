//! The link, as the agent holds it: the protocol, its transport, trust and
//! limits are the shared crate's (core/src/link/mod.rs has the description);
//! here are the keys the service follows (`LinkKeys`). The machine's side of the conversation is
//! node/link.rs, the controller's controller/link/.

pub use daedalus_core::link::*;

pub(crate) mod asked;
pub mod wire;

/// config.toml's two link keys as the service holds them (shared/link.rs
/// `LinkHub::keys`): read at start, read again when the machine is paired
/// while running (pair.rs `reload`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkKeys {
    pub pin: Option<String>,
    pub address: Option<String>,
}

impl LinkKeys {
    pub fn of(cfg: &crate::core::config::Config) -> Self {
        Self {
            pin: cfg.controller_pin.clone(),
            address: cfg.controller_address.clone(),
        }
    }

    /// The keys in the config.toml at `path` (an absent file names none).
    pub fn load(path: &std::path::Path) -> anyhow::Result<Self> {
        Ok(Self::of(&crate::core::config::load_at(path)?))
    }

    /// Whether a pin is set at all (a pin that does not parse is still one:
    /// the link says what is wrong with it).
    pub fn paired(&self) -> bool {
        self.pin.as_deref().is_some_and(|p| !p.trim().is_empty())
    }
}
