//! The mouse wheel on Windows: a notch lets the text or the pages glide on, as far as in a browser. Every frame
//! covers a share of the way that is left, by the time that has passed. The small steps of touchpads and fine
//! wheels are smooth already, and are taken at once; so is all where the system asks for less movement.

use crate::app::App;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// What Slint makes of a notch, and how far it goes here.
const NOTCH: f32 = 60.;
const TRAVEL: f32 = 100.;
/// After this time 63% of the way is done, after three times as long 95%.
const PACE: f32 = 0.040;
const FRAME: Duration = Duration::from_millis(16);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
    Text,
    Pages,
}

#[derive(Default)]
pub struct Glide {
    timer: slint::Timer,
    /// The way still to go down, and when the last part of it was gone.
    left: Cell<f32>,
    last: Cell<Option<Instant>>,
}

impl Glide {
    #[cfg(feature = "drive")]
    pub fn is_on(&self) -> bool {
        self.timer.running()
    }
    pub fn stop(&self) {
        self.left.set(0.);
        self.timer.stop();
    }
}

/// How far to go now, of the way `left`. The last pixel ends it.
fn step(left: f32, passed: f32) -> f32 {
    let step = left * (1. - (-passed / PACE).exp());
    if left.abs() <= 1. { left } else { step.abs().max(0.5).copysign(left) }
}

impl App {
    /// The wheel was turned over the text or the pages.
    pub fn wheel(self: &Rc<Self>, view: View, x: f32, y: f32) {
        let notches = y / NOTCH;
        let is_whole = x == 0. && y != 0. && (notches - notches.round()).abs() < 0.001;
        if !cfg!(windows) || !is_whole || self.look().is_still() {
            self.glide.stop();
            return self.scroll(view, -x, -y);
        }
        let (way, left) = (-notches * TRAVEL, self.glide.left.get());
        // Turned back, it goes back at once.
        self.glide.left.set(if left * way > 0. { left + way } else { way });
        if self.glide.timer.running() {
            return;
        }
        self.glide.last.set(None);
        let weak = Rc::downgrade(self);
        self.glide.timer.start(slint::TimerMode::Repeated, FRAME, move || {
            if let Some(app) = weak.upgrade() {
                app.guarded(|| app.glide_on(view));
            }
        });
        self.glide_on(view);
    }

    fn glide_on(self: &Rc<Self>, view: View) {
        let now = Instant::now();
        let passed = self.glide.last.replace(Some(now)).map_or(FRAME, |last| now - last);
        let left = self.glide.left.get();
        let step = step(left, passed.as_secs_f32());
        self.glide.left.set(left - step);
        if left == step {
            self.glide.stop();
        }
        self.scroll(view, 0., step);
    }

    fn scroll(&self, view: View, right: f32, down: f32) {
        match view {
            View::Text => self.act(|d, _| d.view.scroll_by(right, down)),
            View::Pages => self.turn_pages(|s, scale| s.scroll_by(right * scale, down * scale)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glide_covers_its_whole_way_and_ends() {
        for way in [TRAVEL, -3. * TRAVEL] {
            let (mut left, mut gone, mut frames) = (way, 0., 0);
            while left != 0. {
                let step = step(left, 0.016);
                assert!(step * way > 0.);
                (left, gone, frames) = (left - step, gone + step, frames + 1);
            }
            assert!((gone - way).abs() < 0.01 && (8..30).contains(&frames), "{gone} in {frames}");
        }
    }
}
