//! A system where nothing yet keeps the record out of the controller's own
//! reach: there is no authority, so nobody enrolls and nobody is let in by one.
use anyhow::Result;
use daedalus_controller_core::Unsupported;
use std::{fs::File, path::Path};

pub(super) fn open(_: &Path) -> Result<(File, Vec<u8>)> {
    Err(Unsupported("keep the enrollment authority").into())
}

#[cfg(test)]
#[test]
fn an_authority_is_refused_by_name() {
    let e = open(Path::new("authority")).unwrap_err();
    assert!(e.is::<Unsupported>(), "{e}");
}
