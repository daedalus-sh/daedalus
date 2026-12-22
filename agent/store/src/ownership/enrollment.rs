//! Enrollment: the grants a machine or a phone holds, the phone tokens and
//! tunnels from before them, and what was withdrawn. No authority on open:
//! every call names the epoch of the host's own record, and a store bound to
//! another one is refused.
use super::*;

pub const FAMILY: &str = "enrollment";
pub mod grants;
pub mod invitations;
pub(super) mod links;
pub mod preserved;
#[cfg(any(test, feature = "testing"))]
mod staging;
#[cfg(any(test, feature = "testing"))]
pub use staging::Snapshot;

fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
}

/// The host record's epoch this store belongs to. It is compared with the
/// root-owned file on every use, and only a repair changes it.
pub(crate) const AUTHORITY: &str = "CREATE TABLE enrollment_authority(
    one INTEGER PRIMARY KEY CHECK(one=1),
    epoch TEXT NOT NULL
) STRICT;";
pub(crate) const END_LINK: &str = include_str!("enrollment/end_link.sql");

/// The family with nothing in it, bound to `epoch`.
#[cfg(any(test, feature = "testing", target_os = "linux"))]
pub(super) fn begin(tx: &Connection, epoch: &str) -> Result<()> {
    ensure!(valid(epoch), "invalid enrollment epoch");
    ensure!(!started(tx, FAMILY)?, "enrollment already exists");
    install_runs(tx)?;
    tx.execute_batch(include_str!("enrollment.sql"))?;
    tx.execute_batch(AUTHORITY)?;
    tx.execute("INSERT INTO enrollment_authority VALUES(1,?)", [epoch])?;
    invitations::install(tx, epoch)
}

pub(super) fn active(tx: &Connection, epoch: &str) -> Result<()> {
    require(tx, FAMILY)?;
    ensure!(
        version(tx, FAMILY)? == Some(2),
        "incompatible enrollment schema"
    );
    ensure!(
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM enrollment_authority WHERE one=1 AND epoch=?)",
            [epoch],
            |r| r.get::<_, bool>(0)
        )?,
        "the store belongs to another enrollment record"
    );
    Ok(())
}
