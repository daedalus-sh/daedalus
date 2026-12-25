use super::{may, need, read, write, Access::Owner, Action};

// The home's tools (Computers › Tools): one list, the same versions on every
// computer. A change names a tool, a version and a computer; where a tool
// comes from is in its file, never here.
pub(super) const ACTIONS: &[Action] = &[
    read("tools.page", Owner)
        .answers("ToolsPage")
        .browser("tools", "fetchTools"),
    read("tools.update_status", Owner)
        .answers("ToolsUpdateStatus")
        .browser("tools", "fetchToolsUpdateStatus"),
    // New versions, the ones before, a computer more or less.
    write("tools.change", Owner)
        .takes("ToolsChange")
        .answers("PinOutcome")
        .browser("tools", "changeToolsFn"),
    // A copy Daedalus did not install, with the installer it came from.
    write("tools.update_copy", Owner)
        .takes("{ computer: string; tool: string; path: string }")
        .answers("ToolCopyOutcome")
        .browser("tools", "updateToolCopyFn"),
    write("tools.update", Owner).ai(
        40,
        "Move one tool (Claude Code, Codex, T3 Code…) to a version on every computer that has it from the home's list, the same run as Computers › Tools.",
        &[
            need("tool", r#"{"type":"string","minLength":1,"description":"The tool's id, as tools.list names it."}"#),
            may("version", r#"{"description":"Omit for its newest version. An older one takes it back.","type":"string"}"#),
        ],
    ),
    read("tools.list", Owner).ai(
        41,
        "The home's tools: the version on the list, the newest, and every copy found on each computer, with who can update it.",
        &[],
    ),
];
