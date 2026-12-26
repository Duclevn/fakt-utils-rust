//! The mouse wheel: a notch lets what is under the pointer glide on, as far as in a browser, be it the text, the
//! pages, a list or a panel. Every frame covers a share of the way that is left, by the time that has passed. The
//! small steps of touchpads and fine wheels are smooth already, and are taken at once; so is all where the system
//! asks for less movement. A Mac does all this by itself.
//! The pages glide for the keys too, and the text to a finding or a match nearby.

use crate::app::App;
use fakt_app::Showing;
use slint::platform::WindowEvent;
use slint::winit_030::winit::event::MouseScrollDelta;
use slint::{ComponentHandle, LogicalPosition};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How far a line of the wheel goes when it is taken at once, and how far a whole notch glides.
const LINE: f32 = 60.;
const NOTCH: f32 = 100.;
/// After this time 63% of the way is done, after three times as long 95%.
const PACE: f32 = 0.040;
const FRAME: Duration = Duration::from_millis(16);
/// The text glides no further than this many times its height; what is further away is there at once.
const NEAR: f32 = 1.2;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Glides {
    /// Whatever scrolls where the pointer was when the wheel turned.
    #[default]
    UnderPointer,
    Text,
    Pages,
}

#[derive(Default)]
pub struct Glide {
    timer: slint::Timer,
    what: Cell<Glides>,
    /// Where the pointer is, and where it was when the wheel turned.
    pub pointer: Cell<LogicalPosition>,
    at: Cell<LogicalPosition>,
    /// The way still to go down, and when the last part of it was gone.
    left: Cell<f32>,
    last: Cell<Option<Instant>>,
}

impl Glide {
    #[cfg(feature = "drive")]
    pub fn is_on(&self) -> bool {
        self.timer.running()
    }
    /// Gives up the rest of the way.
    pub fn stop(&self) {
        self.left.set(0.);
        self.timer.stop();
    }
}

/// How far to go now, of the way `left`: whole pixels, and the last one ends it.
fn step(left: f32, passed: f32) -> f32 {
    let step = left * (1. - (-passed / PACE).exp());
    if left.abs() <= 1. { left } else { step.abs().max(1.).round().copysign(left) }
}

impl App {
    /// The wheel was turned with no key held. False when Slint is to do as it always does.
    pub fn wheel(self: &Rc<Self>, delta: &MouseScrollDelta) -> bool {
        let MouseScrollDelta::LineDelta(x, y) = *delta else { return false };
        if cfg!(target_os = "macos") {
            return false;
        }
        self.glide.at.set(self.glide.pointer.get());
        if x == 0. && y != 0. && (y - y.round()).abs() < 0.001 {
            self.glide(Glides::UnderPointer, -y * NOTCH);
        } else {
            self.finish_glide();
            self.scroll_under_pointer(x * LINE, y * LINE);
        }
        true
    }

    /// Lets something glide so far down, on top of what it still had to go.
    pub fn glide(self: &Rc<Self>, what: Glides, way: f32) {
        if self.look().is_still() {
            return self.scroll(what, way);
        }
        if self.glide.what.get() != what {
            self.finish_glide();
        }
        let left = self.glide.left.get();
        self.glide.what.set(what);
        // Turned back, it goes back at once.
        self.glide.left.set(if left * way > 0. { left + way } else { way });
        if self.glide.timer.running() {
            return;
        }
        self.glide.last.set(None);
        let weak = Rc::downgrade(self);
        self.glide.timer.start(slint::TimerMode::Repeated, FRAME, move || {
            if let Some(app) = weak.upgrade() {
                app.guarded(|| app.glide_on());
            }
        });
        self.glide_on();
    }

    fn glide_on(&self) {
        let now = Instant::now();
        let passed = self.glide.last.replace(Some(now)).map_or(FRAME, |last| now - last);
        let left = self.glide.left.get();
        let step = step(left, passed.as_secs_f32());
        self.glide.left.set(left - step);
        if left == step {
            self.glide.stop();
        }
        self.scroll(self.glide.what.get(), step);
    }

    /// The user does something else now. The text is where it was going at once; all else stays where it is.
    pub fn finish_glide(&self) {
        let left = self.glide.left.get();
        self.glide.stop();
        if left != 0. && self.glide.what.get() == Glides::Text {
            self.scroll(Glides::Text, left);
        }
    }

    fn scroll(&self, what: Glides, down: f32) {
        match what {
            Glides::UnderPointer => self.scroll_under_pointer(0., -down),
            Glides::Text => self.act(|d, _| d.view.scroll_by(0., down)),
            Glides::Pages => self.turn_pages(|s, scale| s.scroll_by(0., down * scale)),
        }
    }

    /// As a touchpad does it: what scrolls there takes it at once.
    fn scroll_under_pointer(&self, delta_x: f32, delta_y: f32) {
        self.ui.window().dispatch_event(WindowEvent::PointerScrolled { position: self.glide.at.get(), delta_x, delta_y });
    }

    /// How far down the text on screen is.
    pub fn text_top(&self) -> Option<f32> {
        self.with_document(|d| (d.showing == Showing::Xml).then(|| d.view.top())).flatten()
    }

    /// The text went elsewhere, to something the user is to see. From nearby it glides there.
    pub fn glide_from(self: &Rc<Self>, before: Option<f32>) {
        let (Some(before), Some(now)) = (before, self.text_top()) else { return };
        let way = now - before;
        if way != 0. && way.abs() <= NEAR * self.ui.get_text_height() && !self.look().is_still() {
            self.scroll(Glides::Text, -way);
            self.glide(Glides::Text, way);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glide_covers_its_whole_way_and_ends() {
        for way in [NOTCH, -3. * NOTCH, 712.4] {
            let (mut left, mut gone, mut frames) = (way, 0., 0);
            while left != 0. {
                let step = step(left, 0.016);
                assert!(step * way > 0.);
                (left, gone, frames) = (left - step, gone + step, frames + 1);
            }
            assert!((gone - way).abs() < 0.01 && (8..30).contains(&frames), "{gone} in {frames}");
        }
    }

    /// The text lies on whole pixels: what goes in others would end beside its place.
    #[test]
    fn a_glide_goes_in_whole_pixels() {
        let mut left = 347.;
        while left != 0. {
            let step = step(left, 0.013);
            assert_eq!(step, step.round());
            left -= step;
        }
    }
}
