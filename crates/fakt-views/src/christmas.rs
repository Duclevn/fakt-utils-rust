//! Christmas appearance policy and deterministic motion. No clocks, drawing or platform calls.
//! Use a monotonic timestamp and notify the simulation on visibility/focus changes,
//! including the transition that stops the timer.
use crate::{Language, core_messages::text};
use std::time::Duration;

pub const SNOW_INTERVAL: Duration = Duration::from_nanos(33_333_334);
pub const STREET_INTERVAL: Duration = Duration::from_millis(50);
pub const STATUS_INTERVAL: Duration = Duration::from_millis(700);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The selected theme is Christmas, independent of the platform override.
    pub selected: bool,
    pub high_contrast: bool,
    pub falling_snow: bool,
    pub reduced_motion: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            selected: false,
            high_contrast: false,
            falling_snow: true,
            reduced_motion: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Window {
    pub showing: bool,
    pub focused: bool,
    pub minimized: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Hidden,
    Still,
    Running,
}

impl Settings {
    /// Street, logo hat, overview holly and status lights follow the theme,
    /// even when the snow switch is off.
    pub fn active(self) -> bool {
        self.selected && !self.high_contrast
    }

    pub fn frost(self, width: f64, zoom: f64, lookup_visible: bool) -> bool {
        self.active() && lookup_visible && width >= 1050.0 * zoom
    }

    /// Pass the visibility of this layer including ancestors. The start screen
    /// may be hidden behind an invoice while the top bar remains visible.
    pub fn motion(self, window: Window, visible: bool) -> Motion {
        if !self.active() || !self.falling_snow || !visible {
            Motion::Hidden
        } else if self.reduced_motion || !window.showing || !window.focused || window.minimized {
            Motion::Still
        } else {
            Motion::Running
        }
    }
}

pub fn theme_label(lang: Language) -> &'static str {
    text(lang, "christmas")
}
pub fn switch_label(lang: Language) -> &'static str {
    text(lang, "falling.snow")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreetLayout {
    pub top_padding: f64,
    pub bottom_padding: f64,
    pub side_share: f64,
}

pub fn street_layout(width: f64, height: f64, zoom: f64) -> StreetLayout {
    StreetLayout {
        top_padding: (0.2 * height - 97.0 * zoom)
            .max(44.0 * zoom)
            .min(92.0 * zoom),
        bottom_padding: (420.0 - 166.0) * width / 1440.0,
        side_share: if width >= 1120.0 {
            0.19
        } else if width >= 940.0 {
            0.12
        } else {
            0.0
        },
    }
}

/// Opacity multiplier for twinkling street lights. Sample at STREET_INTERVAL.
pub fn glint(motion: Motion, now: Duration, delay_seconds: f64) -> f64 {
    if motion != Motion::Running {
        return 1.0;
    }
    let time = now.as_secs_f64() + delay_seconds;
    let phase = (time % 3.6 + 3.6) % 3.6 / 3.6;
    let rise = phase.min(1.0 - phase) * 2.0;
    0.48 + 0.52 * (rise * rise * (3.0 - 2.0 * rise))
}

// java.util.Random's 48-bit generator and nextDouble, to reproduce the
// positions and twinkles without a random-number dependency.
struct Random(u64);
impl Random {
    const MULT: u64 = 0x5deece66d;
    fn new(seed: u64) -> Self {
        Self(seed ^ Self::MULT)
    }
    fn bits(&mut self, count: u32) -> u64 {
        self.0 = self.0.wrapping_mul(Self::MULT).wrapping_add(11) & ((1 << 48) - 1);
        self.0 >> (48 - count)
    }
    fn next(&mut self) -> f64 {
        ((self.bits(26) << 27) + self.bits(27)) as f64 / (1u64 << 53) as f64
    }
}

pub struct StatusLights {
    random: Random,
    last: Option<Duration>,
    opacity: Vec<f64>,
}

impl Default for StatusLights {
    fn default() -> Self {
        Self {
            random: Random::new(5),
            last: None,
            opacity: Vec::new(),
        }
    }
}

impl StatusLights {
    /// One value per glow. Pass the number of bulbs in the current layout.
    pub fn update(&mut self, now: Duration, motion: Motion, count: usize) -> &[f64] {
        if self.opacity.len() != count {
            self.opacity = vec![1.0; count];
        }
        if motion != Motion::Running {
            self.opacity.fill(1.0);
        } else if self
            .last
            .is_none_or(|last| now.saturating_sub(last) >= STATUS_INTERVAL)
        {
            self.last = Some(now);
            for value in &mut self.opacity {
                *value = if self.random.next() < 0.3 { 0.45 } else { 1.0 };
            }
        }
        &self.opacity
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    TopBar,
    StartScreen,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flake {
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    pub alpha: f64,
}

struct Particle {
    x: f64,
    y: f64,
    radius: f64,
    velocity: f64,
    phase: f64,
    alpha: f64,
}

pub struct Snow {
    particles: Vec<Particle>,
    random: Random,
    max_radius: f64,
    width: f64,
    seeded: bool,
    last_draw: Option<Duration>,
    motion: Motion,
    time: f64,
    zoom: f64,
}

impl Snow {
    pub fn new(layer: Layer) -> Self {
        let (count, max_radius, speed) = match layer {
            Layer::TopBar => (26, 1.7, 1.0),
            Layer::StartScreen => (70, 2.4, 1.2),
        };
        let mut random = Random::new(11);
        let particles = (0..count)
            .map(|_| Particle {
                x: 0.,
                y: 0.,
                radius: 0.8 + random.next() * (max_radius - 0.8),
                velocity: (6. + random.next() * 10.) * speed,
                phase: random.next() * std::f64::consts::PI * 2.,
                alpha: 0.55 + random.next() * 0.4,
            })
            .collect();
        Self {
            particles,
            random,
            max_radius,
            width: 0.,
            seeded: false,
            last_draw: None,
            motion: Motion::Hidden,
            time: 0.,
            zoom: 1.,
        }
    }

    /// True when the layer needs repainting. A paused layer needs no timer.
    /// Layout and exclusion changes can be rendered separately with flakes().
    pub fn update(
        &mut self,
        now: Duration,
        motion: Motion,
        width: f64,
        height: f64,
        zoom: f64,
    ) -> bool {
        let previous = self.motion;
        if motion == Motion::Hidden || !(width > 0. && height > 0. && zoom > 0.) {
            self.seeded &= self.width == width;
            self.motion = Motion::Hidden;
            return previous != Motion::Hidden;
        }
        let mut dt = 0.;
        if motion == Motion::Running {
            if let Some(last) = self.last_draw {
                let elapsed = now.saturating_sub(last);
                if elapsed < SNOW_INTERVAL {
                    return false;
                }
                if previous == Motion::Running {
                    dt = elapsed.as_secs_f64().min(0.1);
                }
            }
            self.last_draw = Some(now);
            self.time = now.as_secs_f64();
        } else {
            // SnowLayer.update renders still snow at time zero.
            self.time = 0.;
        }
        if self.width != width {
            self.width = width;
            self.seeded = false;
        }
        let mut changed =
            previous != motion || !self.seeded || self.zoom != zoom || motion == Motion::Running;
        self.motion = motion;
        self.zoom = zoom;
        if !self.seeded {
            for p in &mut self.particles {
                p.x = self.random.next() * width;
                p.y = self.random.next() * height;
            }
            self.seeded = true;
        }
        for p in &mut self.particles {
            p.y += p.velocity * zoom * dt;
            if p.y > height + 4. {
                p.y = -4.;
                p.x = self.random.next() * width;
                changed = true;
            }
        }
        changed
    }

    /// Control bounds are in this layer's coordinates. Hidden particles still fall.
    pub fn flakes<'a>(&'a self, blocked: &'a [Bounds]) -> impl Iterator<Item = Flake> + 'a {
        let margin = (self.max_radius + 1.5) * self.zoom;
        self.particles.iter().filter_map(move |p| {
            if self.motion == Motion::Hidden || !self.seeded {
                return None;
            }
            let x = p.x + (p.phase + self.time * 0.6).sin() * 6. * self.zoom;
            if blocked.iter().any(|b| {
                x > b.left - margin
                    && x < b.right + margin
                    && p.y > b.top - margin
                    && p.y < b.bottom + margin
            }) {
                return None;
            }
            Some(Flake {
                x,
                y: p.y,
                radius: p.radius * self.zoom,
                alpha: p.alpha,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Motion::*;
    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn preference_survives_platform_override_and_start_screen_hiding() {
        let mut settings = Settings {
            selected: true,
            ..Default::default()
        };
        let window = Window {
            showing: true,
            focused: true,
            minimized: false,
        };
        assert_eq!(settings.motion(window, true), Running);
        assert_eq!(settings.motion(window, false), Hidden);
        assert_eq!(
            settings.motion(
                Window {
                    focused: false,
                    ..window
                },
                true
            ),
            Still
        );
        assert_eq!(
            settings.motion(
                Window {
                    minimized: true,
                    ..window
                },
                true
            ),
            Still
        );
        assert_eq!(
            settings.motion(
                Window {
                    showing: false,
                    ..window
                },
                true
            ),
            Still
        );
        settings.reduced_motion = true;
        assert_eq!(settings.motion(window, true), Still);
        settings.falling_snow = false;
        assert!(settings.active());
        assert_eq!(settings.motion(window, true), Hidden);
        assert!(settings.frost(1050., 1., true));
        assert!(!settings.frost(1050., 1.1, true));
        settings.high_contrast = true;
        assert!(!settings.active());
        assert!(settings.selected);
    }

    #[test]
    fn no_more_than_thirty_frames_per_second_even_on_a_fast_timer() {
        let mut snow = Snow::new(Layer::TopBar);
        let frames: Vec<_> = (0..3000)
            .filter(|&i| snow.update(ms(i), Running, 800., 50., 1.))
            .collect();
        // With millisecond ticks the next eligible frame is 34 ms later.
        assert_eq!(frames.len(), 89);
        assert!(frames.windows(31).all(|w| w[30] - w[0] >= 1000));
    }

    #[test]
    fn seed_positions_frame_limit_pause_and_elapsed_cap() {
        for (layer, count, x, y, radius, speed) in [
            (
                Layer::TopBar,
                26,
                400.90787972789536,
                98.41938335316557,
                1.4573066434741,
                1.0,
            ),
            (
                Layer::StartScreen,
                70,
                96.79355329847601,
                91.68088945776695,
                1.9685451439539554,
                1.2,
            ),
        ] {
            let mut snow = Snow::new(layer);
            assert!(snow.update(ms(1000), Running, 1000., 100., 1.));
            assert_eq!(snow.flakes(&[]).count(), count);
            let f = snow.flakes(&[]).next().unwrap();
            assert!(
                (f.x - x).abs() < 1e-10
                    && (f.y - y).abs() < 1e-10
                    && (f.radius - radius).abs() < 1e-10
            );
            assert!(!snow.update(ms(1033), Running, 1000., 100., 1.));
            assert!(snow.update(ms(1034), Running, 1000., 100., 1.));
            snow.update(ms(1100), Still, 1000., 100., 1.);
            let held = snow.flakes(&[]).next().unwrap();
            assert!(!snow.update(ms(2000), Still, 1000., 100., 1.));
            assert_eq!(snow.flakes(&[]).next(), Some(held));
            snow.update(ms(4000), Running, 1000., 100., 1.);
            assert_eq!(snow.flakes(&[]).next().unwrap().y, held.y);
            snow.update(ms(5000), Running, 1000., 100., 1.);
            let moved = snow.flakes(&[]).next().unwrap().y - held.y;
            assert!((moved - 10.27347186416496 * speed * 0.1).abs() < 1e-10);
        }
    }

    #[test]
    fn avoids_controls_recycles_and_reseeds_only_on_width_change() {
        let mut snow = Snow::new(Layer::TopBar);
        snow.update(ms(0), Still, 1000., 100., 1.);
        let f = snow.flakes(&[]).next().unwrap();
        let blocked = [Bounds {
            left: f.x + 3.,
            top: f.y,
            right: f.x + 5.,
            bottom: f.y + 10.,
        }];
        assert!(!snow.flakes(&blocked).any(|p| p == f));
        snow.update(ms(1), Still, 1000., 200., 1.);
        assert_eq!(snow.flakes(&[]).next(), Some(f));
        snow.update(ms(2), Still, 1000., 20., 1.);
        assert_eq!(snow.flakes(&[]).next().unwrap().y, -4.);
        snow.update(ms(3), Still, 999., 20., 1.);
        assert!(snow.flakes(&[]).next().unwrap().y >= 0.);
        snow.update(ms(4), Hidden, 999., 20., 1.);
        assert_eq!(snow.flakes(&[]).count(), 0);
    }

    #[test]
    fn lights_and_street() {
        assert_eq!(glint(Running, ms(0), 0.), 0.48);
        assert_eq!(glint(Running, ms(1800), 0.), 1.);
        assert_eq!(glint(Still, ms(0), 0.), 1.);
        let mut lights = StatusLights::default();
        let first = lights.update(ms(1000), Running, 12).to_vec();
        assert!(first.contains(&0.45));
        assert_eq!(lights.update(ms(1699), Running, 12), first);
        assert_ne!(lights.update(ms(1700), Running, 12), first);
        assert_eq!(lights.update(ms(1701), Hidden, 12), [1.; 12]);
        assert_eq!(street_layout(1440., 1000., 1.).bottom_padding, 254.);
        assert_eq!(street_layout(939., 600., 1.).side_share, 0.);
    }
}
