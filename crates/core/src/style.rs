//! Named styles. A shape stores names (`blue`, `semi`, `m`), never pixels or hex, so the same
//! drawing reads well in a light and a dark theme and the palette can be tuned later.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Color {
    /// The text colour: near black on light paper, near white on dark. Stored as `ink` before.
    #[default]
    #[serde(alias = "ink")]
    Black,
    Grey,
    LightViolet,
    Violet,
    Blue,
    LightBlue,
    Yellow,
    Orange,
    Green,
    LightGreen,
    LightRed,
    Red,
    White,
}

impl Color {
    /// In the order of the style panel, four to a row.
    pub const ALL: [Color; 13] = [
        Color::Black,
        Color::Grey,
        Color::LightViolet,
        Color::Violet,
        Color::Blue,
        Color::LightBlue,
        Color::Yellow,
        Color::Orange,
        Color::Green,
        Color::LightGreen,
        Color::LightRed,
        Color::Red,
        Color::White,
    ];

    /// The colour's tones for a theme: (solid = stroke and "fill", semi = light tint, pattern =
    /// hatch ink, note fill). Values from the reference palette (docs/reference-spec.md 1.6, 1.7).
    fn tones(self, theme: Theme) -> [u32; 4] {
        let light = theme == Theme::Light;
        match self {
            Color::Black if light => [0x1d1d1d, 0xe8e8e8, 0x494949, 0xfce19c],
            Color::Black => [0xf2f2f2, 0x2c3036, 0x989898, 0x2c2c2c],
            Color::Grey if light => [0x9fa8b2, 0xeceef0, 0xbcc3c9, 0xc0cad3],
            Color::Grey => [0x9398b0, 0x33373c, 0x7c8187, 0x56595f],
            Color::LightViolet if light => [0xe085f4, 0xf5eafa, 0xe9acf8, 0xdfb0f9],
            Color::LightViolet => [0xe599f7, 0x383442, 0x9770a9, 0x762f8e],
            Color::Violet if light => [0xae3ec9, 0xecdcf2, 0xbd63d3, 0xdb91fd],
            Color::Violet => [0xae3ec9, 0x342938, 0x763a8b, 0x5f1c70],
            Color::Blue if light => [0x4465e9, 0xdce1f8, 0x6681ee, 0x8aa3ff],
            Color::Blue => [0x4f72fc, 0x262d40, 0x3a4b9e, 0x2a3f98],
            Color::LightBlue if light => [0x4ba1f1, 0xddedfa, 0x6fbbf8, 0x9bc4fd],
            Color::LightBlue => [0x4dabf7, 0x2a3642, 0x4d7aa9, 0x1f5495],
            Color::Yellow if light => [0xf1ac4b, 0xf9f0e6, 0xfecb92, 0xfed49a],
            Color::Yellow => [0xffc034, 0x3b352b, 0xfecb92, 0x8a5e1c],
            Color::Orange if light => [0xe16919, 0xf8e2d4, 0xf78438, 0xfaa475],
            Color::Orange => [0xf76707, 0x3b2e27, 0x9f552d, 0x7c3905],
            Color::Green if light => [0x099268, 0xd3e9e3, 0x39a785, 0x6fc896],
            Color::Green => [0x099268, 0x253231, 0x366a53, 0x014429],
            Color::LightGreen if light => [0x4cb05e, 0xdbf0e0, 0x65cb78, 0x98d08a],
            Color::LightGreen => [0x40c057, 0x2a3830, 0x4e874e, 0x21581d],
            Color::LightRed if light => [0xf87777, 0xf4dadb, 0xfe9e9e, 0xf7a5a1],
            Color::LightRed => [0xff8787, 0x3c2b2b, 0xa56767, 0x7a3333],
            Color::Red if light => [0xe03131, 0xf4dadb, 0xe55959, 0xfc8282],
            Color::Red => [0xe03131, 0x382726, 0x8f3734, 0x7e201f],
            Color::White if light => [0xffffff, 0xf5f5f5, 0xf9f9f9, 0xffffff],
            Color::White => [0xf3f3f3, 0xf5f5f5, 0xf9f9f9, 0xeaeaea],
        }
    }

    /// The stroke colour for a theme, as RGB.
    pub fn rgb(self, theme: Theme) -> [u8; 3] {
        rgb(self.tones(theme)[0])
    }
    /// The light tint ("solid" fill).
    pub fn semi(self, theme: Theme) -> [u8; 3] {
        rgb(self.tones(theme)[1])
    }
    /// The ink of the hatch pattern.
    pub fn pattern(self, theme: Theme) -> [u8; 3] {
        rgb(self.tones(theme)[2])
    }
    /// A sticky note's paper.
    pub fn note_fill(self, theme: Theme) -> [u8; 3] {
        rgb(self.tones(theme)[3])
    }
    /// Text on a sticky note of this colour.
    pub fn note_text(self, theme: Theme) -> [u8; 3] {
        match (theme, self) {
            (Theme::Light, _) => [0, 0, 0],
            (Theme::Dark, Color::White) => rgb(0x1d1d1d),
            (Theme::Dark, _) => rgb(0xf2f2f2),
        }
    }

    /// The highlighter ink (sRGB values of the reference palette).
    pub fn highlight(self, theme: Theme) -> [u8; 3] {
        let light = theme == Theme::Light;
        rgb(match self {
            Color::Black | Color::Yellow if light => 0xfddd00,
            Color::Black | Color::Yellow => 0xd2b700,
            Color::Grey if light => 0xcbe7f1,
            Color::Grey => 0x9cb4cb,
            Color::LightViolet if light => 0xff88ff,
            Color::LightViolet => 0xc400c7,
            Color::Violet if light => 0xc77cff,
            Color::Violet => 0x9e00ee,
            Color::Blue if light => 0x10acff,
            Color::Blue => 0x0079d2,
            Color::LightBlue if light => 0x00f4ff,
            Color::LightBlue => 0x00bdc8,
            Color::Orange if light => 0xffa500,
            Color::Orange => 0xd07a00,
            Color::Green if light => 0x00ffc8,
            Color::Green => 0x009774,
            Color::LightGreen if light => 0x65f641,
            Color::LightGreen => 0x00a000,
            Color::LightRed if light => 0xff7fa3,
            Color::LightRed => 0xdb005b,
            Color::Red if light => 0xff636e,
            Color::Red => 0xde002c,
            Color::White => 0xffffff,
        })
    }

    pub fn hex(self, theme: Theme) -> String {
        hex(self.rgb(theme))
    }
}

/// A frame's look: (body fill, outline and heading stroke, heading fill, heading text). Frames
/// use the black entry of the palette whatever their colour, as the reference does by default.
pub fn frame_tones(theme: Theme) -> [[u8; 3]; 4] {
    match theme {
        Theme::Light => [rgb(0xffffff), rgb(0x717171), rgb(0xffffff), rgb(0x000000)],
        Theme::Dark => [rgb(0x0c0c0c), rgb(0x5c5c5c), rgb(0x252525), rgb(0xf2f2f2)],
    }
}

fn rgb(hex: u32) -> [u8; 3] {
    [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8]
}

pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// `a` moved towards `b` by `t` (0 = `a`, 1 = `b`).
pub fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

impl Theme {
    /// The canvas behind the drawing.
    pub fn paper(self) -> [u8; 3] {
        match self {
            Theme::Light => [0xf9, 0xfa, 0xfb],
            Theme::Dark => [0x10, 0x10, 0x11],
        }
    }
    /// The near-paper "solid" of the theme: the semi fill, and the ground under a pattern.
    pub fn solid(self) -> [u8; 3] {
        match self {
            Theme::Light => [0xfc, 0xff, 0xfe],
            Theme::Dark => [0x01, 0x04, 0x03],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fill {
    /// See-through.
    #[default]
    None,
    /// The paper's colour: hides what is behind, keeps the outline alone.
    Semi,
    /// A light tint of the stroke colour.
    Solid,
    /// The tint with diagonal hatching.
    Pattern,
    /// The stroke colour itself.
    Fill,
}

impl Fill {
    pub const ALL: [Fill; 5] = [
        Fill::None,
        Fill::Semi,
        Fill::Solid,
        Fill::Pattern,
        Fill::Fill,
    ];

    /// The opaque fill colour for a stroke colour, or `None` for no fill. A pattern fill is the
    /// theme's solid with the hatch ([`crate::geom::pattern_dashes`]) drawn over it.
    pub fn rgb(self, color: Color, theme: Theme) -> Option<[u8; 3]> {
        match self {
            Fill::None => None,
            Fill::Semi | Fill::Pattern => Some(theme.solid()),
            Fill::Solid => Some(color.semi(theme)),
            Fill::Fill => Some(color.rgb(theme)),
        }
    }

    pub fn hatched(self) -> bool {
        self == Fill::Pattern
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    S,
    #[default]
    M,
    L,
    Xl,
}

impl Size {
    pub const ALL: [Size; 4] = [Size::S, Size::M, Size::L, Size::Xl];

    pub fn stroke_width(self) -> f32 {
        match self {
            Size::S => 2.0,
            Size::M => 3.5,
            Size::L => 5.0,
            Size::Xl => 10.0,
        }
    }
    /// The highlighter's width: 16 × the text multiplier × 1.12.
    pub fn highlight_width(self) -> f32 {
        match self {
            Size::S => 20.16,
            Size::M => 26.88,
            Size::L => 40.32,
            Size::Xl => 49.28,
        }
    }
    /// A text shape's font size.
    pub fn font_px(self) -> f32 {
        match self {
            Size::S => 18.0,
            Size::M => 24.0,
            Size::L => 36.0,
            Size::Xl => 44.0,
        }
    }
    /// A geo shape's or note's label.
    pub fn label_px(self) -> f32 {
        match self {
            Size::S => 18.0,
            Size::M => 22.0,
            Size::L => 26.0,
            Size::Xl => 32.0,
        }
    }
    /// An arrow's label.
    pub fn arrow_label_px(self) -> f32 {
        match self {
            Size::S => 18.0,
            Size::M => 20.0,
            Size::L => 24.0,
            Size::Xl => 28.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dash {
    /// Hand drawn: a solid line with a slight, repeatable wobble.
    #[default]
    Draw,
    Solid,
    Dashed,
    Dotted,
}

impl Dash {
    /// In the order of the style panel.
    pub const ALL: [Dash; 4] = [Dash::Draw, Dash::Dashed, Dash::Dotted, Dash::Solid];

    /// Dash and gap lengths for a stroke width; empty for a continuous line. (An approximation
    /// of the reference's per-edge "perfect" dashes: dash 2 × width, dot every 2 × width.)
    pub fn pattern(self, width: f32) -> Vec<f32> {
        match self {
            Dash::Draw | Dash::Solid => vec![],
            Dash::Dashed => vec![width * 2.0, width * 2.0],
            Dash::Dotted => vec![width * 0.01, width * 2.0],
        }
    }
}

/// Opacity steps of the style panel's slider, in percent.
pub const OPACITY_STEPS: [u8; 5] = [10, 25, 50, 75, 100];

/// Opacity in percent, 10 to 100.
pub const MIN_OPACITY: u8 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub color: Color,
    pub fill: Fill,
    pub size: Size,
    pub dash: Dash,
    /// Percent; values outside 10–100 are read as the nearest end.
    pub opacity: u8,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            color: Color::default(),
            fill: Fill::default(),
            size: Size::default(),
            dash: Dash::default(),
            opacity: 100,
        }
    }
}

impl Style {
    /// Opacity as a factor, 0.1 to 1.
    pub fn alpha(&self) -> f32 {
        f32::from(self.opacity.clamp(MIN_OPACITY, 100)) / 100.0
    }
}
