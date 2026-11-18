//! The hand-drawn ("draw" dash) stroke, after the reference's rules (docs/reference-spec.md 2.1):
//! two passes over the path, each with its own repeatable jitter on every vertex; corners where
//! straight edges meet are rounded by up to twice the stroke width, less for shallow turns.
//! Curved outlines (ellipse, oval, cloud, heart) get a smooth low-frequency wobble instead, as
//! the reference jitters only the few anchors of their curves.

use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI};

use crate::geom::Vec2;

/// xorshift128, seeded from a string. Returns values in [-1, 1).
pub struct Rng([u32; 4]);

impl Rng {
    pub fn new(seed: &str) -> Rng {
        let mut s = [0x9e37_79b9_u32, 0x243f_6a88, 0xb7e1_5162, 0x1234_5678];
        for (i, c) in seed.chars().enumerate() {
            let k = i % 4;
            s[k] = s[k].rotate_left(5) ^ (c as u32).wrapping_mul(0x0101_0101);
        }
        if s == [0; 4] {
            s[0] = 1;
        }
        let mut r = Rng(s);
        for _ in 0..64 {
            r.next_u32();
        }
        r
    }

    fn next_u32(&mut self) -> u32 {
        let [x, y, z, w] = self.0;
        let t = x ^ (x << 11);
        let w2 = w ^ (w >> 19) ^ t ^ (t >> 8);
        self.0 = [y, z, w, w2];
        w2
    }

    pub fn signed(&mut self) -> f32 {
        (self.next_u32() as f64 / 4_294_967_296.0 * 2.0 - 1.0) as f32
    }
}

/// The jitter of one vertex: along the diagonal, sqrt(|r|) × `amount`.
fn jitter(rng: &mut Rng, amount: f32) -> Vec2 {
    let r = rng.signed();
    let m = r.abs().sqrt() * amount * r.signum();
    Vec2::new(FRAC_1_SQRT_2 * m, FRAC_1_SQRT_2 * m)
}

/// The two passes of a hand-drawn polyline or polygon with straight edges.
pub fn passes(points: &[Vec2], closed: bool, seed: &str, sw: f32) -> Vec<Vec<Vec2>> {
    (0..2)
        .map(|pass| one_pass(points, closed, &format!("{seed}{pass}"), sw, sw / 3.0))
        .collect()
}

/// The unjittered, corner-rounded outline: what a hand-drawn shape is filled with.
pub fn rounded(points: &[Vec2], closed: bool, sw: f32) -> Vec<Vec2> {
    one_pass(points, closed, "", sw, 0.0)
}

fn one_pass(points: &[Vec2], closed: bool, seed: &str, sw: f32, offset: f32) -> Vec<Vec2> {
    let mut pts: Vec<Vec2> = points.to_vec();
    if closed && pts.len() > 2 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a == b) {
        pts.pop();
    }
    let n = pts.len();
    if n < 2 {
        return pts;
    }
    let roundness = sw * 2.0;
    let mut rng = Rng::new(seed);
    let seg = |i: usize, j: usize| pts[i].distance(pts[j]);
    // Jitter, limited by the shorter neighbouring edge so short edges do not fold.
    let moved: Vec<Vec2> = (0..n)
        .map(|i| {
            let shortest = match (closed, i) {
                (true, _) => seg((i + n - 1) % n, i).min(seg(i, (i + 1) % n)),
                (false, 0) => seg(0, 1),
                (false, i) if i == n - 1 => seg(i - 1, i),
                (false, i) => seg(i - 1, i).min(seg(i, i + 1)),
            };
            let amount = offset.min(((shortest - 2.0 * roundness) / 4.0).max(0.0));
            pts[i] + jitter(&mut rng, amount)
        })
        .collect();
    let mut out = Vec::with_capacity(n * 8);
    let corner = |i: usize, out: &mut Vec<Vec2>| {
        let prev = moved[(i + n - 1) % n];
        let next = moved[(i + 1) % n];
        let p = moved[i];
        let (lin, lout) = (prev.distance(p), p.distance(next));
        if lin <= f32::EPSILON || lout <= f32::EPSILON {
            out.push(p);
            return;
        }
        let tin = (p - prev) / lin;
        let tout = (next - p) / lout;
        let cos = (-tin.x * tout.x - tin.y * tout.y).clamp(-1.0, 1.0);
        let theta = cos.acos();
        let full = ((PI - theta) / FRAC_PI_2).clamp(0.0, 1.0);
        let r = (roundness * full).min(lin / 4.0).min(lout / 4.0);
        if r <= 0.01 {
            out.push(p);
            return;
        }
        let a = p - tin * r;
        let b = p + tout * r;
        const STEPS: usize = 6;
        for s in 0..=STEPS {
            let t = s as f32 / STEPS as f32;
            let u = 1.0 - t;
            out.push(a * (u * u) + p * (2.0 * u * t) + b * (t * t));
        }
    };
    if closed {
        for i in 0..n {
            corner(i, &mut out);
        }
        if let Some(f) = out.first().copied() {
            out.push(f);
        }
    } else {
        out.push(moved[0]);
        for i in 1..n - 1 {
            corner(i, &mut out);
        }
        out.push(moved[n - 1]);
    }
    out
}

/// Two passes of a smooth closed curve given densely: anchors spread along it are jittered by
/// up to sw / 3 and the displacement is eased between them.
pub fn curve_passes(points: &[Vec2], seed: &str, sw: f32) -> Vec<Vec<Vec2>> {
    let n = points.len();
    if n < 3 {
        return vec![points.to_vec(); 2];
    }
    let anchors = n.clamp(4, 12);
    (0..2)
        .map(|pass| {
            let mut rng = Rng::new(&format!("{seed}{pass}"));
            let offs: Vec<Vec2> = (0..anchors).map(|_| jitter(&mut rng, sw / 3.0)).collect();
            let mut out: Vec<Vec2> = (0..n)
                .map(|i| {
                    let f = i as f32 / n as f32 * anchors as f32;
                    let k = f.floor() as usize % anchors;
                    let t = f - f.floor();
                    let e = (1.0 - (t * PI).cos()) / 2.0;
                    let d = offs[k] * (1.0 - e) + offs[(k + 1) % anchors] * e;
                    points[i] + d
                })
                .collect();
            if let Some(f) = out.first().copied() {
                out.push(f);
            }
            out
        })
        .collect()
}
