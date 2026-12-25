//! The newest version of each tool, from its maker (`agent/tools/files`).
use super::{Live, RELEASES};
use daedalus_tools::{file, Tool};
use std::{collections::BTreeMap, time::Instant};

pub(super) fn hosts() -> Vec<&'static str> {
    let host = |t: &'static Tool| {
        let rest = t.maker.newest_url().strip_prefix("https://")?;
        rest.split('/').next()
    };
    file::all().iter().filter_map(host).collect()
}

impl Live {
    pub(super) fn newest_tools(&self) -> BTreeMap<String, String> {
        let one = |t: &'static Tool| {
            let load = || {
                let url = t.maker.newest_url();
                let said = self.fetch_anyone(url, Instant::now() + RELEASES);
                Ok(said.ok().and_then(|f| t.maker.newest(&f.body).ok()))
            };
            let version = self.tools.get(&t.id, &self.now, load).ok()??;
            Some((t.id.clone(), version.to_string()))
        };
        file::all().iter().filter_map(one).collect()
    }
}
