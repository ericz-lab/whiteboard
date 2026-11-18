//! Rotate, flip, group, lock and frame membership (docs/reference-spec.md 4.7, 4.8, 6.3, 6.4).

use std::collections::HashSet;

use crate::geom::{Rect, Vec2, point_in_polygon};
use crate::model::{Crop, Document, Kind};

/// `a / b`, or 1 when `b` is too small to divide by.
pub(crate) fn ratio(a: f32, b: f32) -> f32 {
    if b.abs() > f32::EPSILON { a / b } else { 1.0 }
}

/// The rotation step of the rotate actions and of a shift-drag: 15°.
pub const ROTATE_STEP: f32 = std::f32::consts::PI / 12.0;

fn wrap_angle(a: f32) -> f32 {
    let t = std::f32::consts::TAU;
    let r = a.rem_euclid(t);
    if r.abs() < 1e-5 || (t - r).abs() < 1e-5 {
        0.0
    } else {
        r
    }
}

impl Document {
    /// `ids` plus every shape in a frame among them, frames first.
    pub fn with_children(&self, ids: &[String]) -> Vec<String> {
        let mut out: Vec<String> = ids.to_vec();
        let mut seen: HashSet<String> = ids.iter().cloned().collect();
        let frames: HashSet<&str> = ids
            .iter()
            .filter(|id| self.get(id).is_some_and(|s| s.is_frame()))
            .map(String::as_str)
            .collect();
        if frames.is_empty() {
            return out;
        }
        for s in &self.shapes {
            if s.frame.as_deref().is_some_and(|f| frames.contains(f)) && seen.insert(s.id.clone()) {
                out.push(s.id.clone());
            }
        }
        out
    }

    /// `ids` plus the other members of their groups.
    pub fn with_groups(&self, ids: &[String]) -> Vec<String> {
        let groups: HashSet<&str> = ids
            .iter()
            .filter_map(|id| self.get(id)?.group.as_deref())
            .collect();
        let mut out: Vec<String> = ids.to_vec();
        let mut seen: HashSet<String> = ids.iter().cloned().collect();
        for s in &self.shapes {
            if s.group.as_deref().is_some_and(|g| groups.contains(g)) && seen.insert(s.id.clone()) {
                out.push(s.id.clone());
            }
        }
        out
    }

    pub(crate) fn new_group_id(&mut self) -> String {
        loop {
            let id = format!("g{}", self.next_id.max(1));
            self.next_id = self.next_id.max(1) + 1;
            if !self.shapes.iter().any(|s| s.group.as_deref() == Some(&id)) {
                return id;
            }
        }
    }

    /// Puts the shapes in one new group; needs two. Returns the group id.
    pub fn group(&mut self, ids: &[String]) -> Option<String> {
        let ids = self.with_groups(ids);
        if ids.len() < 2 {
            return None;
        }
        let g = self.new_group_id();
        for id in &ids {
            if let Some(s) = self.get_mut(id) {
                s.group = Some(g.clone());
            }
        }
        Some(g)
    }

    /// Dissolves the groups the shapes are in.
    pub fn ungroup(&mut self, ids: &[String]) {
        for id in self.with_groups(ids) {
            if let Some(s) = self.get_mut(&id) {
                s.group = None;
            }
        }
    }

    pub fn set_locked(&mut self, ids: &[String], locked: bool) {
        for id in ids {
            if let Some(s) = self.get_mut(id) {
                s.locked = locked;
            }
        }
    }

    pub fn unlock_all(&mut self) {
        for s in &mut self.shapes {
            s.locked = false;
        }
    }

    /// Turns the shapes by `angle` about `center`.
    pub fn rotate(&mut self, ids: &[String], center: Vec2, angle: f32) {
        let ids = self.with_children(ids);
        let set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        self.settle_arrows();
        for s in self
            .shapes
            .iter_mut()
            .filter(|s| set.contains(s.id.as_str()))
        {
            let turn = |p: Vec2| center + (p - center).rotated(angle);
            s.map_points_pub(turn);
            if s.rect().is_some() {
                s.rotation = wrap_angle(s.rotation + angle);
            }
        }
    }

    /// Mirrors the shapes across the middle of their bounds.
    pub fn flip(&mut self, ids: &[String], horizontal: bool) {
        let ids = self.with_children(ids);
        let Some(b) = self.bounds_of(&ids) else {
            return;
        };
        let c = b.center();
        let set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        self.settle_arrows();
        for s in self
            .shapes
            .iter_mut()
            .filter(|s| set.contains(s.id.as_str()))
        {
            s.map_points_pub(|p| {
                if horizontal {
                    Vec2::new(2.0 * c.x - p.x, p.y)
                } else {
                    Vec2::new(p.x, 2.0 * c.y - p.y)
                }
            });
            if s.rect().is_some() {
                if horizontal {
                    s.flip_x = !s.flip_x;
                } else {
                    s.flip_y = !s.flip_y;
                }
                s.rotation = wrap_angle(-s.rotation);
            }
        }
    }

    /// Puts each of `ids` in the top-most frame under its centre, or takes it out of any.
    /// Frames do not nest.
    pub fn reparent(&mut self, ids: &[String]) {
        let frames: Vec<(String, Vec<Vec2>)> = self
            .shapes
            .iter()
            .rev()
            .filter(|s| s.is_frame())
            .filter_map(|s| Some((s.id.clone(), s.outline()?)))
            .collect();
        for id in ids {
            let Some(s) = self.get(id) else { continue };
            if s.is_frame() || matches!(s.kind, Kind::Arrow { .. }) && s.frame.is_none() {
                continue;
            }
            let c = self.bounds(s).center();
            let parent = frames
                .iter()
                .find(|(f, poly)| f != id && point_in_polygon(c, poly))
                .map(|(f, _)| f.clone());
            if let Some(s) = self.get_mut(id) {
                s.frame = parent;
            }
        }
    }

    /// Makes the shapes lying wholly inside a new frame its children.
    pub fn adopt(&mut self, frame: &str) {
        let Some(f) = self.get(frame) else { return };
        let Some(poly) = f.outline() else { return };
        let inside: Vec<String> = self
            .shapes
            .iter()
            .filter(|s| !s.is_frame() && s.frame.is_none() && s.id != frame)
            .filter(|s| {
                let b = self.bounds(s);
                [
                    b.min,
                    b.max,
                    Vec2::new(b.min.x, b.max.y),
                    Vec2::new(b.max.x, b.min.y),
                ]
                .iter()
                .all(|p| point_in_polygon(*p, &poly))
            })
            .map(|s| s.id.clone())
            .collect();
        for id in inside {
            if let Some(s) = self.get_mut(&id) {
                s.frame = Some(frame.to_owned());
            }
        }
    }

    /// Gives a box shape a new box (and a picture a new crop), keeping its turn.
    pub fn set_box(&mut self, id: &str, rect: Rect, crop: Option<Crop>) {
        let Some(s) = self.get_mut(id) else { return };
        match &mut s.kind {
            Kind::Image {
                rect: r, crop: c, ..
            } => {
                *r = rect;
                if crop.is_some() {
                    *c = crop.filter(|k| *k != Crop::FULL);
                }
            }
            Kind::Geo { rect: r, .. }
            | Kind::Note { rect: r, .. }
            | Kind::Text { rect: r, .. }
            | Kind::Frame { rect: r, .. } => *r = rect,
            _ => {}
        }
    }

    /// Drops links to frames that no longer exist.
    pub fn tidy_frames(&mut self) {
        let frames: HashSet<String> = self
            .shapes
            .iter()
            .filter(|s| s.is_frame())
            .map(|s| s.id.clone())
            .collect();
        for s in &mut self.shapes {
            if s.frame.as_ref().is_some_and(|f| !frames.contains(f)) {
                s.frame = None;
            }
        }
    }
}
