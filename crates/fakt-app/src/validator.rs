//! One thread that validates, one text at a time. A new request takes the place of the one before it,
//! which stops: only the newest text is worth the time.

use crate::files;
use crate::findings::Findings;
use crate::memory;
use crate::session::Ticket;
use fakt_core::validate::{ValidationProfile, validate_xml_until};
use fakt_core::xml::ByteOrderMark;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

pub struct Job {
    pub ticket: Ticket,
    pub text: String,
    pub mark: ByteOrderMark,
    /// The file's name, as findings state it.
    pub name: String,
}

/// A validation that ran to its end, with the ticket that says which text it is about.
/// Only [`crate::Session::accept`] decides whether it still counts.
pub struct Outcome {
    pub ticket: Ticket,
    pub result: Result<Findings, String>,
}

#[derive(Default)]
struct Slot {
    next: Option<Job>,
    /// Stops the job that runs now.
    running: Option<Arc<AtomicBool>>,
    quit: bool,
}

#[derive(Default)]
struct Shared {
    slot: Mutex<Slot>,
    wake: Condvar,
}

impl Shared {
    fn slot(&self) -> MutexGuard<'_, Slot> {
        // The slot is whole at every moment, also when a thread panicked while it held the lock.
        self.slot.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Validator {
    shared: Arc<Shared>,
}

impl Validator {
    /// `deliver` is called on the validating thread.
    pub fn new(deliver: impl Fn(Outcome) + Send + 'static) -> Validator {
        let shared = Arc::new(Shared::default());
        let theirs = shared.clone();
        std::thread::Builder::new()
            .name("validation".into())
            // Deeply nested XML goes down the stack.
            .stack_size(16 << 20)
            .spawn(move || work(&theirs, deliver))
            .expect("the validation thread could not start");
        Validator { shared }
    }

    /// Validates `job` next and gives up what runs or waits now.
    pub fn submit(&self, job: Job) {
        self.replace(Some(job));
    }

    pub fn cancel(&self) {
        self.replace(None);
    }

    fn replace(&self, job: Option<Job>) {
        let mut slot = self.shared.slot();
        if let Some(stop) = &slot.running {
            stop.store(true, Ordering::Relaxed);
        }
        slot.next = job;
        self.shared.wake.notify_one();
    }
}

impl Drop for Validator {
    fn drop(&mut self) {
        self.shared.slot().quit = true;
        self.cancel();
    }
}

fn work(shared: &Shared, deliver: impl Fn(Outcome)) {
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
        let ticket = job.ticket;
        let result = validate(job, &|| stop.load(Ordering::Relaxed));
        memory::give_back();
        if let Some(result) = result {
            deliver(Outcome { ticket, result });
        }
    }
}

/// `None` when it was stopped.
fn validate(job: Job, stop: &dyn Fn() -> bool) -> Option<Result<Findings, String>> {
    // What is checked is what Save would write.
    let bytes = match files::to_bytes(&job.text, job.mark) {
        Ok(bytes) => bytes,
        Err(e) => return Some(Err(e)),
    };
    let report = validate_xml_until(&bytes, &job.name, ValidationProfile::Default, "", stop)?;
    drop(bytes);
    Findings::new(&report, &job.text, stop).map(Ok)
}
