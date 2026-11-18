//! What a shape looks like, as a short list of primitives in canvas units: fills, strokes and
//! hatch segments. The editor and the SVG export both draw these, so the screen and an export
//! cannot drift apart. Text (labels, notes, text shapes) is laid out by each side itself.

use crate::freehand;
use crate::geom::{Vec2, pattern_dashes};
use crate::model::{Document, Geo, Kind, Shape};
use crate::outline::{curvy, geo_marks, geo_outline};
use crate::sketch;
use crate::style::{Dash, Theme};

#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    /// A closed polygon, filled.
    Fill { poly: Vec<Vec2>, color: [u8; 3] },
    /// A line through `pts` (closed back to the first point when `closed`). `dash` is a dash
    /// array in canvas units, empty for a continuous line; `smooth` asks for a curve through
    /// the points rather than straight segments.
    Stroke {
        pts: Vec<Vec2>,
        closed: bool,
        width: f32,
        color: [u8; 3],
        dash: Vec<f32>,
        smooth: bool,
    },
    /// Separate short segments of one width and colour (the pattern hatch).
    Segments {
        segs: Vec<(Vec2, Vec2)>,
        width: f32,
        color: [u8; 3],
    },
    /// A filled freehand outline, kept as its two sides and caps so it can be drawn as a strip.
    Ribbon {
        sides: freehand::Sides,
        color: [u8; 3],
    },
}

impl Prim {
    /// Moves every point of the primitive through `f`.
    pub fn map(&mut self, f: impl Fn(Vec2) -> Vec2) {
        match self {
            Prim::Fill { poly, .. } => poly.iter_mut().for_each(|p| *p = f(*p)),
            Prim::Stroke { pts, .. } => pts.iter_mut().for_each(|p| *p = f(*p)),
            Prim::Segments { segs, .. } => segs.iter_mut().for_each(|(a, b)| {
                *a = f(*a);
                *b = f(*b);
            }),
            Prim::Ribbon { sides, .. } => {
                for v in [
                    &mut sides.left,
                    &mut sides.right,
                    &mut sides.start_cap,
                    &mut sides.end_cap,
                ] {
                    v.iter_mut().for_each(|p| *p = f(*p));
                }
                sides.start_center = f(sides.start_center);
                sides.end_center = f(sides.end_center);
            }
        }
    }
}

/// The closed outline of a ribbon: left side, end cap, right side back, start cap.
pub fn ribbon_outline(s: &freehand::Sides) -> Vec<Vec2> {
    let mut out = s.left.clone();
    out.extend(&s.end_cap);
    out.extend(s.right.iter().rev());
    out.extend(&s.start_cap);
    out
}

fn ribbon(points: &[Vec2], opts: &freehand::Options, color: [u8; 3]) -> Prim {
    let input: Vec<(Vec2, f32)> = points.iter().map(|p| (*p, 0.5)).collect();
    Prim::Ribbon {
        sides: freehand::sides(&input, opts),
        color,
    }
}

/// Width of a hatch stroke.
pub const HATCH_WIDTH: f32 = 1.25;

fn strokes(
    out: &mut Vec<Prim>,
    pts: &[Vec2],
    closed: bool,
    curve: bool,
    s: &Shape,
    seed: &str,
    color: [u8; 3],
) {
    let width = s.style.size.stroke_width();
    match s.style.dash {
        Dash::Draw => {
            let passes = if curve && closed {
                sketch::curve_passes(pts, seed, width)
            } else {
                sketch::passes(pts, closed, seed, width)
            };
            for p in passes {
                out.push(Prim::Stroke {
                    pts: p,
                    closed: false,
                    width,
                    color,
                    dash: Vec::new(),
                    smooth: false,
                });
            }
        }
        dash => out.push(Prim::Stroke {
            pts: pts.to_vec(),
            closed,
            width,
            color,
            dash: dash.pattern(width),
            smooth: false,
        }),
    }
}

/// The shape's primitives as drawn on the page (rotation applied).
pub fn shape_prims(doc: &Document, s: &Shape, theme: Theme) -> Vec<Prim> {
    let mut prims = local_prims(doc, s, theme);
    if s.rotation != 0.0 {
        for p in &mut prims {
            p.map(|v| s.to_page(v));
        }
    }
    prims
}

/// The shape's primitives in its own unrotated frame; flips are already applied.
pub fn local_prims(doc: &Document, s: &Shape, theme: Theme) -> Vec<Prim> {
    let color = s.style.color.rgb(theme);
    let width = s.style.size.stroke_width();
    let mut out = Vec::new();
    match &s.kind {
        Kind::Geo { geo, rect, .. } => {
            let mut outline = geo_outline(*geo, rect);
            s.mirror(&mut outline);
            let curve = curvy(*geo);
            let draw = s.style.dash == Dash::Draw;
            let body = if draw && !curve {
                sketch::rounded(&outline, true, width)
            } else {
                outline.clone()
            };
            if let Some(fill) = s.style.fill.rgb(s.style.color, theme) {
                out.push(Prim::Fill {
                    poly: body.clone(),
                    color: fill,
                });
            }
            if s.style.fill.hatched() {
                out.push(Prim::Segments {
                    segs: pattern_dashes(&body),
                    width: HATCH_WIDTH,
                    color: s.style.color.pattern(theme),
                });
            }
            strokes(&mut out, &outline, true, curve, s, &s.id, color);
            let mut marks = geo_marks(*geo, rect);
            for m in &mut marks {
                s.mirror(m);
            }
            for (i, mark) in marks.iter().enumerate() {
                let seed = format!("{}m{i}", s.id);
                match geo {
                    // The tick is never jittered.
                    Geo::CheckBox => out.push(Prim::Stroke {
                        pts: mark.clone(),
                        closed: false,
                        width,
                        color,
                        dash: s.style.dash.pattern(width),
                        smooth: false,
                    }),
                    // Hand-drawn diagonals stop short of the corners.
                    Geo::XBox if draw => {
                        if let [a, b] = mark.as_slice() {
                            let d = (*b - *a).normalized() * (width * 0.62);
                            strokes(&mut out, &[*a + d, *b - d], false, false, s, &seed, color);
                        }
                    }
                    // Dashed diagonals run from each corner to the centre, so every corner
                    // starts on a dash.
                    Geo::XBox => {
                        if let [a, b] = mark.as_slice() {
                            let c = (*a + *b) / 2.0;
                            strokes(&mut out, &[*a, c], false, false, s, &seed, color);
                            strokes(&mut out, &[*b, c], false, false, s, &seed, color);
                        }
                    }
                    _ => strokes(&mut out, mark, false, false, s, &seed, color),
                }
            }
        }
        Kind::Line { points } => {
            strokes(&mut out, points, false, false, s, &s.id, color);
        }
        Kind::Arrow { .. } => {
            let (a, b) = doc.arrow_points(s).unwrap_or_default();
            strokes(&mut out, &[a, b], false, false, s, &s.id, color);
            if let Some((l, r)) = arrow_head(a, b, width) {
                out.push(Prim::Stroke {
                    pts: vec![l, b, r],
                    closed: false,
                    width,
                    color,
                    dash: Vec::new(),
                    smooth: false,
                });
            }
        }
        Kind::Pen { points } if s.style.dash == Dash::Draw => {
            // A freehand stroke is a little heavier than an outline of the same size.
            out.push(ribbon(
                points,
                &freehand::draw_options(width + 1.0, true),
                color,
            ));
        }
        Kind::Highlight { points } => {
            let w = s.style.size.highlight_width();
            out.push(ribbon(
                points,
                &freehand::highlight_options(w, true),
                s.style.color.highlight(theme),
            ));
        }
        Kind::Pen { points } => {
            let w = width + 1.0;
            let dash = match s.style.dash {
                Dash::Draw | Dash::Solid => Vec::new(),
                Dash::Dashed => vec![w * 2.0, w * 2.0],
                Dash::Dotted => vec![0.1, w * 2.0],
            };
            out.push(Prim::Stroke {
                pts: points.clone(),
                closed: false,
                width: w,
                color,
                dash,
                smooth: true,
            });
        }
        Kind::Note { .. } | Kind::Text { .. } | Kind::Frame { .. } | Kind::Image { .. } => {}
    }
    out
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
