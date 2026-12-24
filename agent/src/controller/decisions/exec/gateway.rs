//! When the gateway sync runs: one summary and one run in flight, on one
//! thread of its own. A five-minute timer, a request after each policy save
//! run a few seconds after the last of a burst, and "sync now", which shares
//! the run in flight. The work itself is the service's (`service/web/nodes/gateway.rs`), handed in
//! by [`run`]; the executor and the controller's API only ask.
use daedalus_controller_core::litellm::Summary;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The timer (`SYNC_EVERY_MS`).
pub const EVERY: Duration = Duration::from_secs(5 * 60);
/// A request runs this long after the last of a burst (`DEBOUNCE_MS`).
pub const DEBOUNCE: Duration = Duration::from_secs(3);
/// The longest "sync now" waits for its run.
pub const WAIT: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
struct State {
    /// The last run's summary, a failed one included.
    last: Option<Summary>,
    /// When the last request came, while one waits.
    requested: Option<Instant>,
    /// A "sync now" waits.
    now: bool,
    /// Runs started, and finished; a waiter returns when the second moves.
    begun: u64,
    done: u64,
    /// The thread runs: without it nothing is asked to wait.
    serving: bool,
}

struct Slot {
    state: Mutex<State>,
    moved: Condvar,
}

fn slot() -> &'static Slot {
    static SLOT: OnceLock<Slot> = OnceLock::new();
    SLOT.get_or_init(|| Slot {
        state: Mutex::new(State::default()),
        moved: Condvar::new(),
    })
}

fn lock() -> std::sync::MutexGuard<'static, State> {
    slot()
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// `lastGatewaySync`: the last run's summary, none before the first.
pub fn last() -> Option<Summary> {
    lock().last.clone()
}

/// `requestGatewaySync`: a run soon, a burst of requests running one.
/// Never fails: a save must not fail because the gateway did.
pub fn request() {
    lock().requested = Some(Instant::now());
    slot().moved.notify_all();
}

/// "Sync now": the next run's summary, sharing one already in flight;
/// none when no thread serves, the run was skipped (Rust does not own the
/// machines) or it took longer than [`WAIT`].
pub fn sync_now() -> Option<Summary> {
    let after = lock().done + 1;
    until(after, WAIT)
}

/// A whole run that starts after this call, so it reads what the caller just
/// wrote: one already in flight does not count. None as for [`sync_now`],
/// after `most`.
pub fn sync_after(most: Duration) -> Option<Summary> {
    let after = lock().begun + 1;
    until(after, most)
}

fn until(after: u64, most: Duration) -> Option<Summary> {
    let mut s = lock();
    if !s.serving {
        return None;
    }
    s.now = true;
    slot().moved.notify_all();
    let (s, timeout) = slot()
        .moved
        .wait_timeout_while(s, most, |s| s.done < after && s.serving)
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if timeout.timed_out() {
        return None;
    }
    s.last.clone()
}

/// What the serving thread does when it wakes: wait for the timer, a "sync
/// now", or the end of a request's quiet spell. True when it should run.
fn wait(stop: &dyn Fn() -> bool, every: Duration, debounce: Duration) -> bool {
    let started = Instant::now();
    let mut s = lock();
    loop {
        if stop() {
            return false;
        }
        if s.now {
            break;
        }
        let since = started.elapsed();
        if since >= every {
            break;
        }
        let mut sleep = every - since;
        if let Some(at) = s.requested {
            let quiet = at.elapsed();
            if quiet >= debounce {
                break;
            }
            sleep = sleep.min(debounce - quiet);
        }
        // Woken by a request or a "sync now", or after the shortest wait;
        // a stop is seen within a second.
        s = slot()
            .moved
            .wait_timeout(s, sleep.min(Duration::from_secs(1)))
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0;
    }
    s.now = false;
    s.requested = None;
    s.begun += 1;
    true
}

/// Serve until `stop`: each turn, `sync` once; its summary, when it ran
/// (None: skipped), becomes the last, and every waiter is answered.
pub fn run(stop: &dyn Fn() -> bool, sync: &mut dyn FnMut() -> Option<Summary>) {
    serve(stop, sync, EVERY, DEBOUNCE)
}

fn serve(
    stop: &dyn Fn() -> bool,
    sync: &mut dyn FnMut() -> Option<Summary>,
    every: Duration,
    debounce: Duration,
) {
    lock().serving = true;
    while wait(stop, every, debounce) {
        let ran = sync();
        let mut s = lock();
        if ran.is_some() {
            s.last = ran;
        }
        s.done += 1;
        drop(s);
        slot().moved.notify_all();
    }
    let mut s = lock();
    s.serving = false;
    drop(s);
    slot().moved.notify_all();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::Arc;

    /// One test: the slot is the process's own.
    #[test]
    fn a_burst_runs_once_now_shares_and_last_keeps() {
        let stop = Arc::new(AtomicBool::new(false));
        let runs = Arc::new(AtomicU32::new(0));
        let (flag, count) = (Arc::clone(&stop), Arc::clone(&runs));
        assert_eq!(sync_now(), None, "nobody serves yet");
        let thread = std::thread::spawn(move || {
            let mut sync = || {
                let n = count.fetch_add(1, Ordering::SeqCst) + 1;
                if n == 3 {
                    std::thread::sleep(Duration::from_millis(200));
                }
                Some(Summary {
                    at: i64::from(n),
                    ..Summary::default()
                })
            };
            serve(
                &|| flag.load(Ordering::SeqCst),
                &mut sync,
                Duration::from_secs(3600),
                Duration::from_millis(200),
            );
        });
        while !lock().serving {
            std::thread::sleep(Duration::from_millis(5));
        }
        // A burst of requests: one run, after the quiet spell.
        for _ in 0..5 {
            request();
            std::thread::sleep(Duration::from_millis(20));
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while runs.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert_eq!(last().map(|s| s.at), Some(1));
        // "Sync now" waits for its own run and answers with it.
        assert_eq!(sync_now().map(|s| s.at), Some(2));
        assert_eq!(last().map(|s| s.at), Some(2));
        // One that must see what was just written waits for the run after
        // the one in flight.
        let shared = std::thread::spawn(sync_now);
        while runs.load(Ordering::SeqCst) < 3 {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(sync_after(WAIT).map(|s| s.at), Some(4));
        assert!(shared.join().unwrap().is_some());
        stop.store(true, Ordering::SeqCst);
        slot().moved.notify_all();
        thread.join().expect("the thread");
        assert_eq!(sync_now(), None, "nobody serves any more");
    }
}
