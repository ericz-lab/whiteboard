//! SVG export. Deterministic: the same document gives the same bytes, so exports can be
//! compared against recorded files in tests.

use std::fmt::Write as _;

use crate::geom::{Rect, Vec2, hatch, seed, wobble};
use crate::model::{Document, Geo, Kind, Shape};
use crate::style::{Color, Theme, hex};

/// Line height as a multiple of the font size; the editor lays text out with the same value.
pub const LINE_HEIGHT: f32 = 1.3;
/// Inner padding of a sticky note.
pub const NOTE_PADDING: f32 = 14.0;
/// Opacity of a note's tint over the paper.
pub const NOTE_ALPHA: f32 = 0.30;
pub const FONT_FAMILY: &str = "'LXGW WenKai', 'Kaiti SC', KaiTi, 'Segoe Print', cursive";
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

fn shape_svg(out: &mut String, doc: &Document, s: &Shape, theme: Theme) {
    let color = s.style.color.hex(theme);
    let width = s.style.size.stroke_width();
    let stroke = stroke_attrs(&color, width, &s.style.dash.pattern(width));
    let fill = match s.style.fill.rgb(s.style.color, theme) {
        Some(rgb) => format!(r#"fill="{}""#, hex(rgb)),
        None => r#"fill="none""#.to_owned(),
    };
    let wobble_amp = s.style.dash.wobble(width);
    let hand = |pts: &[Vec2], closed: bool| -> Option<String> {
        wobble_amp.map(|amp| smooth_path(&wobble(pts, closed, seed(&s.id), amp)))
    };
    match &s.kind {
        Kind::Geo { geo, rect, label } => {
            let poly = s.outline().unwrap_or_default();
            let hatching = s.style.fill.hatch_spacing().map(|gap| hatch(&poly, gap));
            let split = wobble_amp.is_some() || hatching.is_some();
            // Painted in up to three layers: the fill, the hatching, the outline.
            let (fill, stroke) = if split {
                (fill.clone(), r#"stroke="none""#.to_owned())
            } else {
                (fill.clone(), stroke.clone())
            };
            match geo {
                Geo::Ellipse => {
                    let c = rect.center();
                    let _ = write!(
                        out,
                        r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}" {fill} {stroke}/>"#,
                        num(c.x),
                        num(c.y),
                        num(rect.width() / 2.0),
                        num(rect.height() / 2.0)
                    );
                }
                Geo::Rect => {
                    let _ = write!(
                        out,
                        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="6" {fill} {stroke}/>"#,
                        num(rect.min.x),
                        num(rect.min.y),
                        num(rect.width()),
                        num(rect.height())
                    );
                }
                _ => {
                    let poly = s.outline().unwrap_or_default();
                    let _ = write!(
                        out,
                        r#"<polygon points="{}" {fill} {stroke}/>"#,
                        points(&poly)
                    );
                }
            }
            if let Some(lines) = hatching {
                let ink = hex(crate::style::mix(
                    theme.paper(),
                    s.style.color.rgb(theme),
                    0.75,
                ));
                let mut d = String::new();
                for (a, b) in lines {
                    let _ = write!(d, "M{} {}L{} {}", num(a.x), num(a.y), num(b.x), num(b.y));
                }
                let _ = write!(
                    out,
                    r#"<path d="{d}" fill="none" stroke="{ink}" stroke-width="{}" stroke-linecap="round"/>"#,
                    num((width * 0.5).clamp(1.0, 2.0))
                );
            }
            if split {
                let outline = stroke_attrs(&color, width, &s.style.dash.pattern(width));
                match hand(&poly, true) {
                    Some(d) => {
                        let _ = write!(out, r#"<path d="{d}" fill="none" {outline}/>"#);
                    }
                    None => {
                        let _ = write!(
                            out,
                            r#"<polygon points="{}" fill="none" {outline}/>"#,
                            points(&poly)
                        );
                    }
                }
            }
            for mark in crate::outline::geo_marks(*geo, rect) {
                let attrs = stroke_attrs(&color, width, &s.style.dash.pattern(width));
                let d = match hand(&mark, false) {
                    Some(d) => d,
                    None => line_path(&mark),
                };
                let _ = write!(out, r#"<path d="{d}" fill="none" {attrs}/>"#);
            }
            if !label.is_empty() {
                let font = s.style.size.font_px();
                let lines = wrap(label, rect.width() - 16.0, font);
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
                r#"<rect x="{}" y="{}" width="{}" height="{}" rx="4" fill="{color}" fill-opacity="{}"/>"#,
                num(rect.min.x),
                num(rect.min.y),
                num(rect.width()),
                num(rect.height()),
                num(NOTE_ALPHA)
            );
            if !text.is_empty() {
                let font = s.style.size.font_px();
                let ink = Color::Black.hex(theme);
                let lines = wrap(text, rect.width() - 2.0 * NOTE_PADDING, font);
                let at = rect.min + Vec2::new(NOTE_PADDING, NOTE_PADDING);
                text_block(out, &lines, at, font, &ink, Anchor::TopLeft, None);
            }
        }
        Kind::Text { rect, text } => {
            let font = s.style.size.font_px();
            let lines: Vec<String> = text.lines().map(str::to_owned).collect();
            text_block(out, &lines, rect.min, font, &color, Anchor::TopLeft, None);
        }
        Kind::Line { points: pts } => match hand(pts, false) {
            Some(d) => {
                let _ = write!(out, r#"<path d="{d}" fill="none" {stroke}/>"#);
            }
            None => {
                let _ = write!(
                    out,
                    r#"<polyline points="{}" fill="none" {stroke}/>"#,
                    points(pts)
                );
            }
        },
        Kind::Pen { points: pts } => {
            let _ = write!(
                out,
                r#"<path d="{}" fill="none" {stroke}/>"#,
                smooth_path(pts)
            );
        }
        Kind::Arrow { label, .. } => {
            let (a, b) = doc.arrow_points(s).unwrap_or_default();
            match hand(&[a, b], false) {
                Some(d) => {
                    let _ = write!(out, r#"<path d="{d}" fill="none" {stroke}/>"#);
                }
                None => {
                    let _ = write!(
                        out,
                        r#"<line x1="{}" y1="{}" x2="{}" y2="{}" {stroke}/>"#,
                        num(a.x),
                        num(a.y),
                        num(b.x),
                        num(b.y)
                    );
                }
            }
            if let Some((l, r)) = arrow_head(a, b, width) {
                let solid = stroke_attrs(&color, width, &[]);
                let _ = write!(
                    out,
                    r#"<polyline points="{}" fill="none" {solid}/>"#,
                    points(&[l, b, r])
                );
            }
            if !label.is_empty() {
                let font = s.style.size.font_px();
                let lines = wrap(label, 240.0, font);
                let paper = {
                    let [r, g, b] = theme.paper();
                    format!("#{r:02x}{g:02x}{b:02x}")
                };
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
    }
}

/// The two back corners of an arrowhead at `b`, for a shaft from `a`.
pub fn arrow_head(a: Vec2, b: Vec2, width: f32) -> Option<(Vec2, Vec2)> {
    let dir = (b - a).normalized();
    if dir == Vec2::ZERO {
        return None;
    }
    let len = (8.0 + width * 3.0).min(a.distance(b) * 0.5);
    let back = dir * -len;
    let spread = 0.5;
    Some((b + back.rotated(spread), b + back.rotated(-spread)))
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

fn points(pts: &[Vec2]) -> String {
    pts.iter()
        .map(|p| format!("{},{}", num(p.x), num(p.y)))
        .collect::<Vec<_>>()
        .join(" ")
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
