//! units.rs where the controller cannot list what the system runs yet.
use super::unit::Unit;

pub fn read() -> Result<Vec<Unit>, String> {
    Err("this controller lists what runs on Linux only".into())
}
