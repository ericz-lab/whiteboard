//! The document: shapes in paint order, and every edit the editor makes to them.
//!
//! Edits live here rather than in the UI so they are plain functions over data: the browser
//! editor, the server (validation, SVG export) and the tests all run the same code.

use std::collections::{HashMap, HashSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::geom::{Rect, Vec2, distance_to_polyline, point_in_polygon, segment_polygon_hit};
use crate::style::Style;
use crate::transform::ratio;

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
    /// Turn about the box's centre, in radians, for box shapes (geo, note, text, frame, image).
    /// Lines, strokes and arrows are turned by moving their points and keep 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation: f32,
    /// Mirrored inside its box (geo and image outlines).
    #[serde(default, skip_serializing_if = "is_false")]
    pub flip_x: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub flip_y: bool,
    /// Locked shapes cannot be picked by a click, a brush or the eraser.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Shapes with the same group id are picked and moved together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The frame this shape sits in: it moves with the frame and is clipped to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    #[serde(flatten)]
    pub kind: Kind,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
fn is_false(v: &bool) -> bool {
    !*v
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
    /// A highlighter stroke: wide, translucent, drawn under and over the other shapes.
    Highlight { points: Vec<Vec2> },
    /// A named area; shapes dropped in it become its children.
    Frame {
        rect: Rect,
        #[serde(default)]
        name: String,
    },
    /// A picture stored on the server under `asset` (the SHA-256 of its bytes). `rect` is the
    /// part shown; `crop` says which part of the picture that is.
    Image {
        rect: Rect,
        asset: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        crop: Option<Crop>,
    },
}

/// The shown part of a picture, as fractions of its width and height (0..1, min < max).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Crop {
    pub const FULL: Crop = Crop {
        x0: 0.0,
        y0: 0.0,
        x1: 1.0,
        y1: 1.0,
    };

    pub fn is_valid(&self) -> bool {
        [self.x0, self.y0, self.x1, self.y1]
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
            && self.x1 - self.x0 > 1e-4
            && self.y1 - self.y0 > 1e-4
    }

    /// The whole picture's box, given the box `shown` of this part of it.
    pub fn full_rect(&self, shown: &Rect) -> Rect {
        let w = shown.width() / (self.x1 - self.x0);
        let h = shown.height() / (self.y1 - self.y0);
        let min = Vec2::new(shown.min.x - self.x0 * w, shown.min.y - self.y0 * h);
        Rect::from_min_size(min, Vec2::new(w, h))
    }

    /// The crop that shows `shown` of a picture laid out over `full`.
    pub fn of(shown: &Rect, full: &Rect) -> Crop {
        let fx = |x: f32| ((x - full.min.x) / full.width()).clamp(0.0, 1.0);
        let fy = |y: f32| ((y - full.min.y) / full.height()).clamp(0.0, 1.0);
        Crop {
            x0: fx(shown.min.x),
            y0: fy(shown.min.y),
            x1: fx(shown.max.x),
            y1: fy(shown.max.y),
        }
    }
}

/// Longest frame name.
pub const MAX_NAME: usize = 200;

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
    BadAsset(String),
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
            Error::BadAsset(id) => write!(f, "image {id} names no valid asset"),
        }
    }
}

impl std::error::Error for Error {}

impl Shape {
    pub fn new(id: String, style: Style, kind: Kind) -> Shape {
        Shape {
            id,
            style,
            rotation: 0.0,
            flip_x: false,
            flip_y: false,
            locked: false,
            group: None,
            frame: None,
            kind,
        }
    }

    pub fn is_box(&self) -> bool {
        self.rect().is_some()
    }

    pub fn is_frame(&self) -> bool {
        matches!(self.kind, Kind::Frame { .. })
    }

    /// The box of a geo, note, text, frame or image shape, before rotation.
    pub fn rect(&self) -> Option<Rect> {
        match &self.kind {
            Kind::Geo { rect, .. }
            | Kind::Note { rect, .. }
            | Kind::Text { rect, .. }
            | Kind::Frame { rect, .. }
            | Kind::Image { rect, .. } => Some(*rect),
            _ => None,
        }
    }

    fn rect_mut(&mut self) -> Option<&mut Rect> {
        match &mut self.kind {
            Kind::Geo { rect, .. }
            | Kind::Note { rect, .. }
            | Kind::Text { rect, .. }
            | Kind::Frame { rect, .. }
            | Kind::Image { rect, .. } => Some(rect),
            _ => None,
        }
    }

    /// Maps a point of the unrotated box to where it is drawn.
    pub fn to_page(&self, p: Vec2) -> Vec2 {
        match self.rect() {
            Some(r) if self.rotation != 0.0 => {
                let c = r.center();
                c + (p - c).rotated(self.rotation)
            }
            _ => p,
        }
    }

    /// The inverse of `to_page`.
    pub fn to_local(&self, p: Vec2) -> Vec2 {
        match self.rect() {
            Some(r) if self.rotation != 0.0 => {
                let c = r.center();
                c + (p - c).rotated(-self.rotation)
            }
            _ => p,
        }
    }

    /// The outline in the shape's own (unrotated) frame, flips applied.
    pub fn local_outline(&self) -> Option<Vec<Vec2>> {
        let r = self.rect()?;
        let mut poly = match &self.kind {
            Kind::Geo { geo, rect, .. } => crate::outline::geo_outline(*geo, rect),
            _ => corners(&r),
        };
        self.mirror(&mut poly);
        Some(poly)
    }

    /// Mirrors points inside the box for the shape's flips.
    pub fn mirror(&self, pts: &mut [Vec2]) {
        let Some(r) = self.rect() else { return };
        for p in pts {
            if self.flip_x {
                p.x = r.min.x + r.max.x - p.x;
            }
            if self.flip_y {
                p.y = r.min.y + r.max.y - p.y;
            }
        }
    }

    /// The closed outline of a box shape as drawn, used for hit tests and arrow binding.
    pub fn outline(&self) -> Option<Vec<Vec2>> {
        let poly = self.local_outline()?;
        Some(poly.into_iter().map(|p| self.to_page(p)).collect())
    }

    /// The four corners of the box as drawn.
    pub fn corners(&self) -> Option<[Vec2; 4]> {
        let r = self.rect()?;
        let c = corners(&r);
        Some([
            self.to_page(c[0]),
            self.to_page(c[1]),
            self.to_page(c[2]),
            self.to_page(c[3]),
        ])
    }

    /// The text the shape shows, if it can hold any.
    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            Kind::Geo { label, .. } | Kind::Arrow { label, .. } => Some(label),
            Kind::Note { text, .. } | Kind::Text { text, .. } => Some(text),
            Kind::Frame { name, .. } => Some(name),
            _ => None,
        }
    }

    pub fn set_text(&mut self, value: String) {
        match &mut self.kind {
            Kind::Geo { label, .. } | Kind::Arrow { label, .. } => *label = value,
            Kind::Note { text, .. } | Kind::Text { text, .. } => *text = value,
            Kind::Frame { name, .. } => *name = value,
            _ => {}
        }
    }

    pub fn points(&self) -> Option<&Vec<Vec2>> {
        match &self.kind {
            Kind::Line { points } | Kind::Pen { points } | Kind::Highlight { points } => {
                Some(points)
            }
            _ => None,
        }
    }

    fn points_mut(&mut self) -> Option<&mut Vec<Vec2>> {
        match &mut self.kind {
            Kind::Line { points } | Kind::Pen { points } | Kind::Highlight { points } => {
                Some(points)
            }
            _ => None,
        }
    }

    /// Moves every point of the shape through `f`: the box's centre (the box keeps its size),
    /// stroke points, free arrow ends. Bound arrow ends are left to follow their shapes.
    pub(crate) fn map_points_pub(&mut self, f: impl Fn(Vec2) -> Vec2) {
        self.map_points(f);
    }

    fn map_points(&mut self, f: impl Fn(Vec2) -> Vec2) {
        if let Some(r) = self.rect_mut() {
            let c = r.center();
            *r = r.translate(f(c) - c);
        }
        if let Some(points) = self.points_mut() {
            points.iter_mut().for_each(|p| *p = f(*p));
        }
        if let Kind::Arrow { start, end, .. } = &mut self.kind {
            for e in [start, end] {
                e.point = f(e.point);
            }
        }
    }
}

/// An asset id: 64 lowercase hex digits.
pub fn is_asset_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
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
                Kind::Geo { rect, .. }
                | Kind::Note { rect, .. }
                | Kind::Text { rect, .. }
                | Kind::Frame { rect, .. } => ok(rect.min) && ok(rect.max),
                Kind::Image { rect, asset, crop } => {
                    if !is_asset_id(asset) || crop.is_some_and(|c| !c.is_valid()) {
                        return Err(Error::BadAsset(s.id.clone()));
                    }
                    ok(rect.min) && ok(rect.max)
                }
                Kind::Line { points } | Kind::Pen { points } | Kind::Highlight { points } => {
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
            if !fine || !s.rotation.is_finite() {
                return Err(Error::NotFinite(s.id.clone()));
            }
            if let Kind::Frame { name, .. } = &s.kind
                && name.chars().count() > MAX_NAME
            {
                return Err(Error::TooLarge("frame name"));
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
        self.shapes.push(Shape::new(id.clone(), style, kind));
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
        if let Some(c) = shape.corners() {
            return Rect::around(c).unwrap_or_default();
        }
        match &shape.kind {
            Kind::Arrow { .. } => {
                let (s, e) = self.arrow_points(shape).unwrap_or_default();
                Rect::from_points(s, e)
            }
            _ => shape
                .points()
                .and_then(|p| Rect::around(p.iter().copied()))
                .unwrap_or_default(),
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
            Kind::Highlight { points } => {
                distance_to_polyline(p, points) <= tolerance + s.style.size.highlight_width() / 2.0
            }
            // A frame is picked by its edge (and by its heading, which the editor tests).
            Kind::Frame { .. } => s
                .outline()
                .is_some_and(|poly| distance_to_polyline(p, &closed(poly)) <= tolerance + 2.0),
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
            .filter(|s| s.is_box() && !s.is_frame() && !exclude.contains(&s.id))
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
        let ids = self.with_children(ids);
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
            if let Some(rect) = s.rect_mut() {
                *rect = rect.translate(d);
            }
            if let Some(points) = s.points_mut() {
                points.iter_mut().for_each(|p| *p += d);
            }
            if let Kind::Arrow { start, end, .. } = &mut s.kind {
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

    /// Scales shapes from the box `from` to the box `to` (a resize of the selection). Text keeps
    /// its measured size and only moves; bound arrow ends follow their shapes on their own.
    pub fn resize(&mut self, ids: &[String], from: Rect, to: Rect) {
        let set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        for s in self
            .shapes
            .iter_mut()
            .filter(|s| set.contains(s.id.as_str()))
        {
            if s.rotation != 0.0 && s.rect().is_some() && !matches!(s.kind, Kind::Text { .. }) {
                // A turned box: its centre follows the resize and its sides scale by the
                // factors along the axes they lie closest to.
                let rot = s.rotation;
                let Some(rect) = s.rect_mut() else { continue };
                let c = from.map_point(rect.center(), &to);
                let (sx, sy) = (
                    ratio(to.width(), from.width()),
                    ratio(to.height(), from.height()),
                );
                let quarter = (rot / std::f32::consts::FRAC_PI_2).round() as i32;
                let (kx, ky) = if quarter.rem_euclid(2) == 1 {
                    (sy, sx)
                } else {
                    (sx, sy)
                };
                let size = Vec2::new((rect.width() * kx).max(1.0), (rect.height() * ky).max(1.0));
                *rect = Rect::from_min_size(c - size / 2.0, size);
                continue;
            }
            match &mut s.kind {
                Kind::Geo { rect, .. }
                | Kind::Note { rect, .. }
                | Kind::Frame { rect, .. }
                | Kind::Image { rect, .. } => {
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
                    let c = from.map_point(rect.center(), &to);
                    *rect = Rect::from_min_size(c - rect.size() / 2.0, rect.size());
                }
                Kind::Line { points } | Kind::Pen { points } | Kind::Highlight { points } => {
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
        let ids = self.with_children(ids);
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
        let ids = self.with_children(ids);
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
        // Copied groups get new ids; a group with a single copied member is dropped.
        let mut members: HashMap<String, usize> = HashMap::new();
        for s in shapes.iter() {
            if let Some(g) = &s.group {
                *members.entry(g.clone()).or_default() += 1;
            }
        }
        let mut regroup: HashMap<String, String> = HashMap::new();
        for (g, n) in &members {
            if *n >= 2 {
                let id = self.new_group_id();
                regroup.insert(g.clone(), id);
            }
        }
        let mut out = Vec::new();
        for s in shapes.iter() {
            let mut s = s.clone();
            s.group = s.group.as_ref().and_then(|g| regroup.get(g)).cloned();
            s.frame = s.frame.as_ref().and_then(|f| renamed.get(f)).cloned();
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
            s.map_points(|p| p + offset);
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
