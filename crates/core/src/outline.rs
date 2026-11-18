//! Outlines of the geo shapes, as closed polygons in canvas units, plus the inner marks some of
//! them carry (the cross of an x-box, the tick of a check-box). The editor, hit tests, arrow
//! binding and the SVG export all draw from these.

use std::f32::consts::{PI, TAU};

use crate::geom::{Rect, Vec2, ellipse_polygon};
use crate::model::Geo;

/// Shapes whose outline is a curve: drawn with a smooth wobble, never corner-rounded.
pub fn curvy(geo: Geo) -> bool {
    matches!(geo, Geo::Ellipse | Geo::Oval | Geo::Cloud | Geo::Heart)
}

pub fn geo_outline(geo: Geo, r: &Rect) -> Vec<Vec2> {
    let (x0, y0, w, h) = (r.min.x, r.min.y, r.width(), r.height());
    let at = |u: f32, v: f32| Vec2::new(x0 + u * w, y0 + v * h);
    match geo {
        Geo::Rect | Geo::XBox | Geo::CheckBox => {
            vec![r.min, Vec2::new(r.max.x, y0), r.max, Vec2::new(x0, r.max.y)]
        }
        Geo::Ellipse => ellipse_polygon(r, 64),
        Geo::Triangle => vec![at(0.5, 0.0), at(1.0, 1.0), at(0.0, 1.0)],
        Geo::Diamond => vec![at(0.5, 0.0), at(1.0, 0.5), at(0.5, 1.0), at(0.0, 0.5)],
        Geo::Pentagon => regular(r, 5, -PI / 2.0),
        Geo::Hexagon => vec![
            at(0.0, 0.5),
            at(0.25, 0.0),
            at(0.75, 0.0),
            at(1.0, 0.5),
            at(0.75, 1.0),
            at(0.25, 1.0),
        ],
        Geo::Octagon => regular(r, 8, -PI / 2.0 + PI / 8.0),
        Geo::Star => {
            let c = r.center();
            let (rx, ry) = (w / 2.0, h / 2.0);
            // Centred so the five tips touch the box: a regular star spans 1 + cos 36° vertically.
            let k = 2.0 / (1.0 + (PI / 5.0).cos());
            let cy = y0 + ry * k;
            (0..10)
                .map(|i| {
                    let a = -PI / 2.0 + i as f32 * PI / 5.0;
                    let rad = if i % 2 == 0 { 1.0 } else { 0.42 };
                    Vec2::new(c.x + rx * rad * a.cos(), cy + ry * k * rad * a.sin())
                })
                .collect()
        }
        Geo::Rhombus => {
            let o = (w.min(h) * 0.38).min(w / 2.0) / w.max(1e-3);
            vec![at(o, 0.0), at(1.0, 0.0), at(1.0 - o, 1.0), at(0.0, 1.0)]
        }
        Geo::Rhombus2 => {
            let o = (w.min(h) * 0.38).min(w / 2.0) / w.max(1e-3);
            vec![at(0.0, 0.0), at(1.0 - o, 0.0), at(1.0, 1.0), at(o, 1.0)]
        }
        Geo::Trapezoid => {
            let o = (w.min(h) * 0.38).min(w / 2.0) / w.max(1e-3);
            vec![at(o, 0.0), at(1.0 - o, 0.0), at(1.0, 1.0), at(0.0, 1.0)]
        }
        Geo::Oval => stadium(r),
        Geo::ArrowRight | Geo::ArrowLeft | Geo::ArrowUp | Geo::ArrowDown => block_arrow(geo, r),
        Geo::Cloud => cloud(r),
        Geo::Heart => heart(r),
    }
}

/// Open strokes drawn inside the outline.
pub fn geo_marks(geo: Geo, r: &Rect) -> Vec<Vec<Vec2>> {
    let (x0, y0, w, h) = (r.min.x, r.min.y, r.width(), r.height());
    let at = |u: f32, v: f32| Vec2::new(x0 + u * w, y0 + v * h);
    match geo {
        Geo::XBox => vec![vec![r.min, r.max], vec![at(1.0, 0.0), at(0.0, 1.0)]],
        Geo::CheckBox => {
            // A tick in a centred square of 0.82 × the smaller side.
            let s = w.min(h) * 0.82;
            let c = r.center();
            let p = |u: f32, v: f32| Vec2::new(c.x + (u - 0.5) * s, c.y + (v - 0.5) * s);
            vec![vec![p(0.25, 0.52), p(0.45, 0.82), p(0.82, 0.22)]]
        }
        _ => Vec::new(),
    }
}

fn regular(r: &Rect, n: usize, start: f32) -> Vec<Vec2> {
    let raw: Vec<(f32, f32)> = (0..n)
        .map(|i| {
            let a = start + i as f32 * TAU / n as f32;
            (a.cos(), a.sin())
        })
        .collect();
    fit(&raw, r)
}

/// Scales unit points so their bounding box is exactly `r`.
fn fit(raw: &[(f32, f32)], r: &Rect) -> Vec<Vec2> {
    let (mut lx, mut ly, mut hx, mut hy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in raw {
        lx = lx.min(*x);
        ly = ly.min(*y);
        hx = hx.max(*x);
        hy = hy.max(*y);
    }
    let (sw, sh) = ((hx - lx).max(1e-6), (hy - ly).max(1e-6));
    raw.iter()
        .map(|(x, y)| {
            Vec2::new(
                r.min.x + (x - lx) / sw * r.width(),
                r.min.y + (y - ly) / sh * r.height(),
            )
        })
        .collect()
}

fn stadium(r: &Rect) -> Vec<Vec2> {
    let (w, h) = (r.width(), r.height());
    let mut out = Vec::new();
    const STEPS: usize = 16;
    if w >= h {
        let rad = h / 2.0;
        let (cl, cr, cy) = (r.min.x + rad, r.max.x - rad, r.center().y);
        for i in 0..=STEPS {
            let a = -PI / 2.0 + PI * i as f32 / STEPS as f32;
            out.push(Vec2::new(cr + rad * a.cos(), cy + rad * a.sin()));
        }
        for i in 0..=STEPS {
            let a = PI / 2.0 + PI * i as f32 / STEPS as f32;
            out.push(Vec2::new(cl + rad * a.cos(), cy + rad * a.sin()));
        }
    } else {
        let rad = w / 2.0;
        let (ct, cb, cx) = (r.min.y + rad, r.max.y - rad, r.center().x);
        for i in 0..=STEPS {
            let a = PI + PI * i as f32 / STEPS as f32;
            out.push(Vec2::new(cx + rad * a.cos(), ct + rad * a.sin()));
        }
        for i in 0..=STEPS {
            let a = PI * i as f32 / STEPS as f32;
            out.push(Vec2::new(cx + rad * a.cos(), cb + rad * a.sin()));
        }
    }
    out
}

fn block_arrow(geo: Geo, r: &Rect) -> Vec<Vec2> {
    // Drawn pointing right in a unit box, then turned.
    let (len, thick) = match geo {
        Geo::ArrowUp | Geo::ArrowDown => (r.height(), r.width()),
        _ => (r.width(), r.height()),
    };
    // Head length min(w, h) × 0.38; the shaft is inset 16 % of the thickness on each side.
    let head = (len.min(thick) * 0.38).min(len) / len.max(1e-3);
    let unit = [
        (0.0, 0.16),
        (1.0 - head, 0.16),
        (1.0 - head, 0.0),
        (1.0, 0.5),
        (1.0 - head, 1.0),
        (1.0 - head, 0.84),
        (0.0, 0.84),
    ];
    let turned: Vec<(f32, f32)> = unit
        .iter()
        .map(|&(u, v)| match geo {
            Geo::ArrowLeft => (1.0 - u, v),
            Geo::ArrowDown => (v, u),
            Geo::ArrowUp => (v, 1.0 - u),
            _ => (u, v),
        })
        .collect();
    turned
        .iter()
        .map(|(u, v)| Vec2::new(r.min.x + u * r.width(), r.min.y + v * r.height()))
        .collect()
}

fn cloud(r: &Rect) -> Vec<Vec2> {
    // Bumps: arcs bulging outward between points spread around an inset ellipse.
    let inset = Rect::from_points(
        Vec2::new(r.min.x + r.width() * 0.12, r.min.y + r.height() * 0.16),
        Vec2::new(r.max.x - r.width() * 0.12, r.max.y - r.height() * 0.16),
    );
    let perimeter = PI * (inset.width() + inset.height()) / 2.0;
    let bumps = ((perimeter / 70.0).round() as usize).clamp(6, 16);
    let base = ellipse_polygon(&inset, bumps);
    let c = inset.center();
    let mut raw: Vec<(f32, f32)> = Vec::new();
    for i in 0..bumps {
        let (a, b) = (base[i], base[(i + 1) % bumps]);
        let mid = (a + b) / 2.0;
        let out = (mid - c).normalized();
        let half = a.distance(b) / 2.0;
        // A semicircle-ish bump on the chord a→b, bulging along `out`.
        const STEPS: usize = 10;
        for s in 0..STEPS {
            let t = s as f32 / STEPS as f32;
            let p = a + (b - a) * t;
            let bulge = (t * PI).sin() * half * 0.9;
            let q = p + out * bulge;
            raw.push((q.x, q.y));
        }
    }
    fit(&raw, r)
}

fn heart(r: &Rect) -> Vec<Vec2> {
    let raw: Vec<(f32, f32)> = (0..72)
        .map(|i| {
            // Half a step off, so neither cusp is a vertex: a near-zero angle there makes a
            // mitred stroke shoot out a spike.
            let t = (i as f32 + 0.5) / 72.0 * TAU;
            let x = 16.0 * t.sin().powi(3);
            let y =
                -(13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos());
            (x, y)
        })
        .collect();
    fit(&raw, r)
}
