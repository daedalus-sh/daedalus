//! Every action of the control plane, each declared once.
//!
//! An action is one entry in a domain's list (`operations/<domain>.rs`):
//!
//! ```text
//! read("apps.get", Owner)                      its name, and who may use it
//!     .takes("{ name: string }")               what it takes, in TypeScript
//!     .answers("AppDetailData | null")         what it answers
//!     .browser("registry", "fetchApp")         where it is offered
//!     .ai(2, "One app: …", &[APP])
//! ```
//!
//! Its level is the word it starts with (D36), and there is no action without
//! one: `read` changes nothing; `write` changes something; `asks` deletes for
//! good, gives or takes somebody's access, handles a secret or stops the whole
//! server, so a person says yes to each use of it. A person at a screen just
//! did; an assistant has no way to ask yet and is refused. Each word asks who
//! may use the action too, so one nobody gave a role does not compile. A place
//! it does not name does not offer it: the browser, the phone (`.phone`), an AI
//! (`.ai`, `.game`), the command line (`.command`).
//!
//! What follows from the declaration and is written nowhere else:
//! - what an app may keep on its device (`.keep`): nothing it does not say;
//! - who is let in: `admits` in `agent/src/controller/admission.rs`, the one
//!   answer for a person, a device and a token;
//! - the tool lists an AI reads ([`tools`]);
//! - the browser's functions and their types (`ui/src/server/`), the tools
//!   Settings lists (`ui/src/server/mcp-tools.ts`) and the names the pages
//!   inside the phone's app may ask for (`PageAction.swift`), written by `tests/generated.rs`.
//!
//! What it runs is in the agent (`service/web/operations.rs`,
//! `service/web/mcp/tools.rs`); tests hold the two together. An AI's
//! arguments are its own (`app` where the browser says `name`), so a tool
//! carries its schema. The types name what `ui/src/lib/operation-types.ts`
//! exports.
use std::{collections::BTreeMap, sync::LazyLock};

mod apps;
mod builds;
mod claude;
mod health;
mod home;
mod machines;
mod modules;
mod parts;
mod people;
mod placing;
mod players;
mod providers;
mod runs;
mod site;
mod sources;
mod tools;
mod updates;
// The integrations' own, each in its folder of the catalog.
#[path = "../../../nix/modules/aoe/actions.rs"]
mod aoe;
#[path = "../../../nix/modules/league/actions.rs"]
mod league;

const DOMAINS: &[&[Action]] = &[
    apps::ACTIONS,
    builds::ACTIONS,
    claude::ACTIONS,
    health::ACTIONS,
    home::ACTIONS,
    machines::ACTIONS,
    modules::ACTIONS,
    parts::ACTIONS,
    people::ACTIONS,
    placing::ACTIONS,
    players::ACTIONS,
    providers::ACTIONS,
    runs::ACTIONS,
    site::ACTIONS,
    sources::ACTIONS,
    tools::ACTIONS,
    updates::ACTIONS,
    aoe::ACTIONS,
    league::ACTIONS,
];

/// The three levels, on the action itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Read,
    Write,
    /// A person says yes to each use of it.
    Ask,
}
impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Read => "reads",
            Self::Write => "changes",
            Self::Ask => "asks first",
        }
    }
}
/// Who may use an action. It proves nobody's identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Anyone, signed in or not.
    SignIn,
    /// A member, for their own profile.
    OwnProfile,
    Owner,
}
impl Access {
    pub fn label(self) -> &'static str {
        match self {
            Self::SignIn => "signin",
            Self::OwnProfile => "self",
            Self::Owner => "owner",
        }
    }
}

/// One action. Built by [`read`], [`write`] or [`asks`], never by hand.
#[derive(Debug)]
#[non_exhaustive]
pub struct Action {
    pub id: &'static str,
    pub who: Access,
    pub mode: Mode,
    /// Its answer is a secret: a person's alone, never the networkless
    /// reader's.
    pub secret: bool,
    /// TypeScript, empty when it takes nothing.
    pub takes: &'static str,
    pub answers: &'static str,
    /// The page's module and function.
    pub browser: Option<(&'static str, &'static str)>,
    /// The method and route under `/api/v1` of what the phone's app asks by
    /// itself, for the Watch (`service/web/phone.rs`).
    pub phone: Option<(&'static str, &'static str)>,
    pub ai: Option<Tool>,
    /// The command's words. No action has a command yet.
    pub command: Option<&'static str>,
    /// Whether an app may keep the last answer on its device, to show it when
    /// the server cannot be reached. Never, unless the action says so.
    pub kept: Option<Kept>,
}
/// What an app may keep of an action's answers. Not a secret's, nor logs,
/// messages, sessions, or anything that is good once.
#[derive(Clone, Copy, Debug)]
pub struct Kept {
    /// The inputs that decide it, joined by `/`; none when every answer may be.
    pub by: &'static [&'static str],
    /// The values it may be kept for.
    pub only: &'static [&'static str],
}
impl Kept {
    /// Whether the answer to this input may be kept.
    pub fn covers(&self, input: &serde_json::Value) -> bool {
        if self.by.is_empty() {
            return true;
        }
        let word = |name: &&str| match input.get(*name) {
            Some(serde_json::Value::String(s)) => Some(s.clone()),
            Some(serde_json::Value::Bool(b)) => Some(b.to_string()),
            _ => None,
        };
        let said: Option<Vec<String>> = self.by.iter().map(word).collect();
        said.is_some_and(|s| self.only.contains(&s.join("/").as_str()))
    }
}
/// An action as an AI is offered it.
#[derive(Debug)]
pub struct Tool {
    /// The endpoint that lists it.
    pub path: &'static str,
    /// Its place in that list, whose order clients already read.
    pub at: u8,
    title: Option<&'static str>,
    pub says: &'static str,
    args: &'static [Arg],
}
/// One argument of a tool: its name and its JSON schema.
#[derive(Debug)]
pub struct Arg {
    name: &'static str,
    schema: &'static str,
    needed: bool,
}

/// An action that changes nothing.
///
/// ```
/// use daedalus_controller_core::operations::{read, Access};
/// const LIST: daedalus_controller_core::operations::Action = read("apps.list", Access::Owner);
/// assert_eq!(LIST.who, Access::Owner);
/// ```
///
/// One nobody gave a role is no action:
///
/// ```compile_fail,E0061
/// use daedalus_controller_core::operations::{read, Access};
/// const LIST: daedalus_controller_core::operations::Action = read("apps.list");
/// ```
///
/// Nor can one be written around it, and so without a level:
///
/// ```compile_fail,E0639
/// use daedalus_controller_core::operations::{Access, Action, Mode};
/// let action = Action {
///     id: "apps.list", who: Access::Owner, mode: Mode::Read, secret: false, takes: "",
///     answers: "", browser: None, phone: None, ai: None, command: None, kept: None,
/// };
/// ```
pub const fn read(id: &'static str, who: Access) -> Action {
    Action {
        id,
        who,
        mode: Mode::Read,
        secret: false,
        takes: "",
        answers: "",
        browser: None,
        phone: None,
        ai: None,
        command: None,
        kept: None,
    }
}
/// An action that changes something.
pub const fn write(id: &'static str, who: Access) -> Action {
    Action {
        mode: Mode::Write,
        ..read(id, who)
    }
}
/// An action a person says yes to, each time.
pub const fn asks(id: &'static str, who: Access) -> Action {
    Action {
        mode: Mode::Ask,
        ..read(id, who)
    }
}
impl Action {
    pub const fn secret(mut self) -> Self {
        self.secret = true;
        self
    }
    pub const fn takes(mut self, types: &'static str) -> Self {
        self.takes = types;
        self
    }
    pub const fn answers(mut self, types: &'static str) -> Self {
        self.answers = types;
        self
    }
    pub const fn browser(mut self, module: &'static str, function: &'static str) -> Self {
        self.browser = Some((module, function));
        self
    }
    pub const fn phone(mut self, method: &'static str, route: &'static str) -> Self {
        self.phone = Some((method, route));
        self
    }
    pub const fn command(mut self, words: &'static str) -> Self {
        self.command = Some(words);
        self
    }
    /// An app may keep every answer.
    pub const fn keep(self) -> Self {
        self.keep_only(&[], &[])
    }
    /// An app may keep the answers whose inputs `by` are one of `only`.
    pub const fn keep_only(
        mut self,
        by: &'static [&'static str],
        only: &'static [&'static str],
    ) -> Self {
        self.kept = Some(Kept { by, only });
        self
    }
    /// A tool of `/mcp`.
    pub const fn ai(mut self, at: u8, says: &'static str, args: &'static [Arg]) -> Self {
        self.ai = Some(Tool {
            path: "/mcp",
            at,
            title: None,
            says,
            args,
        });
        self
    }
    /// A tool of a game's own endpoint.
    pub const fn game(
        mut self,
        path: &'static str,
        at: u8,
        title: &'static str,
        says: &'static str,
        args: &'static [Arg],
    ) -> Self {
        self.ai = Some(Tool {
            path,
            at,
            title: Some(title),
            says,
            args,
        });
        self
    }
}
const fn need(name: &'static str, schema: &'static str) -> Arg {
    Arg {
        name,
        schema,
        needed: true,
    }
}
const fn may(name: &'static str, schema: &'static str) -> Arg {
    Arg {
        name,
        schema,
        needed: false,
    }
}

static ALL: LazyLock<BTreeMap<&'static str, &'static Action>> = LazyLock::new(|| {
    DOMAINS
        .iter()
        .flat_map(|d| d.iter())
        .map(|a| (a.id, a))
        .collect()
});
/// Every action, by name.
pub fn all() -> impl Iterator<Item = &'static Action> {
    ALL.values().copied()
}
pub fn find(id: &str) -> Option<&'static Action> {
    ALL.get(id).copied()
}
/// The actions an AI is offered at `path`, in their order.
pub fn offered(path: &str) -> Vec<(&'static Action, &'static Tool)> {
    let mut list: Vec<_> = all()
        .filter_map(|a| Some((a, a.ai.as_ref().filter(|t| t.path == path)?)))
        .collect();
    list.sort_by_key(|(_, tool)| tool.at);
    list
}
/// The `tools` array of `path`, as `tools/list` answers it.
pub fn tools(path: &str) -> String {
    let each: Vec<String> = offered(path).iter().map(|(a, t)| t.json(a)).collect();
    format!("[{}]", each.join(","))
}
fn quote(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}
impl Tool {
    fn json(&self, action: &Action) -> String {
        let join = |each: Vec<String>| each.join(",");
        let properties = join(
            self.args
                .iter()
                .map(|a| format!("{}:{}", quote(a.name), a.schema))
                .collect(),
        );
        let needed: Vec<String> = self
            .args
            .iter()
            .filter(|a| a.needed)
            .map(|a| quote(a.name))
            .collect();
        let required = if needed.is_empty() {
            String::new()
        } else {
            format!(",\"required\":[{}]", join(needed))
        };
        let schema = format!(
            "{{\"$schema\":\"http://json-schema.org/draft-07/schema#\",\"type\":\"object\",\"properties\":{{{properties}}}{required}}}"
        );
        let (name, says) = (quote(action.id), quote(self.says));
        let reads = action.mode == Mode::Read;
        match self.title {
            None => {
                let destroys = if reads {
                    ""
                } else {
                    ",\"destructiveHint\":true"
                };
                format!(
                    "{{\"name\":{name},\"description\":{says},\"inputSchema\":{schema},\"annotations\":{{\"readOnlyHint\":{reads}{destroys},\"title\":{says}}},\"execution\":{{\"taskSupport\":\"forbidden\"}}}}"
                )
            }
            // A game's one write saves a name, and saving it again changes nothing.
            Some(title) => {
                let again = if reads {
                    ""
                } else {
                    ",\"destructiveHint\":false,\"idempotentHint\":true"
                };
                format!(
                    "{{\"name\":{name},\"title\":{},\"description\":{says},\"inputSchema\":{schema},\"annotations\":{{\"readOnlyHint\":{reads}{again},\"openWorldHint\":false}},\"execution\":{{\"taskSupport\":\"forbidden\"}}}}",
                    quote(title)
                )
            }
        }
    }
}

#[cfg(test)]
mod tests;
