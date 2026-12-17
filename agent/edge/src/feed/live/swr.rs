//! Node's two-clock cache (`app/src/lib/cache.ts`), bounded. A key is
//! fresh for `ttl`; after a failed load it is not asked again for `retry`,
//! and the last good value keeps being served meanwhile, up to `stale`.
//! One lock per key coalesces concurrent loads of that key only.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

struct Slot<T> {
    /// When the value was loaded.
    at: u64,
    /// When a load was last attempted, successful or not.
    tried: Option<u64>,
    value: Option<Arc<T>>,
}

pub(super) struct Swr<T> {
    ttl: u64,
    retry: u64,
    stale: u64,
    capacity: usize,
    slots: Mutex<HashMap<String, Arc<Mutex<Slot<T>>>>>,
}

impl<T> Swr<T> {
    pub(super) fn new(ttl: u64, retry: u64, stale: u64, capacity: usize) -> Self {
        Self {
            ttl,
            retry,
            stale,
            capacity,
            slots: Mutex::new(HashMap::new()),
        }
    }

    fn cell(&self, key: &str) -> Option<Arc<Mutex<Slot<T>>>> {
        let mut slots = self.slots.lock().ok()?;
        if let Some(cell) = slots.get(key) {
            return Some(cell.clone());
        }
        if slots.len() >= self.capacity {
            // Drop one idle key: an entry being loaded is locked, and an
            // evicted one still finishes for the caller holding it.
            let idle = slots
                .iter()
                .filter_map(|(k, c)| Some((c.try_lock().ok()?.tried, k.clone())))
                .min()
                .map(|(_, k)| k)?;
            slots.remove(&idle);
        }
        let cell = Arc::new(Mutex::new(Slot {
            at: 0,
            tried: None,
            value: None,
        }));
        slots.insert(key.to_owned(), cell.clone());
        Some(cell)
    }

    /// The value for `key`: cached, or loaded now. `Ok(None)` is a failure
    /// with nothing to fall back on; `Err` a load that must not be cached
    /// (Node's loader threw).
    pub(super) fn get(
        &self,
        key: &str,
        now: impl Fn() -> u64,
        load: impl FnOnce() -> Result<Option<T>, ()>,
    ) -> Result<Option<Arc<T>>, ()> {
        let cell = self.cell(key).ok_or(())?;
        let mut slot = cell.lock().map_err(|_| ())?;
        let start = now();
        let kept = |slot: &Slot<T>| {
            slot.value
                .clone()
                .filter(|_| start.saturating_sub(slot.at) <= self.stale)
        };
        if slot.value.is_some() && start.saturating_sub(slot.at) < self.ttl {
            return Ok(slot.value.clone());
        }
        if slot
            .tried
            .is_some_and(|tried| start.saturating_sub(tried) < self.retry)
        {
            return Ok(kept(&slot));
        }
        match load()? {
            Some(value) => {
                let value = Arc::new(value);
                *slot = Slot {
                    at: start,
                    tried: Some(start),
                    value: Some(value.clone()),
                };
                Ok(Some(value))
            }
            None => {
                slot.tried = Some(start);
                Ok(kept(&slot))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn serves_the_last_good_value_and_backs_off() {
        let cache = Swr::new(10, 3, 100, 4);
        let clock = Cell::new(0);
        let now = || clock.get();
        let get = |load: Result<Option<u32>, ()>| {
            cache.get("k", now, || load).map(|v| v.as_deref().copied())
        };
        assert_eq!(get(Ok(None)), Ok(None));
        clock.set(2);
        // Within the retry window: not asked, nothing to serve.
        assert_eq!(cache.get("k", now, || panic!()).unwrap(), None);
        clock.set(3);
        assert_eq!(get(Ok(Some(7))), Ok(Some(7)));
        clock.set(12);
        assert_eq!(
            cache.get("k", now, || panic!()).unwrap().as_deref(),
            Some(&7)
        );
        clock.set(13);
        assert_eq!(get(Ok(None)), Ok(Some(7)));
        clock.set(15);
        assert_eq!(
            cache.get("k", now, || panic!()).unwrap().as_deref(),
            Some(&7)
        );
        // A loader that throws leaves the slot as it was.
        clock.set(16);
        assert_eq!(get(Err(())), Err(()));
        assert_eq!(get(Ok(None)), Ok(Some(7)));
        // Past the stale bound the old value is gone.
        clock.set(200);
        assert_eq!(get(Ok(None)), Ok(None));
    }

    #[test]
    fn bounded_by_key_count() {
        let cache = Swr::new(10, 3, 100, 2);
        for (i, key) in ["a", "b", "c", "d"].into_iter().enumerate() {
            cache.get(key, || i as u64, || Ok(Some(i))).unwrap();
        }
        assert_eq!(cache.slots.lock().unwrap().len(), 2);
        assert!(cache.slots.lock().unwrap().contains_key("d"));
    }
}
