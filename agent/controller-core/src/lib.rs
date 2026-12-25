//! Portable installation policy. Role selection is separate from site
//! authority. Only an eligible host can request controller activation.
#![forbid(unsafe_code)]

mod unsupported;
pub use unsupported::Unsupported;

pub mod apply;
pub mod gateway;
pub mod litellm;
pub mod models;
pub mod nodes_file;
pub mod operations;
pub mod render;
pub mod runners;
pub mod site_modules;
pub mod vault;
