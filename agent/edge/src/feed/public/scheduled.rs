//! One on-demand tick for the operator's --scheduled comparison. Workers
//! share a private disposable runtime directory. Never mount a token here.
//! No timer, inventory sweep, arbitrary cache path or fallback to an
//! unmetered request if the directory is absent or the journal is broken.
use super::{
    pause_for, Budget, Cache, Failure, Page, Snapshot, Source, GARAGE, HOURLY_REQUESTS,
    MAX_COMPONENTS,
};
use crate::feed::{Cell, FRESH, MAX_BODY, MAX_PAGE};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

const ROOT: &str = "/run/daedalus-public-feeds";
const JOURNAL_BYTES: usize = 8192;
// Two bounded HTTP pages, with room for normalized field names and escapes.
const SNAPSHOT_BYTES: usize = 2 * MAX_BODY + 64 * 1024;

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    budget: Budget,
    slots: [Option<String>; MAX_COMPONENTS],
    next: usize,
}

#[derive(Deserialize, Serialize)]
struct Stored<P> {
    key: String,
    page: Option<(u64, P)>,
    failure: Option<(u64, Failure)>,
}

fn load<T: serde::de::DeserializeOwned>(path: &Path, limit: usize) -> io::Result<Option<T>> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::other("oversized feed state"));
    }
    Ok(Some(serde_json::from_slice(&bytes)?))
}

fn save(path: &Path, value: &impl Serialize, limit: usize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > limit {
        return Err(io::Error::other("oversized feed state"));
    }
    let temp = path.with_extension("new");
    let mut f = File::create(&temp)?;
    f.write_all(&bytes)?;
    fs::rename(temp, path)
}

pub(super) fn check(
    source: &Source,
    request: impl FnMut(&Source, u8) -> Result<Page, Failure>,
) -> Result<(Snapshot, u64), Failure> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Failure::Unavailable)?
        .as_secs();
    let start = std::time::Instant::now();
    read(
        Path::new(ROOT),
        source,
        || now.saturating_add(start.elapsed().as_secs()),
        request,
    )
}

// Release explicitly on all exits. A concurrent subprocess can inherit a
// copy of the locked descriptor until exec, delaying release on close alone.
struct ProviderLock(File);

impl Drop for ProviderLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn read(
    root: &Path,
    source: &Source,
    clock: impl Fn() -> u64,
    mut request: impl FnMut(&Source, u8) -> Result<Page, Failure>,
) -> Result<(Snapshot, u64), Failure> {
    let provider = if source.repo == GARAGE {
        "garage"
    } else {
        "github"
    };
    // Keep the lock inode separate from atomically replaced state. One
    // bounded request window per provider, no queue behind a slow fetch.
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(format!("{provider}.lock")))
        .map_err(|_| Failure::Unavailable)?;
    lock.try_lock().map_err(|_| Failure::Unavailable)?;
    let _guard = ProviderLock(lock);
    let journal = root.join(format!("{provider}.json"));
    let mut state = load::<Journal>(&journal, JOURNAL_BYTES)
        .map_err(|_| Failure::Unavailable)?
        .unwrap_or_default();
    let now = clock();
    if state.next >= MAX_COMPONENTS
        || state.budget.requests.len() > HOURLY_REQUESTS
        || !state.budget.requests.iter().is_sorted()
        || state.budget.requests.back().is_some_and(|&t| t > now)
    {
        return Err(Failure::Unavailable);
    }
    let key = format!("{}:{}", source.repo, source.page_size());
    let slot = state.slots.iter().position(|k| k.as_ref() == Some(&key));
    let index = slot.unwrap_or(state.next);
    let path = root.join(format!("{provider}-{index}.json"));
    let mut cell = Cell::default();
    if slot.is_some() {
        // A worker may have exited between reservation and publication.
        // Never use the previous occupant's data, even for a warm hit.
        if let Some(saved) = load::<Stored<Page>>(&path, SNAPSHOT_BYTES)
            .ok()
            .flatten()
            .filter(|v| v.key == key)
        {
            if let Some((at, page)) = saved.page {
                source.validate(&page.releases, MAX_PAGE)?;
                if at > now || page.releases.iter().any(|r| r.draft) {
                    return Err(Failure::Invalid);
                }
                cell.page = Some((at, Arc::new(page)));
            }
            cell.failure = saved.failure;
        }
    }
    let cache = Cache(Mutex::new(cell));
    let mut changed = false;
    let mut storage_failed = false;
    let result = cache.read(
        &clock,
        || true,
        || {
            changed = true;
            source.window(|n| {
                state.budget.start(clock())?;
                if n == 1 && slot.is_none() {
                    state.slots[index] = Some(key.clone());
                    state.next = (index + 1) % MAX_COMPONENTS;
                }
                // Charge every page before dispatch, even if the process
                // terminates or the provider sends an invalid response.
                if save(&journal, &state, JOURNAL_BYTES).is_err() {
                    storage_failed = true;
                    return Err(Failure::Unavailable);
                }
                let response = request(source, n);
                if let Some(delay) = pause_for(&response) {
                    state.budget.pause(clock(), delay);
                    if save(&journal, &state, JOURNAL_BYTES).is_err() {
                        storage_failed = true;
                        return Err(Failure::Unavailable);
                    }
                }
                response
            })
        },
    );
    if storage_failed {
        return Err(Failure::Unavailable);
    }
    let cell = cache.0.into_inner().map_err(|_| Failure::Unavailable)?;
    let next = state
        .budget
        .next_allowed()
        .max(cell.failure.map_or(0, |(at, _)| at))
        .max(
            cell.page
                .as_ref()
                .map_or(0, |(at, _)| at.saturating_add(FRESH)),
        );
    if changed && state.slots[index].as_ref() == Some(&key) {
        save(
            &path,
            &Stored {
                key,
                page: cell.page.as_ref().map(|(at, p)| (*at, p.as_ref())),
                failure: cell.failure,
            },
            SNAPSHOT_BYTES,
        )
        .map_err(|_| Failure::Unavailable)?;
    }
    result.map(|snapshot| (snapshot, next.saturating_sub(clock())))
}

#[cfg(test)]
mod tests;
