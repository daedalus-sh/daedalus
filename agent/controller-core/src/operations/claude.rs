use super::{read, write, Access::Owner, Action};

pub(super) const ACTIONS: &[Action] = &[
    // How one verb request went — or null while the roster does not list it yet.
    read("claude.action", Owner)
        .takes("{ node?: string | null; request: string }")
        .answers("ActionOutcome | null")
        .browser("claude", "fetchClaudeActionFn")
        .phone("GET", "/claude/action"),
    // The Claude page for one node: its row and its live status page.
    read("claude.node_claude", Owner)
        .takes("{ id: string }")
        .answers("NodeClaudeData | null")
        .browser("claude", "fetchNodeClaudeFn"),
    // Restart the Remote Control server: queued for its session, answered at once.
    write("claude.restart", Owner)
        .answers("Methods['claude.restart'][1]")
        .browser("claude", "restartClaudeFn")
        .phone("POST", "/claude/restart"),
    // One verb on one Claude Code session — `resume`, `stop` or `remove` — on the box
    // (`node` null) or on a machine.
    write("claude.session", Owner)
        .takes("{ node?: string | null; action: SessionAction; session: string }")
        .answers("Methods['claude.session'][1] | Methods['nodes.claude_session'][1]")
        .browser("claude", "claudeSessionFn")
        .phone("POST", "/claude/session"),
    read("claude.state", Owner).phone("GET", "/claude"),
];
