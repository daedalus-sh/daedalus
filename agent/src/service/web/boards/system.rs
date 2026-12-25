//! System (ui/src/modules/system/data/): the host snapshot's tabs, and the
//! vitals the controller's metric selections fill (`host`, `memory`,
//! `disks`, `build`). Without its selection a vitals tab would query
//! Prometheus from Node: that fails closed here.
use super::super::machines::call;
use super::super::operations::OpError;
use super::super::reports::{self, J};
use super::{arr, b, field, items, n, num, o, s, text, Facts, Load, NULL};
use crate::api::wire::ApiRequest;

pub(super) async fn load(f: &Facts, tab: &str) -> Load {
    match tab {
        "host" => host(f).await,
        "memory" => memory(f).await,
        "disks" => disks(f).await,
        "pools" => Ok(pools(&f.host_facts().await)),
        "build" => build(f).await,
        "board" => Ok(board(&f.host_facts().await)),
        "backups" => Ok(backups(&f.host_facts().await)),
        "updates" => super::updates::load(f).await,
        "claude" => super::tools::claude().await,
        "shotter" => super::tools::shotter_tab(f).await,
        "t3code" => super::tools::t3code(f).await,
        _ => Err(OpError::Failed),
    }
}

/// `loadHost` under its selection: the snapshot's fields and the
/// controller's own report (`loadController`).
async fn host(f: &Facts) -> Load {
    if !f.selected.is("host") {
        return Err(OpError::Failed);
    }
    let facts = f.host_facts().await;
    let failed: Vec<J> = items(field(&facts, "failedUnits"))
        .iter()
        .map(|u| {
            o(vec![
                ("unit", field(u, "unit").cloned().unwrap_or(NULL)),
                (
                    "description",
                    field(u, "description").cloned().unwrap_or(NULL),
                ),
                ("subState", field(u, "subState").cloned().unwrap_or(NULL)),
            ])
        })
        .collect();
    Ok(o(vec![
        ("metricsState", s("pending")),
        ("cpuPct", NULL),
        ("cpuSpark", arr()),
        ("cores", NULL),
        ("load", o(vec![("m1", NULL), ("m5", NULL), ("m15", NULL)])),
        ("uptimeSeconds", NULL),
        ("temps", arr()),
        (
            "pressure",
            o(vec![("cpu", NULL), ("io", NULL), ("memory", NULL)]),
        ),
        ("containers", o(vec![("total", NULL), ("down", arr())])),
        ("failedUnits", NULL),
        ("kernel", field(&facts, "kernel").cloned().unwrap_or(NULL)),
        ("failedUnitsList", J::Arr(failed)),
        (
            "generations",
            field(&facts, "generations").cloned().unwrap_or(arr()),
        ),
        ("controller", controller().await?),
    ]))
}

/// `loadController` (controller.ts): `system.info`, and `claude.status` when
/// the controller offers Remote Control.
async fn controller() -> Load {
    let info = match call(ApiRequest::SystemInfo).await? {
        Ok(raw) => reports::parse(raw.get()).ok_or(OpError::Failed)?,
        Err(e) => {
            return Ok(o(vec![("reachable", b(false)), ("error", s(&e.msg))]));
        }
    };
    let capabilities = field(&info, "capabilities").cloned().unwrap_or(arr());
    let remote = items(Some(&capabilities))
        .iter()
        .any(|c| text(Some(c)).as_deref() == Some("claude.remote_control"));
    let claude = if remote {
        match call(ApiRequest::ClaudeStatus).await {
            Ok(Ok(raw)) => reports::parse(raw.get()),
            _ => None,
        }
    } else {
        None
    };
    let at = |k: &str| field(&info, k).cloned().unwrap_or(NULL);
    Ok(o(vec![
        ("reachable", b(true)),
        ("version", at("version")),
        ("holds", at("holds")),
        ("api", at("api")),
        ("uptimeSecs", at("uptime_secs")),
        ("telemetry", at("telemetry")),
        ("capabilities", capabilities),
        (
            "claude",
            claude.map_or(NULL, |c| {
                let state = field(&c, "report")
                    .and_then(|r| field(r, "state"))
                    .filter(|v| !matches!(v, J::Null))
                    .cloned()
                    .unwrap_or(NULL);
                o(vec![
                    ("wanted", field(&c, "wanted").cloned().unwrap_or(NULL)),
                    ("reporting", field(&c, "reporting").cloned().unwrap_or(NULL)),
                    ("state", state),
                ])
            }),
        ),
    ]))
}

/// `loadMemory` under its selection.
async fn memory(f: &Facts) -> Load {
    if !f.selected.is("memory") {
        return Err(OpError::Failed);
    }
    let facts = f.host_facts().await;
    let modules = field(&facts, "hardware")
        .and_then(|h| field(h, "memory"))
        .cloned()
        .unwrap_or(NULL);
    Ok(o(vec![
        ("metricsState", s("pending")),
        ("total", NULL),
        ("used", NULL),
        ("available", NULL),
        ("cached", NULL),
        ("dirty", NULL),
        (
            "arc",
            o(vec![
                ("size", NULL),
                ("max", NULL),
                ("min", NULL),
                ("hitRate", NULL),
            ]),
        ),
        ("zram", o(vec![("used", NULL), ("total", NULL)])),
        ("topMemory", arr()),
        ("capped", arr()),
        ("uncapped", NULL),
        ("oomKills", NULL),
        ("oomKilled", arr()),
        ("modules", modules),
    ]))
}

/// `loadDisks` under its selection.
async fn disks(f: &Facts) -> Load {
    if !f.selected.is("disks") {
        return Err(OpError::Failed);
    }
    let facts = f.host_facts().await;
    Ok(o(vec![
        ("metricsState", s("pending")),
        ("io", arr()),
        ("disks", field(&facts, "disks").cloned().unwrap_or(arr())),
        ("smartdActive", NULL),
    ]))
}

/// `loadBuild`: the hardware, every sensor the controller's (`build`).
async fn build(f: &Facts) -> Load {
    let facts = f.host_facts().await;
    Ok(o(vec![
        (
            "hardware",
            field(&facts, "hardware").cloned().unwrap_or(NULL),
        ),
        ("metricsState", s("pending")),
        ("temps", arr()),
        ("fans", arr()),
        ("volts", arr()),
        (
            "gpu",
            o(vec![
                ("powerWatts", NULL),
                ("packageWatts", NULL),
                ("frequencyMhz", NULL),
                ("clients", NULL),
                ("busiestEngine", NULL),
            ]),
        ),
        (
            "cpu",
            o(vec![
                ("tempC", NULL),
                ("usagePct", NULL),
                ("frequencyMhz", NULL),
            ]),
        ),
    ]))
}

/// The datasets under a pool (`name.includes('/')`).
fn datasets(facts: &J) -> Vec<J> {
    items(field(facts, "datasets"))
        .iter()
        .filter(|d| text(field(d, "name")).is_some_and(|n| n.contains('/')))
        .cloned()
        .collect()
}
fn used(d: &J) -> f64 {
    num(field(d, "usedBytes")).unwrap_or(0.0)
}
/// `[...xs].sort((a, b) => b.usedBytes - a.usedBytes)`: stable, largest first.
fn by_used(mut xs: Vec<J>) -> Vec<J> {
    xs.sort_by(|a, b| {
        used(b)
            .partial_cmp(&used(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    xs
}

/// `loadPools`.
fn pools(facts: &J) -> J {
    let ds = datasets(facts);
    let sum = |k: &str| {
        ds.iter()
            .map(|d| num(field(d, k)).unwrap_or(0.0))
            .fold(0.0, |a, x| a + x)
    };
    let (snapshot_bytes, snapshots) = (sum("snapshotBytes"), sum("snapshots"));
    o(vec![
        ("pools", field(facts, "pools").cloned().unwrap_or(arr())),
        ("datasets", J::Arr(by_used(ds))),
        ("snapshotBytes", n(snapshot_bytes)),
        ("snapshots", n(snapshots)),
    ])
}

/// `loadBoard`: the snapshot's board; its releases the controller's
/// (`system.board.feeds`).
fn board(facts: &J) -> J {
    let board = field(facts, "hardware")
        .and_then(|h| field(h, "board"))
        .cloned()
        .unwrap_or(NULL);
    let at = |k: &str| field(&board, k).cloned().unwrap_or(NULL);
    o(vec![
        ("vendor", at("vendor")),
        ("model", at("model")),
        ("revision", at("version")),
        ("form", NULL),
        ("bios", at("bios")),
        (
            "releases",
            o(vec![
                ("make", NULL),
                ("source", NULL),
                ("releases", arr()),
                ("running", NULL),
                ("behind", NULL),
                ("checkedAt", NULL),
                ("note", NULL),
                ("error", NULL),
            ]),
        ),
    ])
}

/// `loadBackups`.
fn backups(facts: &J) -> J {
    let ds = datasets(facts);
    let row = |d: &J, with_snapshots: bool| {
        let mut fields = vec![("name", field(d, "name").cloned().unwrap_or(NULL))];
        if with_snapshots {
            fields.push(("snapshots", field(d, "snapshots").cloned().unwrap_or(NULL)));
        }
        fields.push(("usedBytes", field(d, "usedBytes").cloned().unwrap_or(NULL)));
        o(fields)
    };
    let snaps = |d: &J| num(field(d, "snapshots")).unwrap_or(0.0);
    let covered: Vec<J> = ds.iter().filter(|d| snaps(d) > 0.0).cloned().collect();
    let bare: Vec<J> = ds.iter().filter(|d| snaps(d) == 0.0).cloned().collect();
    let pairs = items(field(facts, "replication")).to_vec();
    let all = items(field(facts, "datasets"));
    let total: f64 = pairs
        .iter()
        .map(|p| {
            let target = text(field(p, "target"));
            all.iter()
                .find(|d| text(field(d, "name")) == target)
                .map_or(0.0, used)
        })
        .fold(0.0, |a, x| a + x);
    o(vec![
        ("pairs", J::Arr(pairs)),
        (
            "coverage",
            J::Arr(by_used(covered).iter().map(|d| row(d, true)).collect()),
        ),
        (
            "unsnapshotted",
            J::Arr(by_used(bare).iter().map(|d| row(d, false)).collect()),
        ),
        ("totalReplicatedBytes", n(total)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::web::machines::{Fake, FAKE};

    /// The board reads the agent's answer by name, so a field that leaves
    /// `SystemInfo` would reach the page as a null it cannot draw.
    #[tokio::test]
    async fn every_word_the_board_reads_is_one_the_agent_says() {
        let fake = Fake {
            store: std::path::PathBuf::new(),
            vendor: Box::new(|_| unreachable!()),
            answer: Box::new(|q| match q {
                ApiRequest::SystemInfo => Ok(serde_json::value::to_raw_value(
                    &crate::api::wire::tests::system_info(),
                )
                .unwrap()),
                _ => Ok(serde_json::value::to_raw_value(&()).unwrap()),
            }),
        };
        let Ok(board) = FAKE.scope(fake, controller()).await else {
            panic!("no board")
        };
        for k in [
            "version",
            "holds",
            "api",
            "uptimeSecs",
            "telemetry",
            "capabilities",
        ] {
            assert!(!matches!(field(&board, k), None | Some(J::Null)), "{k}");
        }
    }
}
