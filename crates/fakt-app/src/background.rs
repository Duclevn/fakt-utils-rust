//! Work off the window's thread.

use crate::memory;
use crate::why::Why;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// Deeply nested XML goes down the stack.
pub const STACK: usize = 16 << 20;

/// Runs `f`. A fault in it, such as a damaged file can bring about in a library, ends as a message: the app
/// and the text in it stay.
pub fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, Why> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|e| {
        let what = e.downcast_ref::<String>().map(String::as_str).or_else(|| e.downcast_ref::<&str>().copied()).unwrap_or("unknown");
        Why::said("app.internal.error", &[what])
    })
}

struct Slot<J> {
    next: Option<J>,
    /// Stops the job that runs now.
    running: Option<Arc<AtomicBool>>,
    quit: bool,
}

struct Shared<J> {
    slot: Mutex<Slot<J>>,
    wake: Condvar,
}

impl<J> Shared<J> {
    fn slot(&self) -> MutexGuard<'_, Slot<J>> {
        // The slot is whole at every moment, also when a thread panicked while it held the lock.
        self.slot.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A thread that does one job at a time. A new job takes the place of the one before it, which stops: only
/// the newest is worth the time.
pub struct Newest<J> {
    shared: Arc<Shared<J>>,
}

impl<J: Send + 'static> Newest<J> {
    /// `work` gets a job and what says that it is to stop. It delivers its result itself, and none when it
    /// was stopped.
    pub fn new(name: &str, work: impl Fn(J, &dyn Fn() -> bool) + Send + 'static) -> Newest<J> {
        let shared = Arc::new(Shared { slot: Mutex::new(Slot { next: None, running: None, quit: false }), wake: Condvar::new() });
        let theirs = shared.clone();
        std::thread::Builder::new().name(name.into()).stack_size(STACK).spawn(move || run(&theirs, work)).expect("a thread could not start");
        Newest { shared }
    }

    /// Does `job` next and gives up what runs or waits now.
    pub fn submit(&self, job: J) {
        self.replace(Some(job));
    }

    pub fn cancel(&self) {
        self.replace(None);
    }

    fn replace(&self, job: Option<J>) {
        let mut slot = self.shared.slot();
        if let Some(stop) = &slot.running {
            stop.store(true, Ordering::Relaxed);
        }
        slot.next = job;
        self.shared.wake.notify_one();
    }
}

impl<J> Drop for Newest<J> {
    fn drop(&mut self) {
        let mut slot = self.shared.slot();
        slot.quit = true;
        slot.next = None;
        if let Some(stop) = &slot.running {
            stop.store(true, Ordering::Relaxed);
        }
        self.shared.wake.notify_one();
    }
}

fn run<J>(shared: &Shared<J>, work: impl Fn(J, &dyn Fn() -> bool)) {
    loop {
        let (job, stop) = {
            let mut slot = shared.slot();
            slot.running = None;
            loop {
                if slot.quit {
                    return;
                }
                if let Some(job) = slot.next.take() {
                    let stop = Arc::new(AtomicBool::new(false));
                    slot.running = Some(stop.clone());
                    break (job, stop);
                }
                slot = shared.wake.wait(slot).unwrap_or_else(|e| e.into_inner());
            }
        };
        work(job, &|| stop.load(Ordering::Relaxed));
        memory::give_back();
    }
}
