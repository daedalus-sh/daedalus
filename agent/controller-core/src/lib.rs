//! Portable installation policy. Role selection is separate from site
//! authority. Only an eligible host can request controller activation.
#![forbid(unsafe_code)]

mod unsupported;
pub use unsupported::Unsupported;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Roles {
    Node,
    Controller,
    Both,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Supervisor {
    Node,
    Controller,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Updater {
    Host,
    Agent,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub join: bool,
    pub create: bool,
    pub local_supervisor: Supervisor,
    pub updater: Updater,
}

impl Roles {
    /// Do not silently drop an unsupported role. A rejected request leaves
    /// the existing installation and its enrollment unchanged.
    pub fn plan(self, controller_supported: bool, host_managed: bool) -> Option<Plan> {
        let create = self != Self::Node;
        if create && !controller_supported {
            return None;
        }
        let join = self != Self::Controller;
        Some(Plan {
            join,
            create,
            local_supervisor: if join {
                Supervisor::Node
            } else {
                Supervisor::Controller
            },
            updater: if host_managed {
                Updater::Host
            } else {
                Updater::Agent
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn role_matrix_has_one_supervisor_and_one_update_owner() {
        for managed in [false, true] {
            for role in [Roles::Node, Roles::Controller, Roles::Both] {
                let plan = role.plan(true, managed).unwrap();
                assert_eq!(plan.updater == Updater::Host, managed);
                assert_eq!(plan.local_supervisor == Supervisor::Node, plan.join);
                assert_eq!(
                    (plan.create, plan.join),
                    match role {
                        Roles::Controller => (true, false),
                        Roles::Node => (false, true),
                        Roles::Both => (true, true),
                    }
                );
                assert_eq!(role.plan(false, managed).is_some(), role == Roles::Node);
            }
        }
    }
}

pub mod apply;
pub mod games;
pub mod gateway;
pub mod litellm;
pub mod nodes_file;
pub mod operations;
pub mod render;
pub mod runners;
pub mod site_modules;
pub mod vault;
