//! Database (app/src/modules/database/data/): both tabs are skeletons, every
//! reading the controller's (`database.postgres.*`, `database.garage.*`).
use super::super::operations::OpError;
use super::{arr, empty_gap, n, o, s, Facts, Load, NULL};

pub(super) async fn load(f: &Facts, tab: &str) -> Load {
    match tab {
        // `loadPostgres`.
        "postgres" => Ok(o(vec![
            ("metricsState", s("pending")),
            ("databases", arr()),
            (
                "totals",
                o(vec![
                    ("sizeBytes", n(0.0)),
                    ("connections", NULL),
                    ("maxConnections", NULL),
                    ("longestTxSeconds", NULL),
                    ("locks", NULL),
                    ("tempBytes", NULL),
                ]),
            ),
            ("version", NULL),
            ("gap", empty_gap()),
            ("up", NULL),
            ("mcp", NULL),
        ])),
        // `loadGarage`.
        "garage" => Ok(o(vec![
            ("metricsState", s("pending")),
            ("buckets", arr()),
            (
                "totals",
                o(vec![
                    ("bytes", n(0.0)),
                    ("objects", NULL),
                    ("diskAvail", NULL),
                    ("diskTotal", NULL),
                    ("requestsPerHour", NULL),
                    ("errorsPerHour", NULL),
                    ("erroredBlocks", NULL),
                    ("resyncQueue", NULL),
                ]),
            ),
            ("available", NULL),
            ("bucketsAge", NULL),
            ("version", NULL),
            ("gap", empty_gap()),
            ("s3Url", s(&f.base("s3").await)),
            ("consoleUrl", s(&f.base("garage").await)),
            (
                "console",
                o(vec![("version", NULL), ("gap", empty_gap()), ("up", NULL)]),
            ),
        ])),
        _ => Err(OpError::Failed),
    }
}
