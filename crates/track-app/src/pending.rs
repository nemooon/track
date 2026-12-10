//! Counts work handed to another thread (the DB thread, an AI run) and not yet answered, so
//! tests can wait until all of it has come back instead of sleeping for a fixed time
//! (`testing::wait_io`). Each thread counts what it handed off itself, so tests running side by
//! side do not wait for each other. The app never reads the count.
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

thread_local! {
    static COUNT: Arc<AtomicUsize> = Arc::default();
}

/// One piece of work in flight. Make it on the thread that hands the work off, move it to the
/// worker, and drop it after the answer is sent (or with the work, if it never runs).
pub struct Pending(Arc<AtomicUsize>);

impl Pending {
    pub fn begin() -> Self {
        let count = COUNT.with(Arc::clone);
        count.fetch_add(1, Ordering::SeqCst);
        Pending(count)
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// How much of the work this thread handed off is still unanswered.
#[cfg(test)]
pub fn in_flight() -> usize {
    COUNT.with(|count| count.load(Ordering::SeqCst))
}
