//! Health (app/src/modules/health/data/): record is getbased's page alone;
//! pantry is the category's.
use super::super::operations::OpError;
use super::{empty_gap, o, pending_gap, Facts, Load, NULL};

pub(super) async fn load(f: &Facts, tab: &str) -> Load {
    match tab {
        // `loadPantry`: every reading `health.pantry.grocy`'s.
        "pantry" => {
            let mcp = f.image_tag_j("mcp-grocy");
            Ok(o(vec![
                ("version", NULL),
                ("releaseDate", NULL),
                ("gap", empty_gap()),
                ("missing", NULL),
                ("due", NULL),
                ("overdue", NULL),
                ("expired", NULL),
                ("inStock", NULL),
                ("chores", o(vec![("total", NULL), ("overdue", NULL)])),
                ("tasks", o(vec![("total", NULL), ("overdue", NULL)])),
                (
                    "mcp",
                    o(vec![("version", mcp.clone()), ("gap", pending_gap(mcp))]),
                ),
            ]))
        }
        _ => Err(OpError::Failed),
    }
}
