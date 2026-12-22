//! A system with no witness yet: opening one is refused, so there is never
//! one to read or write, and nothing that needs one is allowed.
use anyhow::Result;
use daedalus_controller_core::Unsupported;
use std::{convert::Infallible, fs::OpenOptions, marker::PhantomData, path::Path};

/// Boxed so that giving one up reads as it does on Linux.
pub(super) struct Locked<'a>(Box<Infallible>, PhantomData<&'a Path>);

impl<'a> Locked<'a> {
    pub(super) fn open(_: &'a Path, _: bool) -> Result<Self> {
        Err(Unsupported("keep the enrollment witness").into())
    }
    pub(super) fn current(&self) -> Result<[u8; 32]> {
        match *self.0 {}
    }
    pub(super) fn begin(&self) -> Result<[u8; 32]> {
        match *self.0 {}
    }
    pub(super) fn pending(&self, _: &mut OpenOptions) -> Result<[u8; 32]> {
        match *self.0 {}
    }
    pub(super) fn publish(&self) -> Result<()> {
        match *self.0 {}
    }
}

#[cfg(test)]
#[test]
fn a_witness_is_refused_by_name() {
    let e = Locked::open(Path::new("witness"), true).err().unwrap();
    assert!(e.is::<Unsupported>(), "{e}");
}
