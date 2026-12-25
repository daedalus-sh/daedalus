//! What the server may ask of a machine over the link, as one list for both
//! ends: the controller sends a request only as one of these
//! (controller/link/registry.rs), and the machine says for each what its
//! `allow` must name (node/link.rs `Asked::needs`). A new one does not compile
//! until both have an answer.

use super::wire::name;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Rotate,
    Command,
    ClaudeSession,
    ProviderModel,
    ProviderInstall,
    ProviderPower,
    RunnerStart,
    RunnerStop,
    ToolUpdate,
    Integration,
    Inventory,
}

impl Asked {
    /// In the enum's order; the test holds it to every variant.
    pub(crate) const ALL: [Asked; 11] = [
        Asked::Rotate,
        Asked::Command,
        Asked::ClaudeSession,
        Asked::ProviderModel,
        Asked::ProviderInstall,
        Asked::ProviderPower,
        Asked::RunnerStart,
        Asked::RunnerStop,
        Asked::ToolUpdate,
        Asked::Integration,
        Asked::Inventory,
    ];

    /// The link method.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Asked::Rotate => name::ROTATE,
            Asked::Command => name::COMMAND,
            Asked::ClaudeSession => name::CLAUDE_SESSION,
            Asked::ProviderModel => name::PROVIDER_MODEL,
            Asked::ProviderInstall => name::PROVIDER_INSTALL,
            Asked::ProviderPower => name::PROVIDER_POWER,
            Asked::RunnerStart => name::RUNNER_START,
            Asked::RunnerStop => name::RUNNER_STOP,
            Asked::ToolUpdate => name::TOOL_UPDATE,
            Asked::Integration => name::INTEGRATION,
            Asked::Inventory => name::INVENTORY,
        }
    }

    pub(crate) fn parse(m: &str) -> Option<Asked> {
        Asked::ALL.into_iter().find(|a| a.name() == m)
    }

    /// The request as a line of the link. A machine alone sends none.
    #[cfg(feature = "controller")]
    pub(crate) fn line(self, id: u64, params: &impl serde::Serialize) -> String {
        super::wire::request(id, self.name(), params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_holds_every_request() {
        // The last variant's number: one added after it moves this, and one
        // missing from ALL breaks the order.
        for (i, a) in Asked::ALL.into_iter().enumerate() {
            assert_eq!(a as usize, i);
            assert_eq!(Asked::parse(a.name()), Some(a));
        }
        assert_eq!(Asked::ALL.len(), Asked::Inventory as usize + 1);
    }
}
