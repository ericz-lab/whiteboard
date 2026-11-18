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

    /// The stroke colour for a theme, as RGB.
    pub fn rgb(self, theme: Theme) -> [u8; 3] {
        let light = theme == Theme::Light;
        let hex: u32 = match self {
            Color::Black if light => 0x1d1d1d,
            Color::Black => 0xf2f2f2,
            Color::Grey if light => 0x9fa8b2,
            Color::Grey => 0x9398b0,
            Color::LightViolet if light => 0xe085f4,
            Color::LightViolet => 0xe599f7,
            Color::Violet if light => 0xae3ec9,
            Color::Violet => 0xc77cff,
            Color::Blue if light => 0x4465e9,
            Color::Blue => 0x4f72fc,
            Color::LightBlue if light => 0x4ba1f1,
            Color::LightBlue => 0x5fb3f8,
            Color::Yellow if light => 0xf1ac4b,
            Color::Yellow => 0xffc034,
            Color::Orange if light => 0xe16919,
            Color::Orange => 0xf76707,
            Color::Green if light => 0x099268,
            Color::Green => 0x2f9e77,
            Color::LightGreen if light => 0x4cb05e,
            Color::LightGreen => 0x40c057,
            Color::LightRed if light => 0xf87777,
            Color::LightRed => 0xff8787,
            Color::Red if light => 0xe03131,
            Color::Red => 0xfa5252,
            Color::White => 0xffffff,
        };
        [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8]
    }

    pub fn hex(self, theme: Theme) -> String {
        hex(self.rgb(theme))
    }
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
    /// The paper the drawing sits on.
    pub fn paper(self) -> [u8; 3] {
        match self {
            Theme::Light => [0xfb, 0xfb, 0xfa],
            Theme::Dark => [0x1b, 0x1b, 0x1e],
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

    /// The opaque fill colour for a stroke colour, or `None` for no fill.
    pub fn rgb(self, color: Color, theme: Theme) -> Option<[u8; 3]> {
        let paper = theme.paper();
        let c = color.rgb(theme);
        let tint = if theme == Theme::Light { 0.2 } else { 0.28 };
        match self {
            Fill::None => None,
            Fill::Semi => Some(paper),
            Fill::Solid | Fill::Pattern => Some(mix(paper, c, tint)),
            Fill::Fill => Some(mix(paper, c, 0.85)),
        }
    }

    /// Distance between hatch lines, in canvas units; `None` without hatching.
    pub fn hatch_spacing(self) -> Option<f32> {
        (self == Fill::Pattern).then_some(8.0)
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
            Size::S => 1.5,
            Size::M => 2.5,
            Size::L => 4.0,
            Size::Xl => 7.0,
        }
    }
    pub fn font_px(self) -> f32 {
        match self {
            Size::S => 16.0,
            Size::M => 22.0,
            Size::L => 30.0,
            Size::Xl => 44.0,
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

    /// Dash and gap lengths for a stroke width; empty for a continuous line.
    pub fn pattern(self, width: f32) -> Vec<f32> {
        match self {
            Dash::Draw | Dash::Solid => vec![],
            Dash::Dashed => vec![width * 4.0, width * 3.0],
            Dash::Dotted => vec![width * 0.1, width * 2.5],
        }
    }

    /// How far a hand-drawn line strays from its path, for a stroke width.
    pub fn wobble(self, width: f32) -> Option<f32> {
        (self == Dash::Draw).then(|| (0.9 + width * 0.25).min(2.6))
    }
}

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
