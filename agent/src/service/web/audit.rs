//! One line in the server's log for each thing asked: who, through which group
//! of tools (or a screen, or a paired device), what, its level, how it went,
//! how long it took and how much came back. Never what was sent or answered,
//! which may be private.
//!
//! Every call of an assistant is written, reads too. A person or a device is
//! written when it changes something: the pages read all the time.
use daedalus_controller_core::operations::Action;
use std::time::Duration;

pub(super) struct Asked<'a> {
    /// A person's name, `node:<device>`, or `mcp:<token>`.
    pub(super) who: &'a str,
    /// `screen`, `device`, or the group (`mcp::group`).
    pub(super) through: &'a str,
    pub(super) action: &'a Action,
    pub(super) went: bool,
    pub(super) took: Duration,
    /// None when the answer does not say its size.
    pub(super) bytes: Option<u64>,
}

pub(super) fn asked(a: &Asked<'_>) {
    tracing::info!("{}", line(a));
}
fn line(a: &Asked<'_>) -> String {
    // A token's or a device's name is free text: in quotes, on one line.
    let who: String = a
        .who
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let bytes = a.bytes.map_or(String::new(), |b| format!(" bytes={b}"));
    format!(
        "[asked] who={who:?} through={} action={} level={:?} went={} ms={}{bytes}",
        a.through,
        a.action.id,
        a.action.mode.label(),
        if a.went { "well" } else { "badly" },
        a.took.as_millis(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_controller_core::operations::find;

    #[test]
    fn a_line_says_who_through_what_and_how_it_went() {
        let ask = |who, went, bytes| {
            line(&Asked {
                who,
                through: "server",
                action: find("apps.list").unwrap(),
                went,
                took: Duration::from_millis(12),
                bytes,
            })
        };
        assert_eq!(
            ask("mcp:laptop", true, Some(40)),
            r#"[asked] who="mcp:laptop" through=server action=apps.list level="reads" went=well ms=12 bytes=40"#
        );
        // A name cannot write a second line, nor end its own field.
        assert_eq!(
            ask("node:a\n\" level=x", false, None),
            r#"[asked] who="node:a \" level=x" through=server action=apps.list level="reads" went=badly ms=12"#
        );
    }
}
