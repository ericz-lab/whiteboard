//! Arrange operations on a selection (docs/reference-spec.md 6.4): align, distribute, stretch
//! and stack. Each works on the shapes' bounds and moves or resizes whole shapes.

use crate::geom::{Rect, Vec2};
use crate::model::{Document, Kind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    CenterH,
    Right,
    Top,
    CenterV,
    Bottom,
}

/// Gap used when stacking.
pub const STACK_GAP: f32 = 10.0;

impl Document {
    /// The selected shapes that arrange moves: arrows follow their ends, so they are left out
    /// when they are bound at either end.
    fn movable(&self, ids: &[String]) -> Vec<(String, Rect)> {
        ids.iter()
            .filter_map(|id| {
                let s = self.get(id)?;
                if let Kind::Arrow { start, end, .. } = &s.kind
                    && (start.bind.is_some() || end.bind.is_some())
                {
                    return None;
                }
                Some((id.clone(), self.bounds(s)))
            })
            .collect()
    }

    /// Aligns to the selection's bounds; needs two shapes.
    pub fn align(&mut self, ids: &[String], how: Align) {
        let items = self.movable(ids);
        if items.len() < 2 {
            return;
        }
        let Some(all) = items.iter().map(|(_, r)| *r).reduce(Rect::union) else {
            return;
        };
        for (id, r) in items {
            let d = match how {
                Align::Left => Vec2::new(all.min.x - r.min.x, 0.0),
                Align::Right => Vec2::new(all.max.x - r.max.x, 0.0),
                Align::CenterH => Vec2::new(all.center().x - r.center().x, 0.0),
                Align::Top => Vec2::new(0.0, all.min.y - r.min.y),
                Align::Bottom => Vec2::new(0.0, all.max.y - r.max.y),
                Align::CenterV => Vec2::new(0.0, all.center().y - r.center().y),
            };
            self.translate(&[id], d);
        }
        self.settle_arrows();
    }

    /// Equal gaps between neighbours, the outer two staying put; needs three shapes.
    pub fn distribute(&mut self, ids: &[String], horizontal: bool) {
        let mut items = self.movable(ids);
        if items.len() < 3 {
            return;
        }
        let lo = |r: &Rect| if horizontal { r.min.x } else { r.min.y };
        let len = |r: &Rect| if horizontal { r.width() } else { r.height() };
        items.sort_by(|a, b| lo(&a.1).total_cmp(&lo(&b.1)));
        let first = lo(&items[0].1);
        let last = items
            .iter()
            .map(|(_, r)| lo(r) + len(r))
            .fold(f32::MIN, f32::max);
        let total: f32 = items.iter().map(|(_, r)| len(r)).sum();
        let gap = (last - first - total) / (items.len() - 1) as f32;
        self.place_in_line(items, first, gap, horizontal);
    }

    /// Packs the shapes in a row or column, 10 apart, in their current order; needs three.
    pub fn stack(&mut self, ids: &[String], horizontal: bool) {
        let mut items = self.movable(ids);
        if items.len() < 3 {
            return;
        }
        let lo = |r: &Rect| if horizontal { r.min.x } else { r.min.y };
        items.sort_by(|a, b| lo(&a.1).total_cmp(&lo(&b.1)));
        let first = lo(&items[0].1);
        self.place_in_line(items, first, STACK_GAP, horizontal);
    }

    fn place_in_line(
        &mut self,
        items: Vec<(String, Rect)>,
        start: f32,
        gap: f32,
        horizontal: bool,
    ) {
        let mut at = start;
        for (id, r) in items {
            let d = if horizontal {
                Vec2::new(at - r.min.x, 0.0)
            } else {
                Vec2::new(0.0, at - r.min.y)
            };
            self.translate(&[id], d);
            at += if horizontal { r.width() } else { r.height() } + gap;
        }
        self.settle_arrows();
    }

    /// Gives every shape the selection's width (or height); needs two shapes.
    pub fn stretch(&mut self, ids: &[String], horizontal: bool) {
        let items = self.movable(ids);
        if items.len() < 2 {
            return;
        }
        let Some(all) = items.iter().map(|(_, r)| *r).reduce(Rect::union) else {
            return;
        };
        for (id, r) in items {
            let to = if horizontal {
                Rect::from_points(Vec2::new(all.min.x, r.min.y), Vec2::new(all.max.x, r.max.y))
            } else {
                Rect::from_points(Vec2::new(r.min.x, all.min.y), Vec2::new(r.max.x, all.max.y))
            };
            self.resize(&[id], r, to);
        }
        self.settle_arrows();
    }
}
