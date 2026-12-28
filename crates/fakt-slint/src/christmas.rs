//! The Christmas theme's decorations: snow in the bar and over the start screen, the market street with its
//! lamps, and the lights along the status bar. What moves and when is decided in `fakt-views`; here it is put
//! in the window. Pictures and timer exist only while they are seen.

use crate::app::App;
use crate::rows::fill;
use crate::{Christmas, Flake, Lamp};
use fakt_views::christmas::{self, Bounds, Layer, Motion, SNOW_INTERVAL, Snow, StatusLights, Window};
use resvg::tiny_skia::{self, Color, GradientStop, LinearGradient, Paint, Pixmap, Point, SpreadMode, Transform};
use resvg::usvg::{Options, Tree};
use slint::{ComponentHandle, Image, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

const STREET: &[u8] = include_bytes!("../art/street.svg");
const LAMPS: &[u8] = include_bytes!("../art/lamps.svg");
const SKY: &[u8] = include_bytes!("../art/sky.svg");
/// Between two of the lights along the status bar.
const LIGHTS_GAP: f32 = 34.;
/// While the window is being resized the picture is stretched; it is drawn anew when that has ended.
const SETTLED: Duration = Duration::from_millis(200);

pub struct Decoration {
    moves: slint::Timer,
    draws: slint::Timer,
    is_focused: Cell<bool>,
    began: Instant,
    parts: RefCell<Parts>,
}

/// What the pictures were drawn for: the start screen's size, and the pixels in a unit of it.
#[derive(Clone, Copy, Default, PartialEq)]
struct Scene {
    size: (f32, f32),
    scale: f32,
}

struct Parts {
    bar: Snow,
    start: Snow,
    lights: StatusLights,
    /// The lamps are without their glow.
    drawn: Scene,
    lamps: Vec<(Lamp, f64)>,
    odd: bool,
}

impl Default for Decoration {
    fn default() -> Decoration {
        let parts = Parts {
            bar: Snow::new(Layer::TopBar),
            start: Snow::new(Layer::StartScreen),
            lights: StatusLights::default(),
            drawn: Scene::default(),
            lamps: vec![],
            odd: false,
        };
        Decoration {
            moves: slint::Timer::default(),
            draws: slint::Timer::default(),
            is_focused: Cell::new(false),
            began: Instant::now(),
            parts: RefCell::new(parts),
        }
    }
}

impl Decoration {
    pub fn set_focused(&self, is_focused: bool) {
        self.is_focused.set(is_focused);
    }
}

/// All of the start screen's ground that stands still: the evening sky with its golden snowflakes, and the street.
/// It is one picture without anything to see through: snow falls over it, and to blend three for every flake's
/// step would take several times as long.
fn scene(width: f32, height: f32, scale: f32) -> Option<Image> {
    let read = |svg| Tree::from_data(svg, &Options::default()).ok();
    let mut map = Pixmap::new((width * scale).round() as u32, (height * scale).round() as u32)?;
    let stop = |at, (r, g, b)| GradientStop::new(at, Color::from_rgba8(r, g, b, 255));
    let sky = vec![stop(0., (0xff, 0xf8, 0xeb)), stop(0.3, (0xff, 0xfd, 0xf6)), stop(0.58, (0xff, 0xf7, 0xe6)), stop(0.87, (0xff, 0xcb, 0x98))];
    let paint = Paint {
        shader: LinearGradient::new(Point::zero(), Point::from_xy(0., map.height() as f32), sky, SpreadMode::Pad, Transform::identity())?,
        ..Paint::default()
    };
    map.fill_rect(tiny_skia::Rect::from_xywh(0., 0., map.width() as f32, map.height() as f32)?, &paint, Transform::identity(), None);

    let share = christmas::street_layout(width as f64, height as f64, 1.).side_share as f32;
    let size = (width * share / 260.).min(height * 0.45 / 380.);
    if size > 0. {
        let (flakes, inset) = (read(SKY)?, (width * share - 260. * size) / 2.);
        let middle = (height * 0.45 - 380. * size) / 2.;
        // Those to the right are the others in a mirror.
        for (x, y, turn) in [(inset, height * 0.04 + middle, 1.), (width - inset, height * 0.09 + middle, -1.)] {
            resvg::render(&flakes, Transform::from_scale(size * turn, size).post_translate(x, y).post_scale(scale, scale), &mut map.as_mut());
        }
    }
    // Santa is above the roofs: the picture is 500 high, and its street the lower 420.
    let unit = width / 1440.;
    resvg::render(&read(STREET)?, Transform::from_scale(unit, unit).post_translate(0., height - 500. * unit).post_scale(scale, scale), &mut map.as_mut());
    let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(map.width(), map.height());
    for (to, from) in pixels.make_mut_slice().iter_mut().zip(map.pixels()) {
        *to = Rgb8Pixel::new(from.red(), from.green(), from.blue());
    }
    Some(Image::from_rgb8(pixels))
}
fn image(map: &Pixmap) -> Image {
    Image::from_rgba8_premultiplied(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(map.data(), map.width(), map.height()))
}

/// The lamps of the street, each with the seconds it is ahead of the first. `scale`: pixels for one unit of the
/// picture; `size`: what the window calls one.
///
/// A lamp is laid over the finished street, and yet its glow is behind what comes after it there, such as its own
/// lantern: that much is cut out of it. Its name says how many pieces of the street come before it.
fn lamps(scale: f32, size: f32) -> Option<Vec<(Lamp, f64)>> {
    let (tree, street) = (Tree::from_data(LAMPS, &Options::default()).ok()?, Tree::from_data(STREET, &Options::default()).ok()?);
    let street = pieces(street.root());
    let lamp = |node: &resvg::usvg::Node| {
        let (ahead, before) = node.id().split_once('_')?.1.split_once('_')?;
        let (ahead, before) = (ahead.parse().ok()?, before.parse().ok()?);
        let place = node.abs_layer_bounding_box()?;
        let mut map = Pixmap::new((place.width() * scale).ceil() as u32, (place.height() * scale).ceil() as u32)?;
        resvg::render_node(node, Transform::from_scale(scale, scale), &mut map.as_mut())?;
        let mut over = Pixmap::new(map.width(), map.height())?;
        for piece in street.iter().skip(before) {
            let Some(at) = piece.abs_layer_bounding_box() else { continue };
            let (x, y) = (at.x() - place.x(), at.y() - place.y());
            // The street's picture begins 80 higher; its pieces are drawn where they are without that.
            let top = y - 80.;
            if x < place.width() && top < place.height() && x + at.width() > 0. && top + at.height() > 0. {
                resvg::render_node(piece, Transform::from_scale(scale, scale).pre_translate(x, y), &mut over.as_mut());
            }
        }
        for (pixel, over) in map.data_mut().chunks_exact_mut(4).zip(over.pixels()) {
            pixel.iter_mut().for_each(|c| *c = (*c as u16 * (255 - over.alpha() as u16) / 255) as u8);
        }
        let unit = size / scale;
        let lamp = Lamp {
            x: place.x() * size,
            y: place.y() * size,
            width: map.width() as f32 * unit,
            height: map.height() as f32 * unit,
            picture: image(&map),
            glow: 1.,
        };
        Some((lamp, ahead))
    };
    Some(tree.root().children().iter().filter_map(lamp).collect())
}

/// The pieces of a picture from back to front, out of the group that holds them all.
fn pieces(root: &resvg::usvg::Group) -> &[resvg::usvg::Node] {
    match root.children() {
        [resvg::usvg::Node::Group(all)] => pieces(all),
        all => all,
    }
}

impl App {
    /// Puts up what belongs there now, or takes it down.
    pub fn decorate(self: &Rc<Self>) {
        let settings = self.look().christmas();
        let global = self.ui.global::<Christmas>();
        if !settings.active() || !global.get_start_shown() {
            self.christmas.draws.stop();
            let parts = &mut *self.christmas.parts.borrow_mut();
            if parts.drawn != Scene::default() {
                parts.drawn = Scene::default();
                parts.lamps.clear();
                global.set_scene(Image::default());
                fill(global.get_lamps(), vec![], |m| global.set_lamps(m));
            }
        } else if self.scene() != self.christmas.parts.borrow().drawn {
            // The first one at once.
            let after = if self.christmas.parts.borrow().drawn == Scene::default() { Duration::ZERO } else { SETTLED };
            let weak = Rc::downgrade(self);
            self.christmas.draws.start(slint::TimerMode::SingleShot, after, move || {
                if let Some(app) = weak.upgrade() {
                    app.guarded(|| app.draw_street());
                }
            });
        }

        self.move_decoration();
        let runs = settings.motion(self.seen(), true) == Motion::Running;
        if runs && !self.christmas.moves.running() {
            let weak = Rc::downgrade(self);
            self.christmas.moves.start(slint::TimerMode::Repeated, SNOW_INTERVAL, move || {
                if let Some(app) = weak.upgrade() {
                    app.guarded(|| app.move_decoration());
                }
            });
        } else if !runs {
            self.christmas.moves.stop();
        }
    }

    fn seen(&self) -> Window {
        let window = self.ui.window();
        Window { showing: window.is_visible(), focused: self.christmas.is_focused.get(), minimized: window.is_minimized() }
    }

    fn scene(&self) -> Scene {
        let global = self.ui.global::<Christmas>();
        Scene { size: (global.get_start_width(), global.get_start_height()), scale: self.ui.window().scale_factor() }
    }

    fn draw_street(self: &Rc<Self>) {
        let global = self.ui.global::<Christmas>();
        let drawn = self.scene();
        let Scene { size: (width, height), scale } = drawn;
        if width < 1. || !global.get_start_shown() {
            return;
        }
        let unit = width / 1440.;
        let Some((scene, lamps)) = scene(width, height, scale).zip(lamps(unit * scale, unit)) else { return };
        global.set_scene(scene);
        fill(global.get_lamps(), lamps.iter().map(|l| l.0.clone()).collect(), |m| global.set_lamps(m));
        {
            let parts = &mut *self.christmas.parts.borrow_mut();
            (parts.drawn, parts.lamps) = (drawn, lamps);
        }
        self.move_decoration();
    }

    /// One step of all that moves.
    fn move_decoration(&self) {
        let (ui, global, settings, now) = (&self.ui, self.ui.global::<Christmas>(), self.look().christmas(), self.christmas.began.elapsed());
        let (window, parts) = (self.seen(), &mut *self.christmas.parts.borrow_mut());

        let bar = settings.motion(window, true);
        let (width, height) = (ui.get_width_of_bar() as f64, ui.get_bar_height() as f64);
        // The controls may have moved, so a still layer is shown anew too.
        if parts.bar.update(now, bar, width, height, 1.) || bar == Motion::Still {
            let clear = |left: f32, right: f32| Bounds { left: left as f64, top: 0., right: right as f64, bottom: height };
            let blocked =
                [clear(0., ui.get_bar_empty_1_from()), clear(ui.get_bar_empty_1_to(), ui.get_bar_empty_2_from()), clear(ui.get_bar_empty_2_to(), width as f32)];
            fill(global.get_bar_snow(), flakes(&parts.bar, &blocked), |m| global.set_bar_snow(m));
        }

        let start = settings.motion(window, global.get_start_shown());
        if parts.start.update(now, start, global.get_start_width() as f64, global.get_start_height() as f64, 1.) || start == Motion::Still {
            let (x, y) = (global.get_content_x() as f64, global.get_content_y() as f64);
            let blocked = [Bounds { left: x, top: y, right: x + global.get_content_width() as f64, bottom: y + global.get_content_height() as f64 }];
            fill(global.get_start_snow(), flakes(&parts.start, &blocked), |m| global.set_start_snow(m));
        }
        // The lamps change slowly: every other time is enough.
        parts.odd = !parts.odd;
        if !parts.lamps.is_empty() && (parts.odd || start != Motion::Running) {
            let glow = |(lamp, ahead): &(Lamp, f64)| Lamp { glow: christmas::glint(start, now, *ahead) as f32, ..lamp.clone() };
            fill(global.get_lamps(), parts.lamps.iter().map(glow).collect(), |m| global.set_lamps(m));
        }

        let count = if settings.active() { (width as f32 / LIGHTS_GAP + 0.5) as usize } else { 0 };
        let lights = parts.lights.update(now, bar, count).iter().map(|glow| *glow as f32).collect();
        fill(global.get_lights(), lights, |m| global.set_lights(m));
    }
}

fn flakes(snow: &Snow, blocked: &[Bounds]) -> Vec<Flake> {
    snow.flakes(blocked).map(|f| Flake { x: f.x as f32, y: f.y as f32, size: 2. * f.radius as f32, alpha: f.alpha as f32 }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_can_be_drawn() {
        assert_eq!(scene(1296., 780., 0.5).unwrap().size(), (648, 390).into());
        let lamps = lamps(0.5, 0.25).unwrap();
        assert_eq!(lamps.len(), 36);
        assert!(lamps.iter().all(|(l, ahead)| l.width > 1. && l.y < 420. * 0.25 && ahead.abs() < 3.6));
        let street = Tree::from_data(STREET, &Options::default()).unwrap();
        assert_eq!(pieces(street.root()).len(), 1316);
        // The first street lamp's lantern stands in the middle of its glow.
        let picture = lamps[24].0.picture.to_rgba8_premultiplied().unwrap();
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        assert_eq!(picture.as_slice()[height / 2 * width + width / 2].a, 0);
        assert!(picture.as_slice()[height / 2 * width + width / 5].a > 0);
    }
}
