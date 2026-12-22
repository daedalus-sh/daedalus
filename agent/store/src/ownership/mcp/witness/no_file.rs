//! A system where this program cannot yet prove who may read or write a file:
//! the witness is refused, so every MCP token is too.
use anyhow::Result;
use daedalus_controller_core::Unsupported;
use std::path::Path;

const REFUSED: Unsupported = Unsupported("keep the MCP token witness");

pub(super) fn read(_: &Path) -> Result<String> {
    Err(REFUSED.into())
}
pub(super) fn replace(_: &Path, _: &str) -> Result<()> {
    Err(REFUSED.into())
}

#[cfg(test)]
#[test]
fn a_witness_is_refused_by_name() {
    let at = Path::new("revoked");
    for e in [read(at).unwrap_err(), replace(at, "").unwrap_err()] {
        assert!(e.is::<Unsupported>(), "{e}");
    }
}
