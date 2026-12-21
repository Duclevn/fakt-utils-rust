//! The value types of ph-pdf-layout: colours, sizes, margins, borders, widths and alignments.

/// `PLColor`: an RGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const BLACK: Color = Color { r: 0, g: 0, b: 0 };
    pub const WHITE: Color = Color { r: 255, g: 255, b: 255 };
    pub const GRAY: Color = Color { r: 128, g: 128, b: 128 };

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color { r, g, b }
    }

    pub const fn gray(v: u8) -> Self {
        Color { r: v, g: v, b: v }
    }

    /// The colour as six hex digits, as phlox's `_getHexColor`.
    pub fn hex(&self) -> String {
        format!("{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Parses six hex digits.
    pub fn from_hex(s: &str) -> Option<Self> {
        if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let p = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
        Some(Color { r: p(0)?, g: p(2)?, b: p(4)? })
    }
}

/// `SizeSpec`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

impl Size {
    pub const ZERO: Size = Size { w: 0.0, h: 0.0 };
    pub const MAX: Size = Size { w: f32::MAX, h: f32::MAX };

    pub const fn new(w: f32, h: f32) -> Self {
        Size { w, h }
    }
}

/// A margin or a padding (`MarginSpec`, `PaddingSpec`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sides {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Sides {
    pub const fn all(v: f32) -> Self {
        Sides { top: v, right: v, bottom: v, left: v }
    }
    pub fn x_sum(&self) -> f32 {
        self.left + self.right
    }
    pub fn y_sum(&self) -> f32 {
        self.top + self.bottom
    }
}

/// `BorderStyleSpec` (solid lines only).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderStyle {
    pub color: Color,
    pub width: f32,
}

impl BorderStyle {
    pub const fn new(color: Color, width: f32) -> Self {
        BorderStyle { color, width }
    }
}

/// `BorderSpec`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Border {
    pub top: Option<BorderStyle>,
    pub right: Option<BorderStyle>,
    pub bottom: Option<BorderStyle>,
    pub left: Option<BorderStyle>,
}

impl Border {
    fn w(b: &Option<BorderStyle>) -> f32 {
        b.map(|b| b.width).unwrap_or(0.0)
    }
    pub fn top_width(&self) -> f32 {
        Self::w(&self.top)
    }
    pub fn right_width(&self) -> f32 {
        Self::w(&self.right)
    }
    pub fn bottom_width(&self) -> f32 {
        Self::w(&self.bottom)
    }
    pub fn left_width(&self) -> f32 {
        Self::w(&self.left)
    }
    pub fn x_sum(&self) -> f32 {
        self.left_width() + self.right_width()
    }
    pub fn y_sum(&self) -> f32 {
        self.top_width() + self.bottom_width()
    }
    pub fn has_any(&self) -> bool {
        self.top.is_some() || self.right.is_some() || self.bottom.is_some() || self.left.is_some()
    }
    pub fn has_all_equal(&self) -> bool {
        self.top.is_some() && self.top == self.right && self.top == self.bottom && self.top == self.left
    }
}

/// `WidthSpec`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WidthSpec {
    Abs(f32),
    Perc(f32),
    Star,
    Auto,
}

impl WidthSpec {
    pub fn is_absolute(&self) -> bool {
        matches!(self, WidthSpec::Abs(_) | WidthSpec::Perc(_))
    }
    pub fn effective(&self, avail: f32) -> f32 {
        match *self {
            WidthSpec::Abs(v) => v.min(avail),
            WidthSpec::Perc(p) => avail * p / 100f32,
            _ => avail,
        }
    }
}

/// `EHorzAlignment`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HAlign {
    #[default]
    Left,
    Center,
    Right,
    Justify,
    Block,
}

impl HAlign {
    /// `IPLHasHorizontalAlignment.getIndentX`.
    pub fn indent(&self, avail: f32, elem: f32) -> f32 {
        match self {
            HAlign::Center => ((avail - elem) / 2f32).max(0.0),
            HAlign::Right => (avail - elem).max(0.0),
            _ => 0.0,
        }
    }
}

/// `EVertAlignment`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VAlign {
    #[default]
    Top,
    Middle,
    Bottom,
}

impl VAlign {
    pub fn indent(&self, avail: f32, elem: f32) -> f32 {
        match self {
            VAlign::Top => 0.0,
            VAlign::Middle => ((avail - elem) / 2f32).max(0.0),
            VAlign::Bottom => (avail - elem).max(0.0),
        }
    }
}

/// A font of the document (an index into the fonts given to the renderer) with size and colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontSpec {
    pub font: usize,
    pub size: f32,
    pub color: Color,
}

impl FontSpec {
    pub const fn new(font: usize, size: f32, color: Color) -> Self {
        FontSpec { font, size, color }
    }
    pub fn with_color(self, color: Color) -> Self {
        FontSpec { color, ..self }
    }
    pub fn with_size(self, size: f32) -> Self {
        FontSpec { size, ..self }
    }
    pub fn with_font(self, font: usize) -> Self {
        FontSpec { font, ..self }
    }
}

/// `PLFontFamily`: the four styles of a family.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontFamily {
    pub regular: usize,
    pub bold: usize,
    pub italic: usize,
    pub bold_italic: usize,
}

impl FontFamily {
    pub fn resolve(&self, bold: bool, italic: bool) -> usize {
        match (bold, italic) {
            (true, true) => self.bold_italic,
            (true, false) => self.bold,
            (false, true) => self.italic,
            _ => self.regular,
        }
    }
}
