//! Root's half on a system that has none yet (helper.rs, outcome.rs):
//! refused by name.
use anyhow::Result;
use daedalus_controller_core::Unsupported;

pub fn main(_: &[String]) -> Result<()> {
    Err(Unsupported("run root's half of a controller").into())
}
