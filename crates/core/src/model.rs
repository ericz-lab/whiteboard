//! The document: shapes in paint order, and every edit the editor makes to them.
//!
//! Edits live here rather than in the UI so they are plain functions over data: the browser
//! editor, the server (validation, SVG export) and the tests all run the same code.

use std::collections::{HashMap, HashSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::geom::{Rect, Vec2, distance_to_polyline, point_in_polygon, segment_polygon_hit};
use crate::style::Style;

/// The document format this build writes; a newer one is refused instead of half-read.
pub const FORMAT: u32 = 1;

pub const MAX_SHAPES: usize = 20_000;
pub const MAX_POINTS: usize = 20_000;
pub const MAX_TEXT: usize = 20_000;
/// No coordinate may go beyond this; it keeps f32 precise to well under a pixel.
pub const MAX_COORD: f32 = 1.0e7;
/// The gap between an arrow's tip and the shape it points at.
pub const ARROW_GAP: f32 = 6.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub format: u32,
    #[serde(default)]
    pub next_id: u64,
    #[serde(default)]
    pub shapes: Vec<Shape>,
}

impl Default for Document {
    fn default() -> Self {
        Document {
            format: FORMAT,
            next_id: 1,
            shapes: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub id: String,
    #[serde(default)]
    pub style: Style,
    #[serde(flatten)]
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    /// A closed outline with an optional label in the middle.
    Geo {
        geo: Geo,
        rect: Rect,
        #[serde(default)]
        label: String,
    },
    /// A sticky note: a tinted square with text.
    Note {
        rect: Rect,
        #[serde(default)]
        text: String,
    },
    /// Free text. `rect` is the box the editor measured for it.
    Text { rect: Rect, text: String },
    /// Straight segments through the points.
    Line { points: Vec<Vec2> },
    /// A freehand stroke.
    Pen { points: Vec<Vec2> },
    /// An arrow whose ends may be bound to shapes and follow them.
    Arrow {
        start: End,
        end: End,
        #[serde(default)]
        label: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Geo {
    Rect,
    Ellipse,
    Triangle,
    Diamond,
    Pentagon,
    Hexagon,
    Octagon,
    Star,
    Rhombus,
    Rhombus2,
    Oval,
    Trapezoid,
    ArrowRight,
    ArrowLeft,
    ArrowUp,
    ArrowDown,
    XBox,
    CheckBox,
    Cloud,
    Heart,
}

impl Geo {
    pub const ALL: [Geo; 20] = [
        Geo::Rect,
        Geo::Ellipse,
        Geo::Triangle,
        Geo::Diamond,
        Geo::Pentagon,
        Geo::Hexagon,
        Geo::Octagon,
        Geo::Star,
        Geo::Rhombus,
        Geo::Rhombus2,
        Geo::Oval,
        Geo::Trapezoid,
        Geo::ArrowRight,
        Geo::ArrowLeft,
        Geo::ArrowUp,
        Geo::ArrowDown,
        Geo::XBox,
        Geo::CheckBox,
        Geo::Cloud,
        Geo::Heart,
    ];
}

/// One end of an arrow. `point` is where the end was last drawn; while `bind` names a shape,
/// the end is recomputed from that shape and `point` only matters if the shape goes away.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct End {
    pub point: Vec2,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind: Option<String>,
}

impl End {
    pub fn free(point: Vec2) -> End {
        End { point, bind: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    Json(String),
    Format(u32),
    TooLarge(&'static str),
    DuplicateId(String),
    EmptyId,
    NotFinite(String),
    TooFewPoints(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Json(e) => write!(f, "invalid document: {e}"),
            Error::Format(v) => {
                write!(f, "document format {v} is newer than this build ({FORMAT})")
            }
            Error::TooLarge(what) => write!(f, "document too large: {what}"),
            Error::DuplicateId(id) => write!(f, "shape id {id} appears twice"),
            Error::EmptyId => write!(f, "a shape has an empty id"),
            Error::NotFinite(id) => write!(f, "shape {id} has a coordinate out of range"),
            Error::TooFewPoints(id) => write!(f, "shape {id} needs at least one point"),
        }
    }
}

impl std::error::Error for Error {}

impl Shape {
    pub fn is_box(&self) -> bool {
        matches!(
            self.kind,
            Kind::Geo { .. } | Kind::Note { .. } | Kind::Text { .. }
        )
    }

    /// The box of a geo, note or text shape.
    pub fn rect(&self) -> Option<Rect> {
        match &self.kind {
            Kind::Geo { rect, .. } | Kind::Note { rect, .. } | Kind::Text { rect, .. } => {
                Some(*rect)
            }
            _ => None,
        }
    }

    /// The closed outline of a box shape, used for hit tests and arrow binding.
    pub fn outline(&self) -> Option<Vec<Vec2>> {
        let r = match &self.kind {
            Kind::Geo { geo, rect, .. } => {
                return Some(crate::outline::geo_outline(*geo, rect));
            }
            Kind::Note { rect, .. } | Kind::Text { rect, .. } => rect,
            _ => return None,
        };
        Some(corners(r))
    }

    /// The text the shape shows, if it can hold any.
    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            Kind::Geo { label, .. } | Kind::Arrow { label, .. } => Some(label),
            Kind::Note { text, .. } | Kind::Text { text, .. } => Some(text),
            _ => None,
        }
    }

    pub fn set_text(&mut self, value: String) {
        match &mut self.kind {
            Kind::Geo { label, .. } | Kind::Arrow { label, .. } => *label = value,
            Kind::Note { text, .. } | Kind::Text { text, .. } => *text = value,
            _ => {}
        }
    }

    fn points_mut(&mut self) -> Option<&mut Vec<Vec2>> {
        match &mut self.kind {
            Kind::Line { points } | Kind::Pen { points } => Some(points),
            _ => None,
        }
    }
}

fn corners(r: &Rect) -> Vec<Vec2> {
    vec![
        r.min,
        Vec2::new(r.max.x, r.min.y),
        r.max,
        Vec2::new(r.min.x, r.max.y),
    ]
}

fn closed(mut poly: Vec<Vec2>) -> Vec<Vec2> {
    if let Some(first) = poly.first().copied() {
        poly.push(first);
    }
    poly
}

impl Document {
    pub fn from_json(text: &str) -> Result<Document, Error> {
        let doc: Document = serde_json::from_str(text).map_err(|e| Error::Json(e.to_string()))?;
        doc.validate()?;
        Ok(doc)
    }

    pub fn to_json(&self) -> String {
        // Serialising plain structs and strings cannot fail; an empty object is the safe answer
        // if it ever did.
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Checks what JSON types alone cannot: format, sizes, unique ids, finite coordinates.
    pub fn validate(&self) -> Result<(), Error> {
        if self.format > FORMAT {
            return Err(Error::Format(self.format));
        }
        if self.shapes.len() > MAX_SHAPES {
            return Err(Error::TooLarge("shapes"));
        }
        let mut seen = HashSet::new();
        for s in &self.shapes {
            if s.id.is_empty() {
                return Err(Error::EmptyId);
            }
            if !seen.insert(s.id.as_str()) {
                return Err(Error::DuplicateId(s.id.clone()));
            }
            let ok = |p: Vec2| p.is_finite() && p.x.abs() <= MAX_COORD && p.y.abs() <= MAX_COORD;
            let fine = match &s.kind {
                Kind::Geo { rect, .. } | Kind::Note { rect, .. } | Kind::Text { rect, .. } => {
                    ok(rect.min) && ok(rect.max)
                }
                Kind::Line { points } | Kind::Pen { points } => {
                    if points.is_empty() {
                        return Err(Error::TooFewPoints(s.id.clone()));
                    }
                    if points.len() > MAX_POINTS {
                        return Err(Error::TooLarge("points in one stroke"));
                    }
                    points.iter().all(|p| ok(*p))
                }
                Kind::Arrow { start, end, .. } => ok(start.point) && ok(end.point),
            };
            if !fine {
                return Err(Error::NotFinite(s.id.clone()));
            }
            if s.text().is_some_and(|t| t.chars().count() > MAX_TEXT) {
                return Err(Error::TooLarge("text"));
            }
        }
        Ok(())
    }

    /// A fresh id that no shape uses.
    pub fn new_id(&mut self) -> String {
        loop {
            let id = format!("s{}", self.next_id.max(1));
            self.next_id = self.next_id.max(1) + 1;
            if self.get(&id).is_none() {
                return id;
            }
        }
    }

    pub fn add(&mut self, style: Style, kind: Kind) -> String {
        let id = self.new_id();
        self.shapes.push(Shape {
            id: id.clone(),
            style,
            kind,
        });
        id
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.shapes.iter().position(|s| s.id == id)
    }
    pub fn get(&self, id: &str) -> Option<&Shape> {
        self.shapes.iter().find(|s| s.id == id)
    }
    pub fn get_mut(&mut self, id: &str) -> Option<&mut Shape> {
        self.shapes.iter_mut().find(|s| s.id == id)
    }

    /// Where an arrow end is drawn: on the bound shape's outline, on the line from the shape's
    /// centre towards `toward`, a small gap outside it; the stored point for a free end.
    fn resolve_end(&self, end: &End, toward: Vec2) -> Vec2 {
        let Some(target) = end.bind.as_deref().and_then(|id| self.get(id)) else {
            return end.point;
        };
        let (Some(poly), Some(rect)) = (target.outline(), target.rect()) else {
            return end.point;
        };
        let c = rect.center();
        if point_in_polygon(toward, &poly) || toward.distance(c) < 1.0 {
            return c;
        }
        match segment_polygon_hit(c, toward, &poly) {
            Some(t) => {
                let edge = c + (toward - c) * t;
                edge + (toward - c).normalized() * ARROW_GAP
            }
            None => c,
        }
    }

    /// The point an end aims from, before it is clipped to its shape: the shape's centre.
    fn anchor(&self, end: &End) -> Vec2 {
        end.bind
            .as_deref()
            .and_then(|id| self.get(id))
            .and_then(Shape::rect)
            .map_or(end.point, |r| r.center())
    }

    /// The drawn start and end of an arrow.
    pub fn arrow_points(&self, shape: &Shape) -> Option<(Vec2, Vec2)> {
        let Kind::Arrow { start, end, .. } = &shape.kind else {
            return None;
        };
        let s = self.resolve_end(start, self.anchor(end));
        let e = self.resolve_end(end, self.anchor(start));
        Some((s, e))
    }

    pub fn bounds(&self, shape: &Shape) -> Rect {
        match &shape.kind {
            Kind::Geo { rect, .. } | Kind::Note { rect, .. } | Kind::Text { rect, .. } => *rect,
            Kind::Line { points } | Kind::Pen { points } => {
                Rect::around(points.iter().copied()).unwrap_or_default()
            }
            Kind::Arrow { .. } => {
                let (s, e) = self.arrow_points(shape).unwrap_or_default();
                Rect::from_points(s, e)
            }
        }
    }

    /// The bounds of several shapes together.
    pub fn bounds_of(&self, ids: &[String]) -> Option<Rect> {
        ids.iter()
            .filter_map(|id| self.get(id))
            .map(|s| self.bounds(s))
            .reduce(Rect::union)
    }

    pub fn content_bounds(&self) -> Option<Rect> {
        self.shapes
            .iter()
            .map(|s| self.bounds(s))
            .reduce(Rect::union)
    }

    /// The top-most shape under `p`, within `tolerance` of a stroke.
    pub fn hit_test(&self, p: Vec2, tolerance: f32) -> Option<&Shape> {
        self.shapes
            .iter()
            .rev()
            .find(|s| self.hits(s, p, tolerance))
    }

    pub fn hits(&self, s: &Shape, p: Vec2, tolerance: f32) -> bool {
        let reach = tolerance + s.style.size.stroke_width() / 2.0;
        match &s.kind {
            Kind::Line { points } | Kind::Pen { points } => {
                distance_to_polyline(p, points) <= reach
            }
            Kind::Arrow { .. } => {
                let (a, b) = self.arrow_points(s).unwrap_or_default();
                distance_to_polyline(p, &[a, b]) <= reach
            }
            _ => match s.outline() {
                Some(poly) => {
                    point_in_polygon(p, &poly) || distance_to_polyline(p, &closed(poly)) <= reach
                }
                None => false,
            },
        }
    }

    /// The top-most shape an arrow end at `p` would bind to, skipping `exclude`.
    pub fn bind_target(&self, p: Vec2, exclude: &[String]) -> Option<String> {
        self.shapes
            .iter()
            .rev()
            .filter(|s| s.is_box() && !exclude.contains(&s.id))
            .find(|s| s.outline().is_some_and(|poly| point_in_polygon(p, &poly)))
            .map(|s| s.id.clone())
    }

    /// Ids of the shapes that lie entirely inside `area`, in paint order.
    pub fn ids_in_rect(&self, area: &Rect) -> Vec<String> {
        self.shapes
            .iter()
            .filter(|s| area.contains_rect(&self.bounds(s)))
            .map(|s| s.id.clone())
            .collect()
    }

    /// Writes each bound end's drawn position into its `point`, so the stored file shows every
    /// arrow where it is drawn even for a reader that ignores bindings.
    pub fn settle_arrows(&mut self) {
        let drawn: Vec<(usize, Vec2, Vec2)> = self
            .shapes
            .iter()
            .enumerate()
            .filter_map(|(i, s)| self.arrow_points(s).map(|(a, b)| (i, a, b)))
            .collect();
        for (i, a, b) in drawn {
            if let Kind::Arrow { start, end, .. } = &mut self.shapes[i].kind {
                start.point = a;
                end.point = b;
            }
        }
    }

    /// Moves shapes. An arrow moved without the shape one of its ends is bound to lets go of it.
    pub fn translate(&mut self, ids: &[String], d: Vec2) {
        let moving: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let drawn: HashMap<String, (Vec2, Vec2)> = self
            .shapes
            .iter()
            .filter(|s| moving.contains(s.id.as_str()))
            .filter_map(|s| self.arrow_points(s).map(|p| (s.id.clone(), p)))
            .collect();
        for s in self
            .shapes
            .iter_mut()
            .filter(|s| moving.contains(s.id.as_str()))
        {
            match &mut s.kind {
                Kind::Geo { rect, .. } | Kind::Note { rect, .. } | Kind::Text { rect, .. } => {
                    *rect = rect.translate(d)
                }
                Kind::Line { points } | Kind::Pen { points } => {
                    points.iter_mut().for_each(|p| *p += d)
                }
                Kind::Arrow { start, end, .. } => {
                    let (a, b) = drawn
                        .get(&s.id)
                        .copied()
                        .unwrap_or((start.point, end.point));
                    for (e, at) in [(start, a), (end, b)] {
                        match &e.bind {
                            Some(t) if moving.contains(t.as_str()) => {}
                            _ => {
                                e.bind = None;
                                e.point = at + d;
                            }
                        }
                    }
                }
            }
        }
    }

    /// Scales shapes from the box `from` to the box `to` (a resize of the selection). Text keeps
    /// its measured size and only moves; bound arrow ends follow their shapes on their own.
    pub fn resize(&mut self, ids: &[String], from: Rect, to: Rect) {
        let set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        for s in self
            .shapes
            .iter_mut()
            .filter(|s| set.contains(s.id.as_str()))
        {
            match &mut s.kind {
                Kind::Geo { rect, .. } | Kind::Note { rect, .. } => {
                    let r = Rect::from_points(
                        from.map_point(rect.min, &to),
                        from.map_point(rect.max, &to),
                    );
                    *rect = Rect::from_min_size(
                        r.min,
                        Vec2::new(r.width().max(1.0), r.height().max(1.0)),
                    );
                }
                Kind::Text { rect, .. } => {
                    let min = from.map_point(rect.min, &to);
                    *rect = Rect::from_min_size(min, rect.size());
                }
                Kind::Line { points } | Kind::Pen { points } => {
                    points.iter_mut().for_each(|p| *p = from.map_point(*p, &to))
                }
                Kind::Arrow { start, end, .. } => {
                    for e in [start, end] {
                        if e.bind.is_none() {
                            e.point = from.map_point(e.point, &to);
                        }
                    }
                }
            }
        }
    }

    /// Removes shapes. Arrows bound to a removed shape stay where they were drawn, unbound.
    pub fn delete(&mut self, ids: &[String]) {
        let gone: HashSet<&str> = ids.iter().map(String::as_str).collect();
        self.settle_arrows();
        self.shapes.retain(|s| !gone.contains(s.id.as_str()));
        for s in &mut self.shapes {
            if let Kind::Arrow { start, end, .. } = &mut s.kind {
                for e in [start, end] {
                    if e.bind.as_deref().is_some_and(|t| gone.contains(t)) {
                        e.bind = None;
                    }
                }
            }
        }
    }

    /// Copies shapes, shifted by `offset`, on top of everything. Bindings between copied shapes
    /// point at the copies; bindings to shapes left behind are dropped. Returns the new ids.
    pub fn duplicate(&mut self, ids: &[String], offset: Vec2) -> Vec<String> {
        let set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let mut copies: Vec<Shape> = self
            .shapes
            .iter()
            .filter(|s| set.contains(s.id.as_str()))
            .cloned()
            .collect();
        self.paste(&mut copies, offset)
    }

    /// Adds shapes (from the clipboard or a duplicate) under new ids, shifted by `offset`.
    pub fn paste(&mut self, shapes: &mut [Shape], offset: Vec2) -> Vec<String> {
        let mut renamed = HashMap::new();
        for s in shapes.iter_mut() {
            let id = self.new_id();
            renamed.insert(s.id.clone(), id.clone());
            s.id = id;
        }
        let copied: HashSet<String> = renamed.keys().cloned().collect();
        let mut out = Vec::new();
        for s in shapes.iter() {
            let mut s = s.clone();
            if let Kind::Arrow { start, end, .. } = &mut s.kind {
                for e in [start, end] {
                    e.bind = e
                        .bind
                        .as_ref()
                        .filter(|t| copied.contains(*t))
                        .and_then(|t| renamed.get(t))
                        .cloned();
                }
            }
            match &mut s.kind {
                Kind::Geo { rect, .. } | Kind::Note { rect, .. } | Kind::Text { rect, .. } => {
                    *rect = rect.translate(offset)
                }
                Kind::Arrow { start, end, .. } => {
                    for e in [start, end] {
                        e.point += offset;
                    }
                }
                _ => {}
            }
            if let Some(points) = s.points_mut() {
                points.iter_mut().for_each(|p| *p += offset);
            }
            out.push(s.id.clone());
            self.shapes.push(s);
        }
        out
    }

    /// Moves shapes to the top (`true`) or bottom of the paint order, keeping their own order.
    /// Moves each of `ids` one place forward (towards the top) or backward, past the nearest
    /// shape that is not moving; shapes already at the end stay.
    pub fn reorder_step(&mut self, ids: &[String], forward: bool) {
        let set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let n = self.shapes.len();
        if forward {
            for i in (0..n.saturating_sub(1)).rev() {
                if set.contains(self.shapes[i].id.as_str())
                    && !set.contains(self.shapes[i + 1].id.as_str())
                {
                    self.shapes.swap(i, i + 1);
                }
            }
        } else {
            for i in 1..n {
                if set.contains(self.shapes[i].id.as_str())
                    && !set.contains(self.shapes[i - 1].id.as_str())
                {
                    self.shapes.swap(i, i - 1);
                }
            }
        }
    }

    pub fn reorder(&mut self, ids: &[String], to_front: bool) {
        let set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let (picked, rest): (Vec<Shape>, Vec<Shape>) = std::mem::take(&mut self.shapes)
            .into_iter()
            .partition(|s| set.contains(s.id.as_str()));
        self.shapes = if to_front {
            [rest, picked].concat()
        } else {
            [picked, rest].concat()
        };
    }

    /// Applies `style` to shapes, field by field: only fields set in `change` are written.
    pub fn restyle(&mut self, ids: &[String], change: StyleChange) {
        let set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        for s in self
            .shapes
            .iter_mut()
            .filter(|s| set.contains(s.id.as_str()))
        {
            change.apply(&mut s.style);
        }
    }
}

/// A partial style: what a click in the style panel changes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StyleChange {
    pub color: Option<crate::style::Color>,
    pub fill: Option<crate::style::Fill>,
    pub size: Option<crate::style::Size>,
    pub dash: Option<crate::style::Dash>,
    /// Percent, 10 to 100.
    pub opacity: Option<u8>,
}

impl StyleChange {
    pub fn apply(&self, style: &mut Style) {
        if let Some(v) = self.color {
            style.color = v;
        }
        if let Some(v) = self.fill {
            style.fill = v;
        }
        if let Some(v) = self.size {
            style.size = v;
        }
        if let Some(v) = self.dash {
            style.dash = v;
        }
        if let Some(v) = self.opacity {
            style.opacity = v.clamp(crate::style::MIN_OPACITY, 100);
        }
    }
}

/// Undo and redo as whole-document snapshots. Documents are small enough that a copy per edit
/// costs less than tracking inverse operations, and it cannot get an inverse wrong.
#[derive(Clone, Debug, Default)]
pub struct History {
    undo: Vec<Document>,
    redo: Vec<Document>,
}

impl History {
    pub const LIMIT: usize = 200;

    /// Call with the document as it was before an edit.
    pub fn record(&mut self, before: &Document) {
        if self.undo.last() == Some(before) {
            return;
        }
        self.undo.push(before.clone());
        if self.undo.len() > Self::LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self, doc: &mut Document) -> bool {
        match self.undo.pop() {
            Some(prev) => {
                self.redo.push(std::mem::replace(doc, prev));
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self, doc: &mut Document) -> bool {
        match self.redo.pop() {
            Some(next) => {
                self.undo.push(std::mem::replace(doc, next));
                true
            }
            None => false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}
