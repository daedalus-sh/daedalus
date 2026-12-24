//! May this caller use this action? The one answer, for every client: a
//! browser, a device, an AI. Who the caller is was proven before, by its own
//! door.
use daedalus_controller_core::operations::{Access, Action, Mode};
use daedalus_people::{permits, Role};
use daedalus_store::ownership::enrollment::grants::devices::Level;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Caller {
    /// Nobody signed in.
    Stranger,
    /// A signed-in person, in a browser.
    Person(Role),
    /// The networkless browser that looks at the pages (`service/web/sole.rs`).
    Reader,
    /// A paired device, a phone or a computer's app: its person's role, and
    /// the level an owner gave it. It has the phone's actions and the pages'.
    Device { role: Role, level: Option<Level> },
    /// An AI's token, at the address of one group of tools: it reaches that
    /// group's and no other's.
    Token { group: &'static str, writes: bool },
}

pub(crate) fn admits(action: &Action, caller: Caller) -> bool {
    let reads = action.mode == Mode::Read;
    match caller {
        Caller::Stranger => action.browser.is_some() && action.who == Access::SignIn,
        Caller::Person(role) => action.browser.is_some() && permits(role, action.who),
        Caller::Reader => action.browser.is_some() && reads && !action.secret,
        Caller::Device { role, level } => {
            (action.phone.is_some() || action.browser.is_some())
                && permits(role, action.who)
                && match level {
                    Some(Level::Act) => true,
                    Some(Level::Look) => reads && !action.secret,
                    None => false,
                }
        }
        // An assistant has no way to ask a person yet, so what asks first is
        // refused to it whatever its token may do.
        Caller::Token { group, writes } => {
            action.ai.as_ref().is_some_and(|t| t.path == group)
                && match action.mode {
                    Mode::Read => true,
                    Mode::Write => writes,
                    Mode::Ask => false,
                }
        }
    }
}
