//! The public datasets the integrations read, each named in its folder of
//! the catalog (`nix/modules/<id>/datasets.rs`) and fetched like any other
//! feed: fixed addresses, one reading a day.
use serde_json::Value;

/// One integration's datasets.
pub(super) struct Datasets {
    /// Its module id.
    pub(super) id: &'static str,
    pub(super) urls: &'static [&'static str],
    /// The tables its reads use, from the bodies in the order of `urls`,
    /// each none when it did not answer.
    pub(super) read: fn(&[Option<&[u8]>]) -> Read,
}
pub(super) struct Read {
    /// Everything it needs answered: kept for a day, else for a minute.
    pub(super) whole: bool,
    /// Something of it did; else an earlier reading stays.
    pub(super) any: bool,
    pub(super) tables: Value,
}

#[path = "../../../../nix/modules/aoe/datasets.rs"]
mod aoe;

pub(super) const ALL: &[Datasets] = &[aoe::DATASETS];
