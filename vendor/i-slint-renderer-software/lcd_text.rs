// Fakt-utils: the smoothing of text that Windows calls ClearType, which Slint's software renderer does not have.
// The other changes to this copy are marked "Fakt-utils" and are in ../i-slint-renderer-software.patch.

use crate::draw_functions::TargetPixel;
use crate::Color;
use core::sync::atomic::{AtomicU8, Ordering};

/// How glyphs of vector fonts are drawn.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(u8)]
pub enum TextSmoothing {
    /// As Slint does: shades of gray, not fitted to the pixels.
    #[default]
    Plain,
    /// Shades of gray, strokes fitted to the rows of pixels by the font's own instructions.
    Gray,
    /// Fitted, and each of a pixel's red, green and blue stripes, from left to right, covered on its own.
    Rgb,
    /// The same for a screen whose stripes are blue, green and red.
    Bgr,
}

static SMOOTHING: AtomicU8 = AtomicU8::new(0);

/// Chooses the smoothing of the text drawn from now on.
pub fn set_text_smoothing(smoothing: TextSmoothing) {
    SMOOTHING.store(smoothing as u8, Ordering::Relaxed);
}

pub(crate) fn text_smoothing() -> TextSmoothing {
    match SMOOTHING.load(Ordering::Relaxed) {
        1 => TextSmoothing::Gray,
        2 => TextSmoothing::Rgb,
        3 => TextSmoothing::Bgr,
        _ => TextSmoothing::Plain,
    }
}

/// How bright a color is, in few steps: a glyph is kept once for each.
pub(crate) fn shade([r, g, b]: [u8; 3]) -> u8 {
    ((r as u32 * 54 + g as u32 * 183 + b as u32 * 19) >> 8) as u8 >> 5
}

/// Where a pixel's red and blue stripes are, seen from its middle: the outline is moved the other way.
pub(crate) fn stripes(smoothing: TextSmoothing) -> swash::zeno::Format {
    const THIRD: f32 = 1. / 3.;
    match smoothing {
        TextSmoothing::Plain | TextSmoothing::Gray => swash::zeno::Format::Alpha,
        TextSmoothing::Rgb => swash::zeno::Format::CustomSubpixel([THIRD, 0., -THIRD]),
        TextSmoothing::Bgr => swash::zeno::Format::CustomSubpixel([-THIRD, 0., THIRD]),
    }
}

/// What makes JavaFX's text and this one look equally heavy, found by comparing their pixels.
const GAMMA: f32 = 1.2;
/// Dark text is made a little stronger than that.
const CONTRAST: f32 = 0.25;

/// Changes the coverage so that text of this shade looks as heavy as its strokes are wide: the numbers of a
/// color do not grow as its light does, so a plain mix of text and ground is too thin or too bold.
pub(crate) fn strengthen(coverage: &mut [u8], shade: u8) {
    static TABLES: std::sync::OnceLock<[[u8; 256]; 8]> = std::sync::OnceLock::new();
    let tables = TABLES.get_or_init(|| core::array::from_fn(|shade| core::array::from_fn(|c| strengthened(shade, c))));
    let table = &tables[shade as usize & 7];
    for c in coverage {
        *c = table[*c as usize];
    }
}

/// The ground is taken to be as dark as the text is bright.
fn strengthened(shade: usize, coverage: usize) -> u8 {
    let (text, c) = ((shade as f32 + 0.5) / 8., coverage as f32 / 255.);
    let ground = 1. - text;
    let c = c + CONTRAST * ground * c * (1. - c);
    let mixed = (text.powf(GAMMA) * c + ground.powf(GAMMA) * (1. - c)).powf(1. / GAMMA);
    ((mixed - ground) / (text - ground) * 255. + 0.5) as u8
}

/// Draws `color` over the pixels, each channel covered by its own byte of `coverage` (four bytes a pixel,
/// the last one unused).
pub(crate) fn draw_line<T: TargetPixel>(pixels: &mut [T], coverage: &[u8], color: Color, alpha: u8) {
    let text = [color.red(), color.green(), color.blue()];
    let layout = Layout::of::<T>();
    for (pixel, c) in pixels.iter_mut().zip(coverage.as_chunks::<4>().0) {
        let c = [c[0], c[1], c[2]].map(|c| (c as u16 * alpha as u16 / 255) as u8);
        if c == [0; 3] {
            continue;
        }
        if let Some(mixed) = layout.as_ref().and_then(|layout| layout.mix(*pixel, text, c)) {
            *pixel = mixed;
        } else {
            let gray = (c.iter().map(|&c| c as u16).sum::<u16>() / 3) as u8;
            pixel.blend(Color::from_argb_u8(gray, text[0], text[1], text[2]).into());
        }
    }
}

/// Where a pixel type of four bytes keeps its channels. `TargetPixel` can only mix all three alike, and the
/// window's pixel type is private to `i-slint-backend-winit`.
struct Layout {
    shifts: [u32; 3],
    /// The bits that are no color, in an opaque pixel.
    opaque: u32,
}

impl Layout {
    fn of<T: TargetPixel>() -> Option<Self> {
        let black = bits(T::from_rgb(0, 0, 0))?;
        let shift = |pixel: T| {
            let set = bits(pixel)? ^ black;
            let shift = set.trailing_zeros();
            (shift < 32 && set == 0xff << shift).then_some(shift)
        };
        let shifts = [shift(T::from_rgb(255, 0, 0))?, shift(T::from_rgb(0, 255, 0))?, shift(T::from_rgb(0, 0, 255))?];
        Some(Self { shifts, opaque: black })
    }

    /// `None` over a pixel that is not opaque: one alpha cannot say three coverages.
    fn mix<T: TargetPixel>(&self, pixel: T, text: [u8; 3], coverage: [u8; 3]) -> Option<T> {
        let below = bits(pixel)?;
        let mut mixed = self.opaque;
        let mut colors = 0;
        for i in 0..3 {
            let shift = self.shifts[i];
            colors |= 0xff << shift;
            let (b, t, c) = ((below >> shift) & 0xff, text[i] as u32, coverage[i] as u32);
            mixed |= ((b * (255 - c) + t * c + 127) / 255) << shift;
        }
        if below & !colors != self.opaque {
            return None;
        }
        // SAFETY: `bits` found that `T` has four bytes, and `mixed` differs from a valid pixel only in
        // the bytes of its channels, which take any value.
        Some(unsafe { core::mem::transmute_copy::<u32, T>(&mixed) })
    }
}

/// The four bytes of a pixel; `None` for a type of another size.
fn bits<T: TargetPixel>(pixel: T) -> Option<u32> {
    // SAFETY: the size is the same. All pixel types of four bytes that are drawn here, the window's (`u32`)
    // and `PremultipliedRgbaColor` (`[u8; 4]`), are without padding.
    (size_of::<T>() == 4).then(|| unsafe { core::mem::transmute_copy::<T, u32>(&pixel) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PremultipliedRgbaColor;

    #[test]
    fn nothing_and_all_stay_as_they_are() {
        for shade in 0..8 {
            let mut coverage = [0, 128, 255];
            strengthen(&mut coverage, shade);
            assert_eq!((coverage[0], coverage[2]), (0, 255));
            assert!((90..170).contains(&coverage[1]));
        }
    }

    #[test]
    fn each_channel_is_covered_on_its_own() {
        #[derive(Clone, Copy, PartialEq, Debug)]
        struct Window(u32);
        impl TargetPixel for Window {
            fn blend(&mut self, _: PremultipliedRgbaColor) {
                unreachable!()
            }
            fn from_rgb(r: u8, g: u8, b: u8) -> Self {
                Self(0xff << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32)
            }
        }
        let mut pixels = [Window::from_rgb(10, 20, 30); 2];
        draw_line(&mut pixels, &[255, 0, 0, 0, 0, 0, 255, 0], Color::from_rgb_u8(200, 210, 220), 255);
        assert_eq!(pixels, [Window::from_rgb(200, 20, 30), Window::from_rgb(10, 20, 220)]);

        // Over a pixel that is not opaque it is gray.
        let mut clear = [PremultipliedRgbaColor::background()];
        draw_line(&mut clear, &[255, 0, 0, 0], Color::from_rgb_u8(255, 255, 255), 255);
        assert_eq!((clear[0].red, clear[0].green, clear[0].blue, clear[0].alpha), (85, 85, 85, 85));
    }
}
