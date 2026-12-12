//! Background execution. Desktop runs every git command asynchronously from
//! the renderer; we run them on worker threads. Each repository gets two
//! serial queues: one for read-only work (status, diffs, history) and one for
//! mutating operations (commit, checkout, push...). Jobs return an [`Update`]
//! closure which is applied to the store on the UI thread.

use crate::store::AppStore;
use crossbeam_channel::{unbounded, Sender};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

/// A state mutation produced by background work, applied on the UI thread.
pub type Update = Box<dyn FnOnce(&mut AppStore) + Send>;

/// A unit of background work.
pub type Job = Box<dyn FnOnce() -> Update + Send>;

/// Wakes the UI so it applies pending updates.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Queue {
    Read,
    Write,
    /// The history list and the selected commit's files and diff. Read-only
    /// like `Read`, but on its own thread so opening a repository loads
    /// history next to the status refresh and the working-tree diff instead
    /// of after them.
    History,
}

impl Queue {
    pub const ALL: [Queue; 3] = [Queue::Read, Queue::Write, Queue::History];
}

/// Wrap a job so panics are turned into an error notice instead of killing
/// the worker.
pub fn guarded(job: Job) -> Update {
    match catch_unwind(AssertUnwindSafe(job)) {
        Ok(update) => update,
        Err(panic) => {
            let msg = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "unknown panic".into());
            log::error!("background job panicked: {msg}");
            Box::new(move |store: &mut AppStore| store.push_error("Unexpected error", &msg))
        }
    }
}

/// Spawn a serial worker thread.
pub fn spawn_worker(name: String, updates: Sender<Update>, waker: Waker) -> Sender<Job> {
    let (tx, rx) = unbounded::<Job>();
    std::thread::Builder::new()
        .name(name)
        .spawn(move || {
            for job in rx {
                let update = guarded(job);
                if updates.send(update).is_err() {
                    break;
                }
                waker();
            }
        })
        .expect("spawn worker thread");
    tx
}

/// Run a one-off job on its own thread.
pub fn spawn_detached(job: Job, updates: Sender<Update>, waker: Waker) {
    std::thread::spawn(move || {
        let update = guarded(job);
        let _ = updates.send(update);
        waker();
    });
}
