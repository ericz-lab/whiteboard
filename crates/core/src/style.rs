//! Named styles. A shape stores names (`blue`, `semi`, `m`), never pixels or hex, so the same
//! drawing reads well in a light and a dark theme and the palette can be tuned later.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Color {
    #[default]
    Ink,
    Grey,
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Violet,
}

impl Color {
    pub const ALL: [Color; 8] = [
        Color::Ink,
        Color::Grey,
        Color::Red,
        Color::Orange,
        Color::Yellow,
        Color::Green,
        Color::Blue,
        Color::Violet,
    ];

    /// The stroke colour for a theme, as RGB.
    pub fn rgb(self, theme: Theme) -> [u8; 3] {
        match (self, theme) {
            (Color::Ink, Theme::Light) => [0x1d, 0x1d, 0x1f],
            (Color::Ink, Theme::Dark) => [0xec, 0xec, 0xee],
            (Color::Grey, Theme::Light) => [0x86, 0x86, 0x8b],
            (Color::Grey, Theme::Dark) => [0x9a, 0x9a, 0xa0],
            (Color::Red, Theme::Light) => [0xe0, 0x3e, 0x44],
            (Color::Red, Theme::Dark) => [0xff, 0x6b, 0x70],
            (Color::Orange, Theme::Light) => [0xe8, 0x6a, 0x10],
            (Color::Orange, Theme::Dark) => [0xff, 0x91, 0x47],
            (Color::Yellow, Theme::Light) => [0xd9, 0x9a, 0x00],
            (Color::Yellow, Theme::Dark) => [0xff, 0xd3, 0x3d],
            (Color::Green, Theme::Light) => [0x22, 0x9a, 0x5c],
            (Color::Green, Theme::Dark) => [0x4c, 0xd4, 0x8e],
            (Color::Blue, Theme::Light) => [0x1f, 0x6f, 0xd1],
            (Color::Blue, Theme::Dark) => [0x5c, 0xa8, 0xff],
            (Color::Violet, Theme::Light) => [0x7e, 0x4c, 0xc4],
            (Color::Violet, Theme::Dark) => [0xb9, 0x8a, 0xf2],
        }
    }

    pub fn hex(self, theme: Theme) -> String {
        let [r, g, b] = self.rgb(theme);
        format!("#{r:02x}{g:02x}{b:02x}")
    }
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
    #[default]
    None,
    Semi,
    Solid,
}

impl Fill {
    pub const ALL: [Fill; 3] = [Fill::None, Fill::Semi, Fill::Solid];

    /// Opacity of the fill tint over the paper; `None` paints nothing.
    pub fn alpha(self) -> Option<f32> {
        match self {
            Fill::None => None,
            Fill::Semi => Some(0.14),
            Fill::Solid => Some(0.42),
        }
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
    #[default]
    Solid,
    Dashed,
    Dotted,
}

impl Dash {
    pub const ALL: [Dash; 3] = [Dash::Solid, Dash::Dashed, Dash::Dotted];

    /// Dash and gap lengths for a stroke width; empty for a solid line.
    pub fn pattern(self, width: f32) -> Vec<f32> {
        match self {
            Dash::Solid => vec![],
            Dash::Dashed => vec![width * 4.0, width * 3.0],
            Dash::Dotted => vec![width * 0.1, width * 2.5],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub color: Color,
    pub fill: Fill,
    pub size: Size,
    pub dash: Dash,
}
