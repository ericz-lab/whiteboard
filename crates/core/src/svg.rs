//! SVG export. Deterministic: the same document gives the same bytes, so exports can be
//! compared against recorded files in tests.

use std::fmt::Write as _;

use crate::geom::{Rect, Vec2};
use crate::model::{Document, Kind, Shape};
use crate::render::{Prim, shape_prims};
use crate::style::{Theme, hex};

pub use crate::render::arrow_head;

/// Line height as a multiple of the font size; the editor lays text out with the same value.
pub const LINE_HEIGHT: f32 = 1.35;
/// Inner padding of a sticky note and of a shape's label.
pub const NOTE_PADDING: f32 = 16.0;
pub const LABEL_PADDING: f32 = 16.0;
pub const FONT_FAMILY: &str =
    "'Shantell Sans', 'LXGW WenKai', 'Kaiti SC', KaiTi, 'Segoe Print', cursive";
const MARGIN: f32 = 32.0;

pub fn export(doc: &Document, theme: Theme) -> String {
    let area = doc.content_bounds().map_or_else(
        || Rect::from_min_size(Vec2::ZERO, Vec2::new(100.0, 100.0)),
        |r| r.expand(MARGIN),
    );
    let [r, g, b] = theme.paper();
    let mut out = String::new();
    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{} {} {} {}" width="{}" height="{}">"#,
        num(area.min.x),
        num(area.min.y),
        num(area.width()),
        num(area.height()),
        num(area.width()),
        num(area.height()),
    );
    let _ = write!(
        out,
        r##"<rect x="{}" y="{}" width="{}" height="{}" fill="#{r:02x}{g:02x}{b:02x}"/>"##,
        num(area.min.x),
        num(area.min.y),
        num(area.width()),
        num(area.height()),
    );
    for shape in &doc.shapes {
        let opacity = shape.style.alpha();
        if opacity < 1.0 {
            let _ = write!(out, r#"<g opacity="{}">"#, num(opacity));
            shape_svg(&mut out, doc, shape, theme);
            out.push_str("</g>");
        } else {
            shape_svg(&mut out, doc, shape, theme);
        }
    }
    out.push_str("</svg>");
    out
}

fn prim_svg(out: &mut String, prim: &Prim) {
    match prim {
        Prim::Fill { poly, color } => {
            let _ = write!(
                out,
                r#"<path d="{}Z" fill="{}"/>"#,
                line_path(poly),
                hex(*color)
            );
        }
        Prim::Stroke {
            pts,
            closed,
            width,
            color,
            dash,
            smooth,
        } => {
            let mut d = if *smooth {
                smooth_path(pts)
            } else {
                line_path(pts)
            };
            if *closed {
                d.push('Z');
            }
            let attrs = stroke_attrs(&hex(*color), *width, dash);
            let _ = write!(out, r#"<path d="{d}" fill="none" {attrs}/>"#);
        }
        Prim::Segments { segs, width, color } => {
            if segs.is_empty() {
                return;
            }
            let mut d = String::new();
            for (a, b) in segs {
                let _ = write!(d, "M{} {}L{} {}", num(a.x), num(a.y), num(b.x), num(b.y));
            }
            let _ = write!(
                out,
                r#"<path d="{d}" fill="none" stroke="{}" stroke-width="{}" stroke-linecap="round"/>"#,
                hex(*color),
                num(*width)
            );
        }
    }
}

fn shape_svg(out: &mut String, doc: &Document, s: &Shape, theme: Theme) {
    for prim in shape_prims(doc, s, theme) {
        prim_svg(out, &prim);
    }
    let color = s.style.color.hex(theme);
    match &s.kind {
        Kind::Geo { rect, label, .. } => {
            if !label.is_empty() {
                let font = s.style.size.label_px();
                let lines = wrap(label, rect.width() - 2.0 * LABEL_PADDING, font);
                text_block(
                    out,
                    &lines,
                    rect.center(),
                    font,
                    &color,
                    Anchor::Center,
                    None,
                );
            }
        }
        Kind::Note { rect, text } => {
            let _ = write!(
                out,
                r#"<rect x="{}" y="{}" width="{}" height="{}" rx="6" fill="{}" stroke="{}" stroke-opacity="0.12"/>"#,
                num(rect.min.x),
                num(rect.min.y),
                num(rect.width()),
                num(rect.height()),
                hex(s.style.color.note_fill(theme)),
                hex([0x90, 0x90, 0x90]),
            );
            if !text.is_empty() {
                let font = s.style.size.label_px();
                let ink = hex(s.style.color.note_text(theme));
                let lines = wrap(text, rect.width() - 2.0 * NOTE_PADDING, font);
                text_block(out, &lines, rect.center(), font, &ink, Anchor::Center, None);
            }
        }
        Kind::Text { rect, text } => {
            let font = s.style.size.font_px();
            let lines: Vec<String> = text.lines().map(str::to_owned).collect();
            text_block(out, &lines, rect.min, font, &color, Anchor::TopLeft, None);
        }
        Kind::Arrow { label, .. } => {
            if !label.is_empty() {
                let (a, b) = doc.arrow_points(s).unwrap_or_default();
                let font = s.style.size.arrow_label_px();
                let lines = wrap(label, 240.0, font);
                let paper = hex(theme.paper());
                text_block(
                    out,
                    &lines,
                    (a + b) / 2.0,
                    font,
                    &color,
                    Anchor::Center,
                    Some(&paper),
                );
            }
        }
        Kind::Line { .. } | Kind::Pen { .. } => {}
    }
}

fn stroke_attrs(color: &str, width: f32, dash: &[f32]) -> String {
    let mut s = format!(
        r#"stroke="{color}" stroke-width="{}" stroke-linecap="round" stroke-linejoin="round""#,
        num(width)
    );
    if !dash.is_empty() {
        let d: Vec<String> = dash.iter().map(|v| num(*v)).collect();
        let _ = write!(s, r#" stroke-dasharray="{}""#, d.join(" "));
    }
    s
}

#[derive(Clone, Copy, PartialEq)]
enum Anchor {
    TopLeft,
    Center,
}

fn text_block(
    out: &mut String,
    lines: &[String],
    at: Vec2,
    font: f32,
    color: &str,
    anchor: Anchor,
    halo: Option<&str>,
) {
    let lh = font * LINE_HEIGHT;
    let (x, top, text_anchor) = match anchor {
        Anchor::TopLeft => (at.x, at.y, "start"),
        Anchor::Center => (at.x, at.y - lh * lines.len() as f32 / 2.0, "middle"),
    };
    let halo = halo.map_or(String::new(), |p| {
        format!(r#" stroke="{p}" stroke-width="6" stroke-linejoin="round" paint-order="stroke""#)
    });
    let _ = write!(
        out,
        r#"<text font-family="{FONT_FAMILY}" font-size="{}" fill="{color}" text-anchor="{text_anchor}"{halo}>"#,
        num(font)
    );
    for (i, line) in lines.iter().enumerate() {
        // The baseline sits about 0.8 em into each line box.
        let y = top + lh * i as f32 + (lh - font) / 2.0 + font * 0.8;
        let _ = write!(
            out,
            r#"<tspan x="{}" y="{}">{}</tspan>"#,
            num(x),
            num(y),
            escape(line)
        );
    }
    out.push_str("</text>");
}

/// Splits text into lines no wider than `max` by an estimate of glyph widths: a CJK character is
/// one em, anything else about 0.55 em. The editor measures real glyphs; this only has to be
/// close enough for an export to read the same.
pub fn wrap(text: &str, max: f32, font: f32) -> Vec<String> {
    let max = max.max(font);
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        let mut width = 0.0;
        let mut word = String::new();
        let mut word_w = 0.0;
        let flush_word = |line: &mut String,
                          width: &mut f32,
                          word: &mut String,
                          word_w: &mut f32,
                          lines: &mut Vec<String>| {
            if *width + *word_w > max && !line.is_empty() {
                lines.push(std::mem::take(line).trim_end().to_owned());
                *width = 0.0;
            }
            line.push_str(word);
            *width += *word_w;
            word.clear();
            *word_w = 0.0;
        };
        for ch in para.chars() {
            let w = glyph_width(ch) * font;
            // A word is the unit that never splits: a run of Latin letters with its trailing
            // space, or one CJK character with any closing punctuation after it, which must
            // not start a line.
            let after_wide = word
                .chars()
                .last()
                .is_some_and(|c| is_wide(c) || no_line_start(c));
            if no_line_start(ch) {
                word.push(ch);
                word_w += w;
            } else if ch == ' ' {
                word.push(ch);
                word_w += w;
                flush_word(&mut line, &mut width, &mut word, &mut word_w, &mut lines);
            } else {
                if is_wide(ch) || after_wide {
                    flush_word(&mut line, &mut width, &mut word, &mut word_w, &mut lines);
                }
                word.push(ch);
                word_w += w;
            }
        }
        flush_word(&mut line, &mut width, &mut word, &mut word_w, &mut lines);
        lines.push(line.trim_end().to_owned());
    }
    lines
}

fn is_wide(ch: char) -> bool {
    matches!(ch as u32,
        0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x20000..=0x3FFFD)
}

fn no_line_start(ch: char) -> bool {
    "，。、；：！？）」』》〉】〕…—,.;:!?)]}".contains(ch)
}

fn glyph_width(ch: char) -> f32 {
    if is_wide(ch) { 1.0 } else { 0.55 }
}

/// A freehand stroke as quadratic curves through the midpoints of its points.
/// Straight segments through `pts`.
fn line_path(pts: &[Vec2]) -> String {
    let mut d = String::new();
    for (i, p) in pts.iter().enumerate() {
        let _ = write!(
            d,
            "{}{} {}",
            if i == 0 { 'M' } else { 'L' },
            num(p.x),
            num(p.y)
        );
    }
    d
}

pub fn smooth_path(pts: &[Vec2]) -> String {
    let mut d = String::new();
    match pts {
        [] => {}
        [p] => {
            let _ = write!(d, "M{} {}l0.01 0", num(p.x), num(p.y));
        }
        [first, rest @ ..] => {
            let _ = write!(d, "M{} {}", num(first.x), num(first.y));
            let mut prev = *first;
            for p in &rest[..rest.len().saturating_sub(1)] {
                let mid = (prev + *p) / 2.0;
                let _ = write!(
                    d,
                    "Q{} {} {} {}",
                    num(prev.x),
                    num(prev.y),
                    num(mid.x),
                    num(mid.y)
                );
                prev = *p;
            }
            if let Some(last) = rest.last() {
                let _ = write!(
                    d,
                    "Q{} {} {} {}",
                    num(prev.x),
                    num(prev.y),
                    num(last.x),
                    num(last.y)
                );
            }
        }
    }
    d
}

/// A number with at most two decimals and no trailing zeros: stable across platforms.
fn num(v: f32) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    let s = format!("{rounded:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 0x20 && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short_and_stable() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(1.256), "1.26");
        assert_eq!(num(-0.001), "0");
        assert_eq!(num(12.5), "12.5");
    }

    #[test]
    fn wrap_breaks_cjk_per_character_and_latin_per_word() {
        assert_eq!(wrap("你好世界", 44.0, 22.0), vec!["你好", "世界"]);
        assert_eq!(wrap("hello world", 70.0, 20.0), vec!["hello", "world"]);
        assert_eq!(wrap("a\n\nb", 100.0, 20.0), vec!["a", "", "b"]);
        assert_eq!(wrap("你好，世界", 44.0, 22.0), vec!["你", "好，", "世界"]);
    }

    #[test]
    fn escape_drops_control_characters() {
        assert_eq!(escape("a<b & \"c\"\u{1}"), "a&lt;b &amp; &quot;c&quot;");
    }
}
