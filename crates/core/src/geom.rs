//! Points, rectangles and the few intersection tests the editor needs.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    pub fn length(self) -> f32 {
        self.x.hypot(self.y)
    }
    pub fn distance(self, other: Vec2) -> f32 {
        (self - other).length()
    }
    pub fn normalized(self) -> Vec2 {
        let len = self.length();
        if len > f32::EPSILON {
            self / len
        } else {
            Vec2::ZERO
        }
    }
    pub fn dot(self, other: Vec2) -> f32 {
        self.x * other.x + self.y * other.y
    }
    pub fn cross(self, other: Vec2) -> f32 {
        self.x * other.y - self.y * other.x
    }
    pub fn rotated(self, angle: f32) -> Vec2 {
        let (s, c) = angle.sin_cos();
        Vec2::new(self.x * c - self.y * s, self.x * s + self.y * c)
    }
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

impl std::ops::Add for Vec2 {
    type Output = Vec2;
    fn add(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x + o.x, self.y + o.y)
    }
}
impl std::ops::Sub for Vec2 {
    type Output = Vec2;
    fn sub(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x - o.x, self.y - o.y)
    }
}
impl std::ops::Mul<f32> for Vec2 {
    type Output = Vec2;
    fn mul(self, k: f32) -> Vec2 {
        Vec2::new(self.x * k, self.y * k)
    }
}
impl std::ops::Div<f32> for Vec2 {
    type Output = Vec2;
    fn div(self, k: f32) -> Vec2 {
        Vec2::new(self.x / k, self.y / k)
    }
}
impl std::ops::AddAssign for Vec2 {
    fn add_assign(&mut self, o: Vec2) {
        self.x += o.x;
        self.y += o.y;
    }
}

/// An axis-aligned rectangle; `min` is the top-left corner (y grows downwards).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub min: Vec2,
    pub max: Vec2,
}

impl Rect {
    pub fn from_points(a: Vec2, b: Vec2) -> Rect {
        Rect {
            min: Vec2::new(a.x.min(b.x), a.y.min(b.y)),
            max: Vec2::new(a.x.max(b.x), a.y.max(b.y)),
        }
    }
    pub fn from_min_size(min: Vec2, size: Vec2) -> Rect {
        Rect::from_points(min, min + size)
    }
    /// The smallest rectangle around every point; `None` for no points.
    pub fn around(points: impl IntoIterator<Item = Vec2>) -> Option<Rect> {
        let mut it = points.into_iter();
        let first = it.next()?;
        Some(it.fold(
            Rect {
                min: first,
                max: first,
            },
            |r, p| r.including(p),
        ))
    }
    pub fn width(&self) -> f32 {
        self.max.x - self.min.x
    }
    pub fn height(&self) -> f32 {
        self.max.y - self.min.y
    }
    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }
    pub fn center(&self) -> Vec2 {
        (self.min + self.max) / 2.0
    }
    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }
    pub fn contains_rect(&self, r: &Rect) -> bool {
        self.contains(r.min) && self.contains(r.max)
    }
    pub fn intersects(&self, r: &Rect) -> bool {
        self.min.x <= r.max.x
            && r.min.x <= self.max.x
            && self.min.y <= r.max.y
            && r.min.y <= self.max.y
    }
    pub fn including(self, p: Vec2) -> Rect {
        Rect {
            min: Vec2::new(self.min.x.min(p.x), self.min.y.min(p.y)),
            max: Vec2::new(self.max.x.max(p.x), self.max.y.max(p.y)),
        }
    }
    pub fn union(self, r: Rect) -> Rect {
        self.including(r.min).including(r.max)
    }
    pub fn expand(self, by: f32) -> Rect {
        Rect {
            min: self.min - Vec2::new(by, by),
            max: self.max + Vec2::new(by, by),
        }
    }
    pub fn translate(self, d: Vec2) -> Rect {
        Rect {
            min: self.min + d,
            max: self.max + d,
        }
    }
    pub fn is_finite(&self) -> bool {
        self.min.is_finite() && self.max.is_finite()
    }
    /// Maps a point from this rectangle to the same relative position in `to`. A side of zero
    /// length maps to the target's start, so a flat stroke stays flat instead of turning NaN.
    pub fn map_point(&self, p: Vec2, to: &Rect) -> Vec2 {
        let rel = |v: f32, lo: f32, len: f32| {
            if len.abs() > f32::EPSILON {
                (v - lo) / len
            } else {
                0.0
            }
        };
        Vec2::new(
            to.min.x + rel(p.x, self.min.x, self.width()) * to.width(),
            to.min.y + rel(p.y, self.min.y, self.height()) * to.height(),
        )
    }
}

/// Distance from `p` to the segment `a`–`b`.
pub fn distance_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    if len2 <= f32::EPSILON {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Distance from `p` to an open polyline; infinite for no points.
pub fn distance_to_polyline(p: Vec2, points: &[Vec2]) -> f32 {
    match points {
        [] => f32::INFINITY,
        [only] => p.distance(*only),
        _ => points
            .windows(2)
            .map(|w| distance_to_segment(p, w[0], w[1]))
            .fold(f32::INFINITY, f32::min),
    }
}

/// Whether `p` lies inside a closed polygon (even-odd rule).
pub fn point_in_polygon(p: Vec2, poly: &[Vec2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if p.x < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// Where the segment `p`–`q` first crosses the closed polygon, as the fraction along `p`–`q`.
pub fn segment_polygon_hit(p: Vec2, q: Vec2, poly: &[Vec2]) -> Option<f32> {
    let r = q - p;
    let n = poly.len();
    let mut best: Option<f32> = None;
    for i in 0..n {
        let a = poly[i];
        let s = poly[(i + 1) % n] - a;
        let denom = r.cross(s);
        if denom.abs() <= f32::EPSILON {
            continue;
        }
        let t = (a - p).cross(s) / denom;
        let u = (a - p).cross(r) / denom;
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
            best = Some(best.map_or(t, |b| b.min(t)));
        }
    }
    best
}

/// An ellipse inscribed in `rect`, as a polygon with `n` corners.
pub fn ellipse_polygon(rect: &Rect, n: usize) -> Vec<Vec2> {
    let c = rect.center();
    let (rx, ry) = (rect.width() / 2.0, rect.height() / 2.0);
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            Vec2::new(c.x + rx * a.cos(), c.y + ry * a.sin())
        })
        .collect()
}

/// Hatching for a closed polygon: diagonal segments (rising to the right) `spacing` apart,
/// clipped to the polygon. Deterministic, so the editor and the SVG export draw the same lines.
pub fn hatch(poly: &[Vec2], spacing: f32) -> Vec<(Vec2, Vec2)> {
    let n = poly.len();
    if n < 3 || spacing <= 0.0 {
        return Vec::new();
    }
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let normal = Vec2::new(s, s);
    let along = Vec2::new(s, -s);
    let dot = |p: Vec2, d: Vec2| p.x * d.x + p.y * d.y;
    let (lo, hi) = poly.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
        let d = dot(*p, normal);
        (lo.min(d), hi.max(d))
    });
    let mut out = Vec::new();
    let mut k = (lo / spacing).floor() * spacing + spacing / 2.0;
    while k < hi {
        let mut cuts: Vec<Vec2> = Vec::new();
        for i in 0..n {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            let (da, db) = (dot(a, normal) - k, dot(b, normal) - k);
            if (da < 0.0) != (db < 0.0) {
                let t = da / (da - db);
                cuts.push(a + (b - a) * t);
            }
        }
        cuts.sort_by(|p, q| dot(*p, along).total_cmp(&dot(*q, along)));
        for pair in cuts.chunks_exact(2) {
            out.push((pair[0], pair[1]));
        }
        k += spacing;
    }
    out
}

/// A stable seed for a shape's hand-drawn wobble, from its id.
pub fn seed(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn noise(seed: u64, i: u64) -> f32 {
    // splitmix64 of (seed, i), mapped to -1..1.
    let mut z = seed.wrapping_add(i.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 23) as f32 - 1.0
}

/// A path redrawn by hand: resampled about every 14 units and pushed sideways by a smooth,
/// repeatable amount up to `amp`. Corners stay samples, so shapes keep their corners. A closed
/// path comes back closed (last point equals the first).
pub fn wobble(points: &[Vec2], closed: bool, seed: u64, amp: f32) -> Vec<Vec2> {
    let mut path: Vec<Vec2> = points.to_vec();
    if closed && let Some(f) = points.first() {
        path.push(*f);
    }
    if path.len() < 2 {
        return path;
    }
    const STEP: f32 = 14.0;
    let mut samples: Vec<(Vec2, Vec2)> = Vec::new(); // point, unit normal
    for w in path.windows(2) {
        let (a, b) = (w[0], w[1]);
        let d = b - a;
        let len = d.length();
        if len <= f32::EPSILON {
            continue;
        }
        let normal = Vec2::new(-d.y / len, d.x / len);
        let n = (len / STEP).ceil().max(1.0) as usize;
        for j in 0..n {
            samples.push((a + d * (j as f32 / n as f32), normal));
        }
    }
    if let Some(last) = path.last() {
        let normal = samples.last().map_or(Vec2::ZERO, |s| s.1);
        samples.push((*last, normal));
    }
    let count = samples.len();
    let raw: Vec<f32> = (0..count as u64).map(|i| noise(seed, i)).collect();
    let at = |i: usize| -> f32 {
        if closed {
            raw[i % (count - 1)]
        } else {
            raw[i.min(count - 1)]
        }
    };
    samples
        .iter()
        .enumerate()
        .map(|(i, (p, normal))| {
            let prev = if i == 0 {
                if closed { at(count - 2) } else { at(0) }
            } else {
                at(i - 1)
            };
            let smooth = (prev + 2.0 * at(i) + at(i + 1)) / 4.0;
            let end = !closed && (i == 0 || i + 1 == count);
            let k = if end { 0.3 } else { 1.0 };
            *p + *normal * (smooth * amp * k)
        })
        .collect()
}

/// Triangles covering a simple polygon (ear clipping), as index triples into `poly`. Concave
/// outlines (a star, a cloud, a heart) need this to be filled; a convex fan would spill.
pub fn triangulate(poly: &[Vec2]) -> Vec<[usize; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    let area: f32 = (0..n)
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    let ccw = area > 0.0;
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let convex = |a: Vec2, b: Vec2, c: Vec2| {
        let z = cross(a, b, c);
        if ccw { z > 0.0 } else { z < 0.0 }
    };
    let inside = |p: Vec2, a: Vec2, b: Vec2, c: Vec2| {
        let (d1, d2, d3) = (cross(a, b, p), cross(b, c, p), cross(c, a, p));
        let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
        let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
        !(neg && pos)
    };
    let mut idx: Vec<usize> = (0..n).collect();
    let mut out = Vec::with_capacity(n - 2);
    let mut guard = 0;
    while idx.len() > 3 && guard < n * n {
        guard += 1;
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (poly[ia], poly[ib], poly[ic]);
            if !convex(a, b, c) {
                continue;
            }
            let blocked = idx
                .iter()
                .any(|&j| j != ia && j != ib && j != ic && inside(poly[j], a, b, c));
            if blocked {
                continue;
            }
            out.push([ia, ib, ic]);
            idx.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            // Degenerate input: fan the rest rather than loop.
            for i in 1..idx.len() - 1 {
                out.push([idx[0], idx[i], idx[i + 1]]);
            }
            return out;
        }
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_distance_clamps_to_the_ends() {
        let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0));
        assert_eq!(distance_to_segment(Vec2::new(5.0, 3.0), a, b), 3.0);
        assert_eq!(distance_to_segment(Vec2::new(-4.0, 3.0), a, b), 5.0);
        assert_eq!(distance_to_segment(Vec2::new(1.0, 1.0), a, a), 2f32.sqrt());
    }

    #[test]
    fn polygon_contains_and_crossing() {
        let square = [
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(0.0, 10.0),
        ];
        assert!(point_in_polygon(Vec2::new(5.0, 5.0), &square));
        assert!(!point_in_polygon(Vec2::new(15.0, 5.0), &square));
        let t = segment_polygon_hit(Vec2::new(5.0, 5.0), Vec2::new(25.0, 5.0), &square);
        assert_eq!(t, Some(0.25));
    }

    #[test]
    fn map_point_keeps_flat_axes_finite() {
        let flat = Rect::from_points(Vec2::new(0.0, 5.0), Vec2::new(10.0, 5.0));
        let to = Rect::from_points(Vec2::new(0.0, 0.0), Vec2::new(20.0, 8.0));
        let p = flat.map_point(Vec2::new(5.0, 5.0), &to);
        assert_eq!(p, Vec2::new(10.0, 0.0));
    }
}
