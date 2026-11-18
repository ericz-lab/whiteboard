//! Pressure-sensitive freehand stroke outlines: a port of perfect-freehand 1.2.3.
//!
//! perfect-freehand is a JavaScript library by Steve Ruiz
//! (<https://github.com/steveruizok/perfect-freehand>). This file ports its `getStrokePoints`,
//! `getStrokeOutlinePoints` and `getStroke` to Rust, on `crate::geom::Vec2`. The algorithm:
//! streamline the input points, compute a pressure-dependent radius per point, offset left and
//! right along the normals, add caps, and join the sides into a closed polygon to fill.
//!
//! The original is distributed under the MIT licence, reproduced here as it requires:
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2021 Stephen Ruiz Ltd
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.
//! ```
//!
//! Differences from the original: pressure is clamped to `[MIN_PRESSURE, 1]` (the whiteboard's
//! variant uses a floor of 0.025); taper easings are fixed to the library's defaults; cap arcs
//! are generated with integer steps instead of accumulating a float `t`.

use std::f32::consts::PI;

use crate::geom::Vec2;

/// Lowest pressure a point may have (the whiteboard's variant of the library).
pub const MIN_PRESSURE: f32 = 0.025;
/// How quickly simulated pressure follows the drawing speed.
pub const RATE_OF_PRESSURE_CHANGE: f32 = 0.275;

/// PI with a tiny offset, as upstream, so caps do not land exactly on the side points.
const FIXED_PI: f32 = PI + 0.0001;
const START_CAP_SEGMENTS: usize = 13;
const END_CAP_SEGMENTS: usize = 29;
const CORNER_CAP_SEGMENTS: usize = 13;
/// Points this close to the end of the stroke are skipped, to remove noise.
const END_NOISE_THRESHOLD: f32 = 3.0;
const MIN_STREAMLINE_T: f32 = 0.15;
const STREAMLINE_T_RANGE: f32 = 0.85;
const MIN_RADIUS: f32 = 0.01;
const DEFAULT_FIRST_PRESSURE: f32 = 0.25;
const DEFAULT_PRESSURE: f32 = 0.5;
const UNIT_OFFSET: Vec2 = Vec2::new(1.0, 1.0);

/// Options for [`outline`] and [`sides`]. The defaults are perfect-freehand's.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Base diameter of the stroke.
    pub size: f32,
    /// Effect of pressure on the width: 0 is constant width, 1 is strongest.
    pub thinning: f32,
    /// How much to soften the edges (minimum spacing of side points, as a fraction of `size`).
    pub smoothing: f32,
    /// How far each point lags behind the input: 0 is none, 1 is most.
    pub streamline: f32,
    /// Easing applied to the pressure before it sets the radius.
    pub easing: fn(f32) -> f32,
    /// Derive pressure from drawing speed instead of the input pressure.
    pub simulate_pressure: bool,
    /// The stroke is complete: the last input point is used as is, not streamlined.
    pub last: bool,
    /// Round cap at the start (otherwise flat). Ignored when the start is tapered.
    pub cap_start: bool,
    /// Round cap at the end (otherwise flat). Ignored when the end is tapered.
    pub cap_end: bool,
    /// Length over which the start tapers; 0 for no taper.
    pub taper_start: f32,
    /// Length over which the end tapers; 0 for no taper.
    pub taper_end: f32,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            size: 16.0,
            thinning: 0.5,
            smoothing: 0.5,
            streamline: 0.5,
            easing: linear,
            simulate_pressure: true,
            last: false,
            cap_start: true,
            cap_end: true,
            taper_start: 0.0,
            taper_end: 0.0,
        }
    }
}

pub fn linear(t: f32) -> f32 {
    t
}

pub fn ease_out_sine(t: f32) -> f32 {
    (t * PI / 2.0).sin()
}

/// The draw tool with the draw dash and a mouse (simulated pressure).
pub fn draw_options(sw: f32, last: bool) -> Options {
    let streamline = (0.64 + (sw - 9.0) / 7.0 * 0.10).clamp(0.64, 0.74);
    Options {
        size: sw,
        thinning: 0.5,
        smoothing: 0.62,
        streamline,
        easing: ease_out_sine,
        simulate_pressure: true,
        last,
        ..Options::default()
    }
}

/// The highlighter: constant width.
pub fn highlight_options(sw: f32, last: bool) -> Options {
    Options {
        size: 1.0 + sw,
        thinning: 0.0,
        smoothing: 0.5,
        streamline: 0.5,
        easing: ease_out_sine,
        simulate_pressure: false,
        last,
        ..Options::default()
    }
}

/// The outline as separate sides and caps, so a renderer can build a triangle strip between
/// `left[i]` and `right[i]`-ish pairs (the two sides may have different lengths, since points
/// closer than the smoothing distance are dropped per side) and fan the caps around their centres.
///
/// `left` and `right` both run from the start of the stroke to its end. The closed polygon of
/// [`outline`] is `left ++ end_cap ++ reverse(right) ++ start_cap`. For a dot (a stroke that
/// collapsed to one point) the sides are empty and `start_cap` holds the whole circle.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sides {
    pub left: Vec<Vec2>,
    pub right: Vec<Vec2>,
    pub start_cap: Vec<Vec2>,
    pub end_cap: Vec<Vec2>,
    /// Centre of the start cap (the first stroke point).
    pub start_center: Vec2,
    /// Centre of the end cap (the last stroke point).
    pub end_center: Vec2,
}

/// A closed polygon around the input points (x, y, pressure), as perfect-freehand's `getStroke`.
/// Pressure is 0.5 for a mouse; a negative or non-finite pressure counts as missing.
pub fn outline(points: &[(Vec2, f32)], opts: &Options) -> Vec<Vec2> {
    let s = sides(points, opts);
    let mut out =
        Vec::with_capacity(s.left.len() + s.end_cap.len() + s.right.len() + s.start_cap.len());
    out.extend_from_slice(&s.left);
    out.extend_from_slice(&s.end_cap);
    out.extend(s.right.iter().rev());
    out.extend_from_slice(&s.start_cap);
    out
}

/// The same outline as [`outline`], split into sides and caps.
pub fn sides(points: &[(Vec2, f32)], opts: &Options) -> Sides {
    outline_sides(&stroke_points(points, opts), opts)
}

/// A streamlined input point (perfect-freehand's `StrokePoint`).
#[derive(Clone, Copy, Debug)]
struct StrokePoint {
    point: Vec2,
    pressure: f32,
    /// Unit vector from this point back to the previous one.
    vector: Vec2,
    /// Distance from the previous point.
    distance: f32,
    /// Length of the stroke up to this point.
    running_length: f32,
}

fn valid_pressure(p: f32) -> Option<f32> {
    (p.is_finite() && p >= 0.0).then(|| p.clamp(MIN_PRESSURE, 1.0))
}

fn lerp(a: Vec2, b: Vec2, t: f32) -> Vec2 {
    a + (b - a) * t
}

/// The left-hand perpendicular, as upstream's `per`.
fn per(a: Vec2) -> Vec2 {
    Vec2::new(a.y, -a.x)
}

fn rot_around(a: Vec2, center: Vec2, angle: f32) -> Vec2 {
    (a - center).rotated(angle) + center
}

fn dist2(a: Vec2, b: Vec2) -> f32 {
    let d = a - b;
    d.dot(d)
}

/// Port of `getStrokePoints`.
fn stroke_points(input: &[(Vec2, f32)], opts: &Options) -> Vec<StrokePoint> {
    let Some(&first) = input.first() else {
        return Vec::new();
    };
    let t = MIN_STREAMLINE_T + (1.0 - opts.streamline) * STREAMLINE_T_RANGE;

    // (point, pressure or None)
    let mut pts: Vec<(Vec2, Option<f32>)> = match input {
        // Extra points between two, to avoid "dash" lines with tapered ends.
        [a, b] => (0..5)
            .map(|i| (lerp(a.0, b.0, i as f32 / 4.0), None))
            .collect(),
        _ => input.iter().map(|&(p, z)| (p, valid_pressure(z))).collect(),
    };
    if let [(_, z)] = pts.as_slice() {
        let z = *z;
        pts.push((first.0 + UNIT_OFFSET, z));
    }
    // Upstream keeps the first point's own pressure in the two-point case; the
    // interpolated points have none.
    pts[0].1 = valid_pressure(first.1);

    let mut out = vec![StrokePoint {
        point: pts[0].0,
        pressure: pts[0].1.unwrap_or(DEFAULT_FIRST_PRESSURE),
        vector: UNIT_OFFSET,
        distance: 0.0,
        running_length: 0.0,
    }];
    let mut reached_min_length = false;
    let mut running_length = 0.0;
    let mut prev = out[0];
    let max = pts.len() - 1;

    for (i, &(target, pressure)) in pts.iter().enumerate().skip(1) {
        let point = if opts.last && i == max {
            target
        } else {
            lerp(prev.point, target, t)
        };
        if point == prev.point {
            continue;
        }
        let distance = point.distance(prev.point);
        running_length += distance;
        // Wait until the line has moved away from its start, to avoid noise.
        if i < max && !reached_min_length {
            if running_length < opts.size {
                continue;
            }
            reached_min_length = true;
        }
        prev = StrokePoint {
            point,
            pressure: pressure.unwrap_or(DEFAULT_PRESSURE),
            vector: (prev.point - point).normalized(),
            distance,
            running_length,
        };
        out.push(prev);
    }
    out[0].vector = out.get(1).map_or(Vec2::ZERO, |p| p.vector);
    out
}

fn stroke_radius(size: f32, thinning: f32, pressure: f32, easing: fn(f32) -> f32) -> f32 {
    size * easing(0.5 - thinning * (0.5 - pressure))
}

fn simulate_pressure(prev: f32, distance: f32, size: f32) -> f32 {
    let sp = (distance / size).min(1.0);
    let rp = (1.0 - sp).min(1.0);
    (prev + (rp - prev) * (sp * RATE_OF_PRESSURE_CHANGE)).clamp(MIN_PRESSURE, 1.0)
}

fn taper_start_ease(t: f32) -> f32 {
    t * (2.0 - t)
}

fn taper_end_ease(t: f32) -> f32 {
    let t = t - 1.0;
    t * t * t + 1.0
}

fn draw_dot(center: Vec2, radius: f32) -> Vec<Vec2> {
    let offset = center + UNIT_OFFSET;
    let start = center + per(center - offset).normalized() * -radius;
    (1..=START_CAP_SEGMENTS)
        .map(|i| {
            let t = i as f32 / START_CAP_SEGMENTS as f32;
            rot_around(start, center, FIXED_PI * 2.0 * t)
        })
        .collect()
}

/// Port of `getStrokeOutlinePoints`, stopping before the sides are joined.
fn outline_sides(points: &[StrokePoint], opts: &Options) -> Sides {
    let size = opts.size;
    let (Some(first), Some(last_sp)) = (points.first(), points.last()) else {
        return Sides::default();
    };
    if !(size.is_finite() && size > 0.0) {
        return Sides::default();
    }
    let thinning = opts.thinning;
    let easing = opts.easing;
    let total_length = last_sp.running_length;
    let taper_start = opts.taper_start.max(0.0);
    let taper_end = opts.taper_end.max(0.0);
    let min_distance = (size * opts.smoothing).powi(2);

    let mut left: Vec<Vec2> = Vec::new();
    let mut right: Vec<Vec2> = Vec::new();

    // Average the first few points' pressure, to prevent fat starts.
    let mut prev_pressure = points.iter().take(10).fold(first.pressure, |acc, p| {
        let pressure = if opts.simulate_pressure {
            simulate_pressure(acc, p.distance, size)
        } else {
            p.pressure
        };
        (acc + pressure) / 2.0
    });

    let mut radius = stroke_radius(size, thinning, last_sp.pressure, easing);
    let mut first_radius: Option<f32> = None;
    let mut prev_vector = first.vector;
    let mut prev_left = first.point;
    let mut prev_right = first.point;
    let mut prev_was_sharp = false;

    for (i, sp) in points.iter().enumerate() {
        let is_last = i == points.len() - 1;
        if !is_last && total_length - sp.running_length < END_NOISE_THRESHOLD {
            continue;
        }

        let mut pressure = sp.pressure;
        if thinning != 0.0 {
            if opts.simulate_pressure {
                pressure = simulate_pressure(prev_pressure, sp.distance, size);
            }
            radius = stroke_radius(size, thinning, pressure, easing);
        } else {
            radius = size / 2.0;
        }
        if first_radius.is_none() {
            first_radius = Some(radius);
        }

        let taper_start_strength = if sp.running_length < taper_start {
            taper_start_ease(sp.running_length / taper_start)
        } else {
            1.0
        };
        let taper_end_strength = if total_length - sp.running_length < taper_end {
            taper_end_ease((total_length - sp.running_length) / taper_end)
        } else {
            1.0
        };
        radius = (radius * taper_start_strength.min(taper_end_strength)).max(MIN_RADIUS);

        let vector = sp.vector;
        let next_vector = if is_last {
            vector
        } else {
            points[i + 1].vector
        };
        let next_dpr = if is_last {
            1.0
        } else {
            vector.dot(next_vector)
        };
        let prev_dpr = vector.dot(prev_vector);
        let is_sharp = prev_dpr < 0.0 && !prev_was_sharp;
        let next_is_sharp = next_dpr < 0.0;

        if is_sharp || next_is_sharp {
            // A sharp corner: draw a half-turn cap on each side and move on.
            let offset = per(prev_vector) * radius;
            let point = sp.point;
            for k in 0..=CORNER_CAP_SEGMENTS {
                let t = k as f32 / CORNER_CAP_SEGMENTS as f32;
                prev_left = rot_around(point - offset, point, FIXED_PI * t);
                left.push(prev_left);
                prev_right = rot_around(point + offset, point, -FIXED_PI * t);
                right.push(prev_right);
            }
            if next_is_sharp {
                prev_was_sharp = true;
            }
            continue;
        }
        prev_was_sharp = false;

        if is_last {
            let offset = per(vector) * radius;
            left.push(sp.point - offset);
            right.push(sp.point + offset);
            continue;
        }

        let offset = per(lerp(next_vector, vector, next_dpr)) * radius;
        let l = sp.point - offset;
        if i <= 1 || dist2(prev_left, l) > min_distance {
            left.push(l);
            prev_left = l;
        }
        let r = sp.point + offset;
        if i <= 1 || dist2(prev_right, r) > min_distance {
            right.push(r);
            prev_right = r;
        }

        prev_pressure = pressure;
        prev_vector = vector;
    }

    let first_point = first.point;
    let last_point = if points.len() > 1 {
        last_sp.point
    } else {
        first.point + UNIT_OFFSET
    };
    let mut sides = Sides {
        start_center: first_point,
        end_center: last_point,
        ..Sides::default()
    };

    if points.len() == 1 {
        if (taper_start == 0.0 && taper_end == 0.0) || opts.last {
            sides.start_cap = draw_dot(first_point, first_radius.unwrap_or(radius));
            sides.end_center = first_point;
            return sides;
        }
    } else {
        if taper_start != 0.0 {
            // Tapered start: no cap.
        } else if opts.cap_start {
            let r0 = right.first().copied().unwrap_or(first_point);
            sides.start_cap = (1..=START_CAP_SEGMENTS)
                .map(|k| {
                    let t = k as f32 / START_CAP_SEGMENTS as f32;
                    rot_around(r0, first_point, FIXED_PI * t)
                })
                .collect();
        } else {
            let l0 = left.first().copied().unwrap_or(first_point);
            let r0 = right.first().copied().unwrap_or(first_point);
            let corners = l0 - r0;
            let a = corners * 0.5;
            let b = corners * 0.51;
            sides.start_cap = vec![
                first_point - a,
                first_point - b,
                first_point + b,
                first_point + a,
            ];
        }

        let direction = per(last_sp.vector * -1.0);
        if taper_end != 0.0 {
            sides.end_cap = vec![last_point];
        } else if opts.cap_end {
            // One and a half turns, so a sharp turn at the very end stays covered.
            let start = last_point + direction * radius;
            sides.end_cap = (1..END_CAP_SEGMENTS)
                .map(|k| {
                    let t = k as f32 / END_CAP_SEGMENTS as f32;
                    rot_around(start, last_point, FIXED_PI * 3.0 * t)
                })
                .collect();
        } else {
            sides.end_cap = vec![
                last_point + direction * radius,
                last_point + direction * (radius * 0.99),
                last_point - direction * (radius * 0.99),
                last_point - direction * radius,
            ];
        }
    }

    sides.left = left;
    sides.right = right;
    sides
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mouse(pts: &[(f32, f32)]) -> Vec<(Vec2, f32)> {
        pts.iter().map(|&(x, y)| (Vec2::new(x, y), 0.5)).collect()
    }

    fn bounds(poly: &[Vec2]) -> (Vec2, Vec2) {
        let mut min = Vec2::new(f32::INFINITY, f32::INFINITY);
        let mut max = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for p in poly {
            min = Vec2::new(min.x.min(p.x), min.y.min(p.y));
            max = Vec2::new(max.x.max(p.x), max.y.max(p.y));
        }
        (min, max)
    }

    #[test]
    fn empty_input_gives_empty_outline() {
        assert!(outline(&[], &Options::default()).is_empty());
        assert_eq!(sides(&[], &Options::default()), Sides::default());
    }

    #[test]
    fn zero_size_gives_empty_outline() {
        let opts = Options {
            size: 0.0,
            ..Options::default()
        };
        assert!(outline(&mouse(&[(0.0, 0.0), (10.0, 0.0)]), &opts).is_empty());
    }

    #[test]
    fn single_point_is_a_round_dot_about_size_across() {
        for last in [false, true] {
            let opts = highlight_options(19.0, last); // size 20
            let poly = outline(&mouse(&[(50.0, 50.0)]), &opts);
            assert!(poly.len() >= 10, "{poly:?}");
            assert!(poly.iter().all(|p| p.is_finite()));
            let (min, max) = bounds(&poly);
            let (w, h) = (max.x - min.x, max.y - min.y);
            assert!(
                (w - 20.0).abs() < 3.0 && (h - 20.0).abs() < 3.0,
                "{w} x {h}"
            );
            // Round: every vertex is about a radius from the centre.
            let c = (min + max) / 2.0;
            for p in &poly {
                let d = p.distance(c);
                assert!((d - 10.0).abs() < 2.0, "{d}");
            }
        }
    }

    #[test]
    fn duplicate_points_give_a_dot() {
        let opts = draw_options(4.5, true);
        let poly = outline(&mouse(&[(5.0, 5.0); 6]), &opts);
        assert_eq!(poly.len(), START_CAP_SEGMENTS);
        assert!(poly.iter().all(|p| p.is_finite()));
        let s = sides(&mouse(&[(5.0, 5.0), (5.0, 5.0)]), &opts);
        assert!(s.left.is_empty() && s.right.is_empty() && s.end_cap.is_empty());
        assert_eq!(s.start_cap.len(), START_CAP_SEGMENTS);
    }

    #[test]
    fn straight_line_is_size_wide_without_thinning() {
        let opts = Options {
            size: 10.0,
            thinning: 0.0,
            last: true,
            ..Options::default()
        };
        let poly = outline(&mouse(&[(0.0, 0.0), (100.0, 0.0)]), &opts);
        assert!(poly.iter().all(|p| p.is_finite()));
        let (min, max) = bounds(&poly);
        assert!((max.y - min.y - 10.0).abs() < 0.5, "{min:?} {max:?}");
        assert!((min.x + 5.0).abs() < 0.5 && (max.x - 105.0).abs() < 0.5);
        // The sides sit a radius off the centreline.
        let s = sides(&mouse(&[(0.0, 0.0), (100.0, 0.0)]), &opts);
        assert!(!s.left.is_empty() && !s.right.is_empty());
        for p in s.left.iter().chain(&s.right) {
            assert!((p.y.abs() - 5.0).abs() < 0.01, "{p:?}");
        }
        assert!(s.left[0].y * s.right[0].y < 0.0, "sides on opposite sides");
    }

    #[test]
    fn outline_is_sides_joined() {
        let pts = mouse(&[
            (0.0, 0.0),
            (10.0, 3.0),
            (25.0, 9.0),
            (40.0, 30.0),
            (42.0, 60.0),
        ]);
        let opts = draw_options(6.0, false);
        let s = sides(&pts, &opts);
        let mut joined = s.left.clone();
        joined.extend(&s.end_cap);
        joined.extend(s.right.iter().rev());
        joined.extend(&s.start_cap);
        assert_eq!(outline(&pts, &opts), joined);
    }

    #[test]
    fn wiggly_strokes_stay_finite() {
        let mut pts = Vec::new();
        for i in 0..200 {
            let t = i as f32 * 0.1;
            // Sharp reversals, repeats and pauses.
            let x = (t * 3.0).sin() * 40.0 + if i % 7 == 0 { 0.0 } else { t };
            let y = (t * 1.7).cos() * 25.0;
            pts.push((Vec2::new(x, y), (i % 10) as f32 / 10.0));
            if i % 13 == 0 {
                pts.push((Vec2::new(x, y), 0.5));
            }
        }
        pts.push((Vec2::new(0.0, 0.0), f32::NAN));
        pts.push((Vec2::new(-30.0, 0.0), -1.0));
        let presets = [
            draw_options(3.0, false),
            draw_options(11.0, true),
            highlight_options(26.88, false),
            highlight_options(49.28, true),
            Options {
                cap_start: false,
                cap_end: false,
                taper_start: 20.0,
                taper_end: 30.0,
                ..Options::default()
            },
        ];
        for opts in presets {
            for n in [1, 2, 3, 5, 20, pts.len()] {
                let poly = outline(&pts[..n], &opts);
                assert!(!poly.is_empty());
                assert!(poly.iter().all(|p| p.is_finite()), "{n} {opts:?}");
            }
        }
    }

    #[test]
    fn presets() {
        assert_eq!(draw_options(3.0, false).streamline, 0.64);
        assert_eq!(draw_options(20.0, false).streamline, 0.74);
        assert!((draw_options(12.5, false).streamline - 0.69).abs() < 1e-5);
        let h = highlight_options(20.16, true);
        assert!((h.size - 21.16).abs() < 1e-5 && h.thinning == 0.0 && h.last);
        assert!(!h.simulate_pressure);
        assert!((ease_out_sine(1.0) - 1.0).abs() < 1e-6 && ease_out_sine(0.0) == 0.0);
        assert_eq!(linear(0.3), 0.3);
    }
}
