//! The tools Daedalus keeps the same on every computer.
//!
//! Three things, and no word about any one tool in the code:
//!
//! - **A tool's file** (`files/<id>.json`, `file.rs`): what it is called, where
//!   its maker puts each system's build, how it is asked for its version and
//!   which installers bring it. Compiled in; Nix reads the same files
//!   (nix/platform/lib/tool-lib.nix).
//! - **The list** (`list.rs`): the site's `tools.json`. Which tool, which
//!   version with its fingerprints, on which computers.
//! - **Putting one in place** (`place.rs`, `unpack.rs`) and **finding one
//!   that is there** (`found.rs`), on a computer without Nix.
//!
//! No network here: whoever calls hands in what it read (`maker.rs`) and
//! downloads itself (agent/src/tools/).

pub mod file;
pub mod found;
pub mod list;
pub mod maker;
pub mod place;
pub mod unpack;
pub mod version;

pub use file::{all, find, Tool};
