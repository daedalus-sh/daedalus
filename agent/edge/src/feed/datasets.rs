//! The public datasets the integrations read, each named in its folder of
//! the catalog (`nix/modules/<id>/datasets.rs`) and fetched like any other
//! feed: only from its own hosts, and kept as long as its reading says.
use serde_json::Value;
use std::collections::BTreeMap;

/// What the client asks of the datasets (a language, a version), by name.
pub(super) type Ask = BTreeMap<String, String>;
/// One GET of an address on `hosts`: none when it did not answer.
pub(super) type Get<'a> = &'a mut dyn FnMut(&str) -> Option<Vec<u8>>;

/// One integration's datasets.
pub(super) struct Datasets {
    /// Its module id.
    pub(super) id: &'static str,
    /// Where they are, when no other feed reads there already
    /// (live.rs `Provider`): 30 requests an hour between all of them.
    pub(super) hosts: &'static [&'static str],
    /// How long one reading may take, in seconds.
    pub(super) within: u64,
    /// The tables its reads use; none for a question it does not know.
    pub(super) read: fn(&Ask, Get) -> Option<Read>,
}
pub(super) struct Read {
    /// How long this answer is kept, in seconds.
    pub(super) keep: u64,
    /// The tables, or none when nothing answered: an earlier reading stays.
    pub(super) tables: Option<Value>,
}
/// A reading that failed is tried again after a minute.
pub(super) const RETRY: u64 = 60;

#[path = "../../../../nix/modules/aoe/datasets.rs"]
mod aoe;
#[path = "../../../../nix/modules/league/datasets.rs"]
mod league;

pub(super) const ALL: &[Datasets] = &[aoe::DATASETS, league::DATASETS];
