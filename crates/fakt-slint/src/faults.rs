//! Faults of the app itself. The command that ran into one is given up and the user is told; the app and the
//! open invoices go on.

use crate::app::App;
use crate::words;
use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::Duration;

thread_local! {
    /// What the last one was, and where.
    static LAST: RefCell<String> = const { RefCell::new(String::new()) };
    static IS_TELLING: Cell<bool> = const { Cell::new(false) };
}

/// Before anything else runs.
pub fn watch() {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |fault| {
        LAST.set(fault.to_string());
        print(fault);
    }));
}

impl App {
    /// Runs what the window asked for.
    pub fn guarded<T: Default>(self: &Rc<Self>, work: impl FnOnce() -> T) -> T {
        catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| {
            // Telling must not run into the same fault again and again.
            if !IS_TELLING.replace(true) {
                let app = Rc::downgrade(self);
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(app) = app.upgrade() {
                        let _ = catch_unwind(AssertUnwindSafe(|| app.tell(words::failed(app.language(), LAST.take()))));
                    }
                    IS_TELLING.set(false);
                });
            }
            T::default()
        })
    }
}
