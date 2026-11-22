//! The canvas: camera, tools, pointer and keyboard handling, and painting the document.
//!
//! Every edit goes through board-core. A drag recomputes its result from the document as it was
//! when the drag began (`before`) on every frame, so rounding never accumulates and the finished
//! drag is one undo step.

use board_core::arrange::Align;
use board_core::model::Crop;
use board_core::render::{self, Prim};
use board_core::svg::{LABEL_PADDING, LINE_HEIGHT, NOTE_PADDING};
use board_core::transform::ROTATE_STEP;
use board_core::{
    Color, Dash, Document, End, Fill, Geo, History, Kind, Rect, Shape, Size, Style, StyleChange,
    Theme, Vec2,
};
use egui::{
    Color32, CursorIcon, FontFamily, FontId, Key, Modifiers, Pos2, Sense, Stroke, StrokeKind,
};

pub const HAND: &str = "hand";
pub const CLIP_PREFIX: &str = "whiteboard/v1:";
const MIN_ZOOM: f32 = 0.05;
const MAX_ZOOM: f32 = 8.0;
const HANDLE_PX: f32 = 9.0;
/// How far above the selection the rotate handle sits, in screen px.
const ROTATE_PX: f32 = 22.0;
/// Snap distance in screen px.
const SNAP_PX: f32 = 8.0;
/// Laser: fading starts this long after the last point and takes `LASER_FADE` (seconds).
const LASER_HOLD: f64 = 1.2;
const LASER_FADE: f64 = 0.5;
/// Frame heading: height and gap above the frame, in screen px.
const HEADING_H: f32 = 24.0;
const HEADING_GAP: f32 = 4.0;
const HEADING_FONT: f32 = 12.0;
/// Below this many points a heading is not drawn.
const HEADING_MIN_FONT: f32 = 2.0;
const GRID: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Hand,
    Geo(Geo),
    Line,
    Arrow,
    Pen,
    Text,
    Note,
    Eraser,
    Highlight,
    Laser,
    Frame,
    /// Not a tool one stays on: picking it opens the file chooser for an image.
    Asset,
}

impl Tool {
    pub fn creates(self) -> bool {
        !matches!(
            self,
            Tool::Select | Tool::Hand | Tool::Eraser | Tool::Laser | Tool::Asset
        )
    }
    /// Tools that tool lock keeps after a shape is made (not freehand ones, which stay anyway).
    pub fn lockable(self) -> bool {
        matches!(
            self,
            Tool::Geo(_) | Tool::Line | Tool::Arrow | Tool::Text | Tool::Note | Tool::Frame
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub pan: egui::Vec2,
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            pan: egui::vec2(80.0, 80.0),
            zoom: 1.0,
        }
    }
}

fn v(p: egui::Vec2) -> Vec2 {
    Vec2::new(p.x, p.y)
}

/// What the page around the canvas tells it each frame.
pub struct Look {
    pub theme: Theme,
    pub accent: Color32,
    pub empty_hint: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Handle {
    fx: f32,
    fy: f32,
}

impl Handle {
    const ALL: [Handle; 8] = [
        Handle { fx: 0.0, fy: 0.0 },
        Handle { fx: 0.5, fy: 0.0 },
        Handle { fx: 1.0, fy: 0.0 },
        Handle { fx: 1.0, fy: 0.5 },
        Handle { fx: 1.0, fy: 1.0 },
        Handle { fx: 0.5, fy: 1.0 },
        Handle { fx: 0.0, fy: 1.0 },
        Handle { fx: 0.0, fy: 0.5 },
    ];

    fn at(self, r: &Rect) -> Vec2 {
        Vec2::new(
            r.min.x + r.width() * self.fx,
            r.min.y + r.height() * self.fy,
        )
    }

    fn cursor(self) -> CursorIcon {
        // Corners on the main diagonal (top-left, bottom-right) resize NW–SE, the other two NE–SW;
        // edge midpoints resize along one axis.
        if self.fx == 0.5 {
            CursorIcon::ResizeVertical
        } else if self.fy == 0.5 {
            CursorIcon::ResizeHorizontal
        } else if self.fx == self.fy {
            CursorIcon::ResizeNwSe
        } else {
            CursorIcon::ResizeNeSw
        }
    }

    /// The box `from` with this handle dragged to `p`.
    fn drag(self, from: &Rect, p: Vec2) -> Rect {
        let mut a = from.min;
        let mut b = from.max;
        if self.fx == 0.0 {
            a.x = p.x;
        } else if self.fx == 1.0 {
            b.x = p.x;
        }
        if self.fy == 0.0 {
            a.y = p.y;
        } else if self.fy == 1.0 {
            b.y = p.y;
        }
        Rect::from_points(a, b)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Which {
    Start,
    End,
}

enum Drag {
    None,
    Pan,
    /// `base` is what the move starts from (with any alt copies); `before` is the undo point.
    Move {
        base: Document,
        before: Document,
        start: Vec2,
    },
    /// `from` is the handle frame in its own frame, turned by `rot` (0 for upright bounds).
    Resize {
        before: Document,
        handle: Handle,
        from: Rect,
        rot: f32,
    },
    Marquee {
        start: Vec2,
        now: Vec2,
        base: Vec<String>,
    },
    Create {
        before: Document,
        id: String,
        start: Vec2,
    },
    ArrowEnd {
        before: Document,
        id: String,
        which: Which,
    },
    Pen {
        before: Document,
        id: String,
    },
    Erase {
        hits: Vec<String>,
    },
    Rotate {
        before: Document,
        center: Vec2,
        start: f32,
    },
    Laser,
    /// Trimming a picture by a handle: `from` and `full` in the picture's own frame.
    Crop {
        base: Document,
        id: String,
        handle: Handle,
        from: Rect,
        full: Rect,
        rot: f32,
    },
    /// Moving a picture under its trim.
    CropPan {
        base: Document,
        id: String,
        start: Vec2,
        rect: Rect,
        full: Rect,
        rot: f32,
    },
}

/// A loaded picture, or where its loading stands.
pub enum Asset {
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

pub struct TextEditing {
    pub id: String,
    pub buffer: String,
    before: Document,
    focus: bool,
}

pub struct Editor {
    pub doc: Document,
    pub history: History,
    /// Tool lock: stay on a creating tool after a shape is made.
    pub tool_lock: bool,
    /// The geo shape the tool bar's shape button and G stand for: the last one picked.
    pub last_geo: Geo,
    /// The last copy, for Paste from a menu (the browser hands text over only on ⌘V).
    clip: Option<String>,
    /// The document before a slider drag began.
    live_before: Option<Document>,
    pub selection: Vec<String>,
    pub tool: Tool,
    pub style: Style,
    pub camera: Camera,
    pub editing: Option<TextEditing>,
    /// Set whenever the document changes; the app saves and clears it.
    pub changed: bool,
    drag: Drag,
    bind_hint: Option<String>,
    view: egui::Rect,
    /// Snap to other shapes while moving without holding ⌘ (with ⌘ when off).
    pub snap_mode: bool,
    /// The snap lines of the current move, in canvas units.
    snaps: Vec<(Vec2, Vec2)>,
    /// Laser strokes of the current gesture and when the last point was added.
    laser: Vec<Vec<Vec2>>,
    laser_at: f64,
    now: f64,
    /// Pictures by asset id; the app loads what `missing` asks for.
    pub assets: std::collections::HashMap<String, Asset>,
    pub missing: std::cell::RefCell<Vec<String>>,
    /// The picture being cropped, and the document before cropping began.
    cropping: Option<String>,
    crop_before: Option<Document>,
}

impl Editor {
    pub fn new(doc: Document) -> Editor {
        Editor {
            doc,
            history: History::default(),
            tool_lock: false,
            last_geo: Geo::Rect,
            clip: None,
            live_before: None,
            selection: Vec::new(),
            tool: Tool::Select,
            style: Style::default(),
            camera: Camera::default(),
            editing: None,
            changed: false,
            drag: Drag::None,
            bind_hint: None,
            view: egui::Rect::NOTHING,
            snap_mode: false,
            snaps: Vec::new(),
            laser: Vec::new(),
            laser_at: 0.0,
            now: 0.0,
            assets: std::collections::HashMap::new(),
            missing: std::cell::RefCell::new(Vec::new()),
            cropping: None,
            crop_before: None,
        }
    }

    /// The top-most unlocked shape at `w`: a frame by its heading or edge, anything else by its
    /// ink or inside.
    fn pick(&self, w: Vec2) -> Option<String> {
        let sp = self.to_screen(w);
        if let Some(s) = self
            .doc
            .shapes
            .iter()
            .rev()
            .filter(|s| !s.locked)
            .find(|s| self.heading_rect(s).is_some_and(|r| r.contains(sp)))
        {
            return Some(s.id.clone());
        }
        let tol = self.tolerance();
        self.doc
            .shapes
            .iter()
            .rev()
            .filter(|s| !s.locked)
            .find(|s| self.doc.hits(s, w, tol))
            .map(|s| s.id.clone())
    }

    /// How large a frame's heading is drawn: its full size from 100 % up, and smaller with the
    /// drawing below that, so the headings of a large board do not pile up over it from afar.
    fn heading_scale(&self) -> f32 {
        self.camera.zoom.min(1.0)
    }

    /// Where a frame's heading is on screen; none once it is too small to read or to hit.
    fn heading_rect(&self, s: &Shape) -> Option<egui::Rect> {
        let Kind::Frame { rect, name } = &s.kind else {
            return None;
        };
        let k = self.heading_scale();
        if HEADING_FONT * k < HEADING_MIN_FONT {
            return None;
        }
        let at = self.to_screen(s.to_page(rect.min));
        let label = if name.is_empty() { "Frame" } else { name };
        let text_w: f32 = label
            .chars()
            .map(|c| if c.is_ascii() { 7.0 } else { 12.5 })
            .sum();
        let least = 32.0 * k;
        let w = ((text_w + 12.0) * k)
            .max(least)
            .min((rect.width() * self.camera.zoom).max(least));
        Some(egui::Rect::from_min_size(
            egui::pos2(at.x, at.y - (HEADING_GAP + HEADING_H) * k),
            egui::vec2(w, HEADING_H * k),
        ))
    }

    /// The shape and the rest of its group.
    fn grouped(&self, id: String) -> Vec<String> {
        self.doc.with_groups(&[id])
    }

    pub fn group_selection(&mut self) {
        self.edit(|d, ids| {
            d.group(ids);
        });
    }
    pub fn ungroup_selection(&mut self) {
        self.edit(|d, ids| d.ungroup(ids));
    }
    pub fn can_ungroup(&self) -> bool {
        self.selection
            .iter()
            .any(|id| self.doc.get(id).is_some_and(|s| s.group.is_some()))
    }
    /// Locks the selection, or unlocks it when it is all locked already.
    pub fn toggle_lock(&mut self) {
        let all = self
            .selection
            .iter()
            .all(|id| self.doc.get(id).is_some_and(|s| s.locked));
        self.edit(|d, ids| d.set_locked(ids, !all));
        if !all {
            self.selection.clear();
        }
    }
    pub fn unlock_all(&mut self) {
        self.edit(|d, _| d.unlock_all());
    }
    pub fn any_locked(&self) -> bool {
        self.doc.shapes.iter().any(|s| s.locked)
    }
    pub fn flip(&mut self, horizontal: bool) {
        self.edit(|d, ids| d.flip(ids, horizontal));
    }
    pub fn rotate_by(&mut self, angle: f32) {
        let Some(c) = self.doc.bounds_of(&self.selection).map(|b| b.center()) else {
            return;
        };
        self.edit(|d, ids| d.rotate(ids, c, angle));
    }

    /// Places a picture of `size` pixels in the middle of the view, scaled down to fit.
    pub fn insert_image(&mut self, asset: String, size: Vec2, at: Option<Pos2>) {
        let before = self.doc.clone();
        let room = self.view.size() / self.camera.zoom * 0.7;
        let k = (room.x / size.x.max(1.0))
            .min(room.y / size.y.max(1.0))
            .min(1.0);
        let size = Vec2::new((size.x * k).max(8.0), (size.y * k).max(8.0));
        let c = self.to_world(at.unwrap_or(self.view.center()));
        let id = self.doc.add(
            self.new_shape_style(),
            Kind::Image {
                rect: Rect::from_min_size(c - size / 2.0, size),
                asset,
                crop: None,
            },
        );
        self.doc.reparent(std::slice::from_ref(&id));
        self.tool = Tool::Select;
        self.selection = vec![id];
        self.commit(before);
    }

    fn origin(&self) -> Pos2 {
        self.view.min
    }
    pub fn to_screen(&self, p: Vec2) -> Pos2 {
        self.origin() + self.camera.pan + egui::vec2(p.x, p.y) * self.camera.zoom
    }
    pub fn to_world(&self, s: Pos2) -> Vec2 {
        v((s - self.origin() - self.camera.pan) / self.camera.zoom)
    }
    fn screen_rect(&self, r: &Rect) -> egui::Rect {
        egui::Rect::from_two_pos(self.to_screen(r.min), self.to_screen(r.max))
    }

    /// Records an edit for undo and marks the board for saving, if anything changed.
    fn commit(&mut self, before: Document) {
        if before != self.doc {
            self.history.record(&before);
            self.changed = true;
        }
    }

    fn edit(&mut self, f: impl FnOnce(&mut Document, &[String])) {
        let before = self.doc.clone();
        let ids = self.selection.clone();
        f(&mut self.doc, &ids);
        self.selection.retain(|id| self.doc.get(id).is_some());
        self.commit(before);
    }

    pub fn undo(&mut self) {
        self.finish_text();
        if self.history.undo(&mut self.doc) {
            self.selection.retain(|id| self.doc.get(id).is_some());
            self.changed = true;
        }
    }
    pub fn redo(&mut self) {
        self.finish_text();
        if self.history.redo(&mut self.doc) {
            self.selection.retain(|id| self.doc.get(id).is_some());
            self.changed = true;
        }
    }
    pub fn delete_selection(&mut self) {
        self.edit(|d, ids| d.delete(ids));
        self.selection.clear();
    }
    pub fn duplicate(&mut self) {
        let before = self.doc.clone();
        let ids = self.selection.clone();
        self.selection = self.doc.duplicate(&ids, Vec2::new(24.0, 24.0));
        self.commit(before);
    }
    /// After a shape is made: back to select, unless the tool is locked and lockable.
    fn after_create(&mut self) {
        if !(self.tool_lock && self.tool.lockable()) {
            self.tool = Tool::Select;
        }
    }

    pub fn cut(&mut self, ctx: &egui::Context) {
        self.copy_selection(ctx);
        self.delete_selection();
    }
    /// Paste from a menu: what this editor copied last.
    pub fn paste_last(&mut self, ui: &egui::Ui) {
        if let Some(text) = self.clip.clone() {
            self.paste_text(ui, &text);
        }
    }
    pub fn has_clip(&self) -> bool {
        self.clip.is_some()
    }
    pub fn select_all(&mut self) {
        self.finish_text();
        self.tool = Tool::Select;
        self.selection = self
            .doc
            .shapes
            .iter()
            .filter(|s| !s.locked)
            .map(|s| s.id.clone())
            .collect();
    }
    /// A right click: the shape under the pointer joins or becomes the selection, or the
    /// selection clears on empty canvas.
    pub fn context_select(&mut self, screen: Pos2) {
        self.finish_text();
        self.tool = Tool::Select;
        let hit = self
            .doc
            .hit_test(self.to_world(screen), self.tolerance())
            .map(|s| s.id.clone());
        match hit {
            Some(id) if self.selection.contains(&id) => {}
            Some(id) => self.selection = self.grouped(id),
            None => self.selection.clear(),
        }
    }

    /// The selected shapes alone, as a document (for Copy as SVG).
    pub fn selection_doc(&self) -> Document {
        let mut doc = Document {
            shapes: self
                .doc
                .shapes
                .iter()
                .filter(|s| self.selection.contains(&s.id))
                .cloned()
                .collect(),
            ..Document::default()
        };
        doc.settle_arrows();
        doc
    }

    pub fn reorder_step(&mut self, forward: bool) {
        self.edit(|d, ids| d.reorder_step(ids, forward));
    }
    /// Zooms to the selection (or the whole drawing without one), as large as fits, at most 100 %
    /// for a drawing and up to the zoom limit for a selection.
    pub fn zoom_to_selection(&mut self) {
        let Some(b) = self.doc.bounds_of(&self.selection) else {
            return;
        };
        if self.view.width() <= 0.0 {
            return;
        }
        let b = b.expand(48.0);
        let zoom = (self.view.width() / b.width())
            .min(self.view.height() / b.height())
            .clamp(MIN_ZOOM, 1.0);
        self.camera.zoom = zoom;
        let c = b.center();
        self.camera.pan = self.view.size() / 2.0 - egui::vec2(c.x, c.y) * zoom;
    }

    pub fn align(&mut self, how: Align) {
        self.edit(|d, ids| d.align(ids, how));
    }
    pub fn distribute(&mut self, horizontal: bool) {
        self.edit(|d, ids| d.distribute(ids, horizontal));
    }
    pub fn stack(&mut self, horizontal: bool) {
        self.edit(|d, ids| d.stack(ids, horizontal));
    }
    pub fn stretch(&mut self, horizontal: bool) {
        self.edit(|d, ids| d.stretch(ids, horizontal));
    }

    /// The canvas's place on screen.
    pub fn view(&self) -> egui::Rect {
        self.view
    }
    /// Pans so that the canvas point `p` sits in the middle of the view.
    pub fn center_on(&mut self, p: Vec2) {
        self.camera.pan = self.view.size() / 2.0 - egui::vec2(p.x, p.y) * self.camera.zoom;
    }

    pub fn reorder(&mut self, to_front: bool) {
        self.edit(|d, ids| d.reorder(ids, to_front));
    }

    /// Applies a style change to the selection and to the style new shapes get.
    pub fn restyle(&mut self, change: StyleChange) {
        change.apply(&mut self.style);
        self.edit(|d, ids| d.restyle(ids, change));
    }

    /// A style change while a slider is dragged: applied at once, recorded as one undo step
    /// when the drag ends ([`Editor::restyle_end`]).
    pub fn restyle_live(&mut self, change: StyleChange) {
        if self.live_before.is_none() {
            self.live_before = Some(self.doc.clone());
        }
        change.apply(&mut self.style);
        let ids = self.selection.clone();
        self.doc.restyle(&ids, change);
        self.changed = true;
    }

    pub fn restyle_end(&mut self) {
        if let Some(before) = self.live_before.take() {
            self.commit(before);
        }
    }

    /// The style the panel shows: the first selected shape's, or the one for new shapes.
    pub fn shown_style(&self) -> Style {
        self.selection
            .first()
            .and_then(|id| self.doc.get(id))
            .map_or(self.style, |s| s.style)
    }

    /// The next zoom step up or down (0.05 … 8), skipping a step that is less than half a gap
    /// away, about the view's centre.
    pub fn zoom_step(&mut self, zoom_in: bool) {
        const STEPS: [f32; 8] = [0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0];
        let z = self.camera.zoom;
        let target = if zoom_in {
            let mut it = STEPS.iter().copied().filter(|s| *s > z + 1e-4);
            match (it.next(), it.next()) {
                (Some(a), Some(b)) if a - z < (b - a) / 2.0 => b,
                (Some(a), _) => a,
                _ => z,
            }
        } else {
            let mut it = STEPS.iter().rev().copied().filter(|s| *s < z - 1e-4);
            match (it.next(), it.next()) {
                (Some(a), Some(b)) if z - a < (a - b) / 2.0 => b,
                (Some(a), _) => a,
                _ => z,
            }
        };
        self.zoom_by(target / z);
    }

    pub fn set_tool(&mut self, tool: Tool) {
        if let Tool::Geo(g) = tool {
            self.last_geo = g;
        }
        if tool == Tool::Asset {
            return;
        }
        self.finish_text();
        self.tool = tool;
        if tool != Tool::Select {
            self.selection.clear();
        }
    }

    pub fn zoom_at(&mut self, screen: Pos2, factor: f32) {
        let world = self.to_world(screen);
        self.camera.zoom = (self.camera.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.camera.pan = screen - self.origin() - egui::vec2(world.x, world.y) * self.camera.zoom;
    }
    pub fn zoom_by(&mut self, factor: f32) {
        self.zoom_at(self.view.center(), factor);
    }
    pub fn reset_zoom(&mut self) {
        self.zoom_at(self.view.center(), 1.0 / self.camera.zoom);
    }

    /// Fits the whole drawing in view, never above 100 %.
    pub fn fit(&mut self) {
        let Some(b) = self.doc.content_bounds() else {
            self.camera = Camera::default();
            return;
        };
        if self.view.width() <= 0.0 {
            return;
        }
        let b = b.expand(48.0);
        let zoom = (self.view.width() / b.width())
            .min(self.view.height() / b.height())
            .clamp(MIN_ZOOM, 1.0);
        self.camera.zoom = zoom;
        let c = b.center();
        self.camera.pan = self.view.size() / 2.0 - egui::vec2(c.x, c.y) * zoom;
    }

    /// Replaces the board: a different board was opened or reloaded.
    pub fn load(&mut self, doc: Document) {
        self.doc = doc;
        self.history.clear();
        self.selection.clear();
        self.editing = None;
        self.drag = Drag::None;
        self.changed = false;
        self.fit();
    }

    /// The text box for a new text shape or after an edit, measured with the real font.
    fn measure(ui: &egui::Ui, text: &str, size: Size) -> Vec2 {
        let font = FontId::new(size.font_px(), FontFamily::Name(HAND.into()));
        let shown = if text.is_empty() { " " } else { text };
        let g = ui
            .painter()
            .layout_no_wrap(shown.to_owned(), font, Color32::WHITE);
        Vec2::new(
            g.size().x.max(8.0),
            g.size().y.max(size.font_px() * LINE_HEIGHT),
        )
    }

    pub fn start_text(&mut self, id: String, before: Document) {
        let buffer = self
            .doc
            .get(&id)
            .and_then(Shape::text)
            .unwrap_or_default()
            .to_owned();
        self.selection = vec![id.clone()];
        self.editing = Some(TextEditing {
            id,
            buffer,
            before,
            focus: true,
        });
    }

    /// Ends text editing, writing the text into its shape. Empty free text is removed.
    pub fn finish_text(&mut self) {
        let Some(t) = self.editing.take() else { return };
        let empty = t.buffer.trim().is_empty();
        let is_text = matches!(
            self.doc.get(&t.id).map(|s| &s.kind),
            Some(Kind::Text { .. })
        );
        if is_text && empty {
            self.doc.delete(std::slice::from_ref(&t.id));
            self.selection.clear();
        } else if let Some(s) = self.doc.get_mut(&t.id) {
            s.set_text(t.buffer);
        }
        self.commit(t.before);
    }

    fn new_shape_style(&self) -> Style {
        self.style
    }

    pub fn paste_text(&mut self, ui: &egui::Ui, text: &str) {
        let before = self.doc.clone();
        if let Some(json) = text.strip_prefix(CLIP_PREFIX) {
            let Ok(mut shapes) = serde_json::from_str::<Vec<Shape>>(json) else {
                return;
            };
            let probe = Document {
                shapes: shapes.clone(),
                ..Document::default()
            };
            if probe.validate().is_err() {
                return;
            }
            // Paste where the pointer is, keeping the shapes' layout.
            let at = ui
                .input(|i| i.pointer.hover_pos())
                .filter(|p| self.view.contains(*p))
                .unwrap_or(self.view.center());
            let offset = probe
                .content_bounds()
                .map_or(Vec2::ZERO, |b| self.to_world(at) - b.center());
            self.selection = self.doc.paste(&mut shapes, offset);
        } else if !text.trim().is_empty() {
            let text: String = text.chars().take(board_core::model::MAX_TEXT).collect();
            let size = self.style.size;
            let at = self.to_world(self.view.center());
            let m = Self::measure(ui, &text, size);
            let id = self.doc.add(
                self.new_shape_style(),
                Kind::Text {
                    rect: Rect::from_min_size(at - m / 2.0, m),
                    text,
                },
            );
            self.selection = vec![id];
        }
        self.commit(before);
    }

    pub fn copy_selection(&mut self, ctx: &egui::Context) {
        let shapes: Vec<&Shape> = self
            .doc
            .shapes
            .iter()
            .filter(|s| self.selection.contains(&s.id))
            .collect();
        if !shapes.is_empty()
            && let Ok(json) = serde_json::to_string(&shapes)
        {
            let text = format!("{CLIP_PREFIX}{json}");
            self.clip = Some(text.clone());
            ctx.copy_text(text);
        }
    }

    fn keyboard(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.editing.is_some() || ctx.egui_wants_keyboard_input() {
            return;
        }
        let events = ui.input(|i| i.events.clone());
        for e in &events {
            match e {
                egui::Event::Copy => self.copy_selection(&ctx),
                egui::Event::Cut => self.cut(&ctx),
                egui::Event::Paste(text) => self.paste_text(ui, text),
                _ => {}
            }
        }
        let cmd = Modifiers::COMMAND;
        let shift_cmd = Modifiers::COMMAND | Modifiers::SHIFT;
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if pressed(shift_cmd, Key::Z) || pressed(cmd, Key::Y) {
            self.redo();
        } else if pressed(cmd, Key::Z) {
            self.undo();
        }
        if pressed(cmd, Key::D) {
            self.duplicate();
        }
        if pressed(cmd, Key::A) {
            self.select_all();
        }
        if pressed(cmd, Key::Equals)
            || pressed(cmd, Key::Plus)
            || pressed(Modifiers::NONE, Key::Equals)
            || pressed(Modifiers::NONE, Key::Plus)
        {
            self.zoom_step(true);
        }
        if pressed(cmd, Key::Minus) || pressed(Modifiers::NONE, Key::Minus) {
            self.zoom_step(false);
        }
        if pressed(Modifiers::SHIFT, Key::Num1) {
            self.fit();
        }
        if pressed(Modifiers::SHIFT, Key::Num2) {
            self.zoom_to_selection();
        }
        if pressed(Modifiers::SHIFT, Key::Num0) {
            self.reset_zoom();
        }
        if pressed(Modifiers::NONE, Key::Delete) || pressed(Modifiers::NONE, Key::Backspace) {
            self.delete_selection();
        }
        if self.cropping.is_some()
            && (pressed(Modifiers::NONE, Key::Enter) || pressed(Modifiers::NONE, Key::Escape))
        {
            self.end_crop();
            return;
        }
        if pressed(Modifiers::NONE, Key::Enter)
            && let [id] = self.selection.as_slice()
            && self.doc.get(id).and_then(Shape::text).is_some()
        {
            let id = id.clone();
            let before = self.doc.clone();
            self.start_text(id, before);
            return;
        }
        if pressed(Modifiers::NONE, Key::Escape) {
            self.selection.clear();
            self.tool = Tool::Select;
        }
        if pressed(Modifiers::ALT, Key::CloseBracket) {
            self.reorder_step(true);
        }
        if pressed(Modifiers::ALT, Key::OpenBracket) {
            self.reorder_step(false);
        }
        if pressed(Modifiers::NONE, Key::CloseBracket) {
            self.reorder(true);
        }
        if pressed(Modifiers::NONE, Key::OpenBracket) {
            self.reorder(false);
        }
        if pressed(Modifiers::NONE, Key::G) {
            self.set_tool(Tool::Geo(self.last_geo));
        }
        if !self.selection.is_empty() {
            for (key, d) in [
                (Key::ArrowLeft, Vec2::new(-1.0, 0.0)),
                (Key::ArrowRight, Vec2::new(1.0, 0.0)),
                (Key::ArrowUp, Vec2::new(0.0, -1.0)),
                (Key::ArrowDown, Vec2::new(0.0, 1.0)),
            ] {
                let step = if pressed(Modifiers::SHIFT, key) {
                    10.0
                } else if pressed(Modifiers::NONE, key) {
                    1.0
                } else {
                    continue;
                };
                self.edit(|doc, ids| doc.translate(ids, d * step));
            }
        }
        if pressed(shift_cmd, Key::G) {
            self.ungroup_selection();
        }
        if pressed(cmd, Key::G) {
            self.group_selection();
        }
        if pressed(Modifiers::ALT | Modifiers::SHIFT, Key::H) {
            self.distribute(true);
        }
        if pressed(Modifiers::ALT | Modifiers::SHIFT, Key::V) {
            self.distribute(false);
        }
        for (key, how) in [
            (Key::A, Align::Left),
            (Key::H, Align::CenterH),
            (Key::D, Align::Right),
            (Key::W, Align::Top),
            (Key::V, Align::CenterV),
            (Key::S, Align::Bottom),
        ] {
            if pressed(Modifiers::ALT, key) {
                self.align(how);
            }
        }
        if pressed(Modifiers::SHIFT, Key::H) {
            self.flip(true);
        }
        if pressed(Modifiers::SHIFT, Key::V) {
            self.flip(false);
        }
        if pressed(Modifiers::SHIFT, Key::L) {
            self.toggle_lock();
        }
        if pressed(Modifiers::SHIFT, Key::D) {
            self.set_tool(Tool::Highlight);
        }
        if pressed(Modifiers::NONE, Key::Q) {
            self.tool_lock = !self.tool_lock;
        }
        let tools = [
            (Key::V, Tool::Select),
            (Key::H, Tool::Hand),
            (Key::R, Tool::Geo(Geo::Rect)),
            (Key::O, Tool::Geo(Geo::Ellipse)),
            (Key::L, Tool::Line),
            (Key::A, Tool::Arrow),
            (Key::D, Tool::Pen),
            (Key::B, Tool::Pen),
            (Key::X, Tool::Pen),
            (Key::T, Tool::Text),
            (Key::N, Tool::Note),
            (Key::E, Tool::Eraser),
            (Key::K, Tool::Laser),
            (Key::F, Tool::Frame),
        ];
        for (key, tool) in tools {
            if pressed(Modifiers::NONE, key) {
                self.set_tool(tool);
            }
        }
    }

    /// The move `d` adjusted so the moving shapes' edges or centres line up with another
    /// shape's, within the snap distance; and the lines to show for it.
    fn snap_move(&self, base: &Document, moving: &[String], d: Vec2) -> (Vec2, Vec<(Vec2, Vec2)>) {
        let ids = base.with_children(moving);
        let Some(b) = base.bounds_of(&ids) else {
            return (d, Vec::new());
        };
        let seen = Rect::from_points(self.to_world(self.view.min), self.to_world(self.view.max));
        let others: Vec<Rect> = base
            .shapes
            .iter()
            .filter(|s| !ids.contains(&s.id) && !matches!(s.kind, Kind::Arrow { .. }))
            .map(|s| base.bounds(s))
            .filter(|r| r.intersects(&seen))
            .collect();
        let reach = SNAP_PX / self.camera.zoom;
        let axis = |mine: [f32; 3], pick: &dyn Fn(&Rect) -> [f32; 3]| -> Option<f32> {
            let mut best: Option<f32> = None;
            for o in &others {
                for c in pick(o) {
                    for m in mine {
                        let gap = c - m;
                        if gap.abs() <= reach && best.is_none_or(|b| gap.abs() < b.abs()) {
                            best = Some(gap);
                        }
                    }
                }
            }
            best
        };
        let xs = |r: &Rect| [r.min.x, r.center().x, r.max.x];
        let ys = |r: &Rect| [r.min.y, r.center().y, r.max.y];
        let moved = b.translate(d);
        let dx = axis(xs(&moved), &xs).unwrap_or(0.0);
        let dy = axis(ys(&moved), &ys).unwrap_or(0.0);
        let d = d + Vec2::new(dx, dy);
        let at = b.translate(d);
        let mut lines = Vec::new();
        for o in &others {
            for x in xs(&at) {
                if xs(o).iter().any(|c| (c - x).abs() < 0.01) {
                    lines.push((
                        Vec2::new(x, at.min.y.min(o.min.y)),
                        Vec2::new(x, at.max.y.max(o.max.y)),
                    ));
                }
            }
            for y in ys(&at) {
                if ys(o).iter().any(|c| (c - y).abs() < 0.01) {
                    lines.push((
                        Vec2::new(at.min.x.min(o.min.x), y),
                        Vec2::new(at.max.x.max(o.max.x), y),
                    ));
                }
            }
        }
        (d, lines)
    }

    /// The selection's bounds, when it can be resized with handles.
    fn handle_box(&self) -> Option<Rect> {
        match self.selection.as_slice() {
            [] => None,
            [one] if matches!(self.doc.get(one).map(|s| &s.kind), Some(Kind::Arrow { .. })) => None,
            ids => self.doc.bounds_of(ids),
        }
    }

    /// The box the handles sit on, in its own frame, and its turn about its centre: a single
    /// turned shape (or the picture being cropped) keeps its own frame; anything else gets the
    /// upright bounds.
    fn handle_frame(&self) -> Option<(Rect, f32)> {
        if let Some(id) = &self.cropping {
            let s = self.doc.get(id)?;
            return Some((s.rect()?, s.rotation));
        }
        if let [id] = self.selection.as_slice()
            && let Some(s) = self.doc.get(id)
            && s.rotation != 0.0
            && !matches!(s.kind, Kind::Text { .. })
            && let Some(r) = s.rect()
        {
            return Some((r, s.rotation));
        }
        self.handle_box().map(|b| (b, 0.0))
    }

    /// A point of the handle frame, on the page.
    fn frame_point(rect: &Rect, rot: f32, p: Vec2) -> Vec2 {
        let c = rect.center();
        c + (p - c).rotated(rot)
    }

    /// The rotate handle: a dot above the middle of the selection's top edge.
    fn rotate_handle(&self) -> Option<Pos2> {
        if self.cropping.is_some() {
            return None;
        }
        let (r, rot) = self.handle_frame()?;
        let top = self.to_screen(Self::frame_point(&r, rot, Vec2::new(r.center().x, r.min.y)));
        let up = Vec2::new(0.0, -1.0).rotated(rot);
        Some(top + egui::vec2(up.x, up.y) * ROTATE_PX)
    }

    fn rotate_under(&self, p: Pos2) -> bool {
        self.rotate_handle()
            .is_some_and(|h| h.distance(p) <= HANDLE_PX)
    }

    fn handle_under(&self, p: Pos2) -> Option<(Handle, Rect, f32)> {
        let (b, rot) = self.handle_frame()?;
        Handle::ALL
            .into_iter()
            .find(|h| {
                self.to_screen(Self::frame_point(&b, rot, h.at(&b)))
                    .distance(p)
                    <= HANDLE_PX
            })
            .map(|h| (h, b, rot))
    }

    /// Starts cropping a picture: its handles then trim it and a drag inside moves the picture
    /// under the trim.
    pub fn start_crop(&mut self, id: String) {
        self.finish_text();
        self.end_crop();
        if matches!(self.doc.get(&id).map(|s| &s.kind), Some(Kind::Image { .. })) {
            self.crop_before = Some(self.doc.clone());
            self.selection = vec![id.clone()];
            self.cropping = Some(id);
        }
    }

    /// The one selected picture, if that is the selection.
    pub fn single_image(&self) -> Option<String> {
        match self.selection.as_slice() {
            [id] if matches!(self.doc.get(id).map(|s| &s.kind), Some(Kind::Image { .. })) => {
                Some(id.clone())
            }
            _ => None,
        }
    }

    pub fn end_crop(&mut self) {
        self.cropping = None;
        if let Some(before) = self.crop_before.take() {
            self.commit(before);
        }
    }

    /// The picture being cropped: its id, shown box, whole box (both in its own frame), turn.
    fn crop_state(&self) -> Option<(String, Rect, Rect, f32)> {
        let id = self.cropping.as_ref()?;
        let s = self.doc.get(id)?;
        let Kind::Image { rect, crop, .. } = &s.kind else {
            return None;
        };
        let full = crop.unwrap_or(Crop::FULL).full_rect(rect);
        Some((id.clone(), *rect, full, s.rotation))
    }

    fn arrow_end_under(&self, p: Pos2) -> Option<(String, Which)> {
        let [id] = self.selection.as_slice() else {
            return None;
        };
        let shape = self.doc.get(id)?;
        let (a, b) = self.doc.arrow_points(shape)?;
        if self.to_screen(b).distance(p) <= HANDLE_PX + 2.0 {
            Some((id.clone(), Which::End))
        } else if self.to_screen(a).distance(p) <= HANDLE_PX + 2.0 {
            Some((id.clone(), Which::Start))
        } else {
            None
        }
    }

    fn tolerance(&self) -> f32 {
        6.0 / self.camera.zoom
    }

    /// Shows the canvas filling `ui`, handles input on it and paints the board.
    /// Draws the canvas and handles its input; the response is the canvas's, for a context menu.
    pub fn show(&mut self, ui: &mut egui::Ui, look: &Look) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if self.view == egui::Rect::NOTHING {
            self.view = rect;
            self.fit();
        }
        self.view = rect;
        self.keyboard(ui);
        self.navigate(ui, &response);
        self.pointer(ui, &response);
        self.paint(ui, look);
        self.text_overlay(ui, look);
        response
    }

    fn navigate(&mut self, ui: &egui::Ui, response: &egui::Response) {
        let (zoom, scroll, hover) = ui.input(|i| {
            (
                i.zoom_delta(),
                i.smooth_scroll_delta(),
                i.pointer.hover_pos(),
            )
        });
        if let Some(p) = hover.filter(|p| self.view.contains(*p)) {
            if (zoom - 1.0).abs() > f32::EPSILON {
                self.zoom_at(p, zoom);
            } else if scroll != egui::Vec2::ZERO && self.editing.is_none() {
                self.camera.pan += scroll;
            }
        }
        let space = self.editing.is_none() && ui.input(|i| i.key_down(Key::Space));
        let panning = response.dragged_by(egui::PointerButton::Middle)
            || (response.dragged_by(egui::PointerButton::Primary)
                && (space || self.tool == Tool::Hand))
            || matches!(self.drag, Drag::Pan);
        if panning && response.dragged() {
            self.camera.pan += response.drag_delta();
            self.drag = Drag::Pan;
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if space || self.tool == Tool::Hand {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        if response.drag_stopped() && matches!(self.drag, Drag::Pan) {
            self.drag = Drag::None;
        }
    }

    fn pointer(&mut self, ui: &egui::Ui, response: &egui::Response) {
        if matches!(self.drag, Drag::Pan)
            || ui.input(|i| i.key_down(Key::Space)) && self.editing.is_none()
        {
            return;
        }
        let (shift, alt, cmd) =
            ui.input(|i| (i.modifiers.shift, i.modifiers.alt, i.modifiers.command));
        let hover = response.hover_pos();
        self.now = ui.input(|i| i.time);

        // Cursor feedback before anything is pressed.
        if let Some(p) = hover
            && matches!(self.drag, Drag::None)
        {
            if self.tool == Tool::Select {
                if self.rotate_under(p) {
                    ui.ctx().set_cursor_icon(CursorIcon::Alias);
                } else if let Some((h, _, _)) = self.handle_under(p) {
                    ui.ctx().set_cursor_icon(h.cursor());
                } else if self.arrow_end_under(p).is_some() {
                    ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                } else if self.pick(self.to_world(p)).is_some() {
                    ui.ctx().set_cursor_icon(CursorIcon::Move);
                }
            } else if self.tool == Tool::Text {
                ui.ctx().set_cursor_icon(CursorIcon::Text);
            } else if self.tool.creates() || self.tool == Tool::Eraser {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }
        }

        if response.double_clicked() && self.tool == Tool::Select {
            if let Some(p) = response.interact_pointer_pos() {
                let w = self.to_world(p);
                let before = self.doc.clone();
                if let Some(id) = self.pick(w).filter(|id| {
                    matches!(self.doc.get(id).map(|s| &s.kind), Some(Kind::Image { .. }))
                }) {
                    self.start_crop(id);
                    return;
                }
                match self
                    .pick(w)
                    .filter(|id| self.doc.get(id).and_then(Shape::text).is_some())
                {
                    Some(id) => self.start_text(id, before),
                    None => {
                        let id = self.add_text_at(ui, w);
                        self.start_text(id, before);
                    }
                }
            }
            return;
        }

        if response.clicked() {
            if let Some(p) = response.interact_pointer_pos() {
                if self.cropping.is_some() && self.pick(self.to_world(p)) != self.cropping {
                    self.end_crop();
                }
                self.finish_text();
                self.click(ui, self.to_world(p), shift);
            }
            return;
        }

        if response.drag_started_by(egui::PointerButton::Primary) {
            let p = ui
                .input(|i| i.pointer.press_origin())
                .or(response.interact_pointer_pos());
            if let Some(p) = p {
                self.finish_text();
                self.drag_start(p, shift, alt);
            }
        }
        if response.dragged_by(egui::PointerButton::Primary)
            && let Some(p) = response.interact_pointer_pos()
        {
            self.drag_update(p, shift, cmd);
        }
        if response.drag_stopped() {
            self.drag_end(ui);
        }
    }

    fn add_text_at(&mut self, ui: &egui::Ui, w: Vec2) -> String {
        let size = self.style.size;
        let m = Self::measure(ui, "", size);
        let min = w - Vec2::new(0.0, m.y / 2.0);
        self.doc.add(
            self.new_shape_style(),
            Kind::Text {
                rect: Rect::from_min_size(min, m),
                text: String::new(),
            },
        )
    }

    fn click(&mut self, ui: &egui::Ui, w: Vec2, shift: bool) {
        match self.tool {
            Tool::Select => {
                let hit = self.pick(w).map(|id| self.grouped(id));
                match (hit, shift) {
                    (Some(ids), true) => {
                        if self.selection.contains(&ids[0]) {
                            self.selection.retain(|s| !ids.contains(s));
                        } else {
                            self.selection.extend(ids);
                        }
                    }
                    (Some(ids), false) => self.selection = ids,
                    (None, false) => self.selection.clear(),
                    (None, true) => {}
                }
            }
            Tool::Eraser => {
                if let Some(id) = self.pick(w) {
                    let before = self.doc.clone();
                    let ids = self.grouped(id);
                    self.doc.delete(&ids);
                    self.selection.retain(|s| !ids.contains(s));
                    self.commit(before);
                }
            }
            Tool::Frame => {
                let before = self.doc.clone();
                let size = Vec2::new(320.0, 180.0);
                let id = self.doc.add(
                    self.new_shape_style(),
                    Kind::Frame {
                        rect: Rect::from_min_size(w - size / 2.0, size),
                        name: String::new(),
                    },
                );
                self.doc.adopt(&id);
                self.after_create();
                self.selection = vec![id];
                self.commit(before);
            }
            Tool::Highlight => {
                let before = self.doc.clone();
                let id = self
                    .doc
                    .add(self.new_shape_style(), Kind::Highlight { points: vec![w] });
                self.doc.reparent(&[id]);
                self.commit(before);
            }
            Tool::Laser | Tool::Asset => {}
            Tool::Geo(_) | Tool::Note => {
                let before = self.doc.clone();
                let (kind, size) = match self.tool {
                    Tool::Note => (None, Vec2::new(200.0, 200.0)),
                    Tool::Geo(g) => (Some(g), Vec2::new(160.0, 110.0)),
                    _ => (None, Vec2::ZERO),
                };
                let rect = Rect::from_min_size(w - size / 2.0, size);
                let id = match kind {
                    Some(geo) => self.doc.add(
                        self.new_shape_style(),
                        Kind::Geo {
                            geo,
                            rect,
                            label: String::new(),
                        },
                    ),
                    None => self.doc.add(
                        self.note_style(),
                        Kind::Note {
                            rect,
                            text: String::new(),
                        },
                    ),
                };
                self.after_create();
                if kind.is_none() {
                    self.start_text(id, before);
                } else {
                    self.doc.reparent(std::slice::from_ref(&id));
                    self.selection = vec![id];
                    self.commit(before);
                }
            }
            Tool::Text => {
                let before = self.doc.clone();
                let id = self.add_text_at(ui, w);
                self.after_create();
                self.start_text(id, before);
            }
            Tool::Pen => {
                let before = self.doc.clone();
                let id = self
                    .doc
                    .add(self.new_shape_style(), Kind::Pen { points: vec![w] });
                self.doc.reparent(&[id]);
                self.commit(before);
            }
            Tool::Hand | Tool::Line | Tool::Arrow => {}
        }
    }

    /// Notes default to yellow unless a colour was picked for them.
    fn note_style(&self) -> Style {
        let mut s = self.new_shape_style();
        if s.color == Color::Black {
            s.color = Color::Yellow;
        }
        s
    }

    fn drag_start(&mut self, p: Pos2, shift: bool, alt: bool) {
        let w = self.to_world(p);
        if self.tool == Tool::Select
            && let Some((id, rect, full, rot)) = self.crop_state()
        {
            if let Some((handle, from, _)) = self.handle_under(p) {
                self.drag = Drag::Crop {
                    base: self.doc.clone(),
                    id,
                    handle,
                    from,
                    full,
                    rot,
                };
                return;
            }
            if self.pick(w).as_ref() == Some(&id) {
                self.drag = Drag::CropPan {
                    base: self.doc.clone(),
                    id,
                    start: w,
                    rect,
                    full,
                    rot,
                };
                return;
            }
            self.end_crop();
        }
        let before = self.doc.clone();
        self.drag = match self.tool {
            Tool::Select => {
                if let Some((id, which)) = self.arrow_end_under(p) {
                    Drag::ArrowEnd { before, id, which }
                } else if self.rotate_under(p)
                    && let Some((b, _)) = self.handle_frame()
                {
                    let center = b.center();
                    let d = w - center;
                    Drag::Rotate {
                        before,
                        center,
                        start: d.y.atan2(d.x),
                    }
                } else if let Some((handle, from, rot)) = self.handle_under(p) {
                    Drag::Resize {
                        before,
                        handle,
                        from,
                        rot,
                    }
                } else if let Some(id) = self.pick(w) {
                    if !self.selection.contains(&id) {
                        let ids = self.grouped(id);
                        if shift {
                            self.selection.extend(ids);
                        } else {
                            self.selection = ids;
                        }
                    }
                    if alt {
                        // Alt-drag moves a copy and leaves the original.
                        let ids = self.selection.clone();
                        self.selection = self.doc.duplicate(&ids, Vec2::ZERO);
                    }
                    Drag::Move {
                        base: self.doc.clone(),
                        before,
                        start: w,
                    }
                } else {
                    let base = if shift {
                        self.selection.clone()
                    } else {
                        Vec::new()
                    };
                    self.selection = base.clone();
                    Drag::Marquee {
                        start: w,
                        now: w,
                        base,
                    }
                }
            }
            Tool::Geo(geo) => {
                let id = self.doc.add(
                    self.new_shape_style(),
                    Kind::Geo {
                        geo,
                        rect: Rect::from_points(w, w),
                        label: String::new(),
                    },
                );
                Drag::Create {
                    before,
                    id,
                    start: w,
                }
            }
            Tool::Note => {
                let id = self.doc.add(
                    self.note_style(),
                    Kind::Note {
                        rect: Rect::from_points(w, w),
                        text: String::new(),
                    },
                );
                Drag::Create {
                    before,
                    id,
                    start: w,
                }
            }
            Tool::Line => {
                let id = self
                    .doc
                    .add(self.new_shape_style(), Kind::Line { points: vec![w, w] });
                Drag::Create {
                    before,
                    id,
                    start: w,
                }
            }
            Tool::Arrow => {
                let bind = self.doc.bind_target(w, &[]);
                let id = self.doc.add(
                    self.new_shape_style(),
                    Kind::Arrow {
                        start: End { point: w, bind },
                        end: End::free(w),
                        label: String::new(),
                    },
                );
                Drag::ArrowEnd {
                    before,
                    id,
                    which: Which::End,
                }
            }
            Tool::Pen => {
                let id = self
                    .doc
                    .add(self.new_shape_style(), Kind::Pen { points: vec![w] });
                Drag::Pen { before, id }
            }
            Tool::Highlight => {
                let id = self
                    .doc
                    .add(self.new_shape_style(), Kind::Highlight { points: vec![w] });
                Drag::Pen { before, id }
            }
            Tool::Frame => {
                let id = self.doc.add(
                    self.new_shape_style(),
                    Kind::Frame {
                        rect: Rect::from_points(w, w),
                        name: String::new(),
                    },
                );
                Drag::Create {
                    before,
                    id,
                    start: w,
                }
            }
            Tool::Laser => {
                if self.now - self.laser_at > LASER_HOLD + LASER_FADE {
                    self.laser.clear();
                }
                self.laser.push(vec![w]);
                self.laser_at = self.now;
                Drag::Laser
            }
            Tool::Eraser => Drag::Erase { hits: Vec::new() },
            Tool::Text | Tool::Hand | Tool::Asset => Drag::None,
        };
    }

    fn drag_update(&mut self, p: Pos2, shift: bool, cmd: bool) {
        let w = self.to_world(p);
        let zoom = self.camera.zoom;
        let selection = self.selection.clone();
        let snapping = self.snap_mode != cmd;
        // Pictures keep their proportions.
        let keep_aspect = shift
            || matches!(selection.as_slice(), [one]
                if matches!(self.doc.get(one).map(|s| &s.kind), Some(Kind::Image { .. })));
        match &mut self.drag {
            Drag::Crop {
                base,
                id,
                handle,
                from,
                full,
                rot,
            } => {
                let c = from.center();
                let local = c + (w - c).rotated(-*rot);
                let to = handle.drag(from, local);
                let min = Vec2::new(to.min.x.max(full.min.x), to.min.y.max(full.min.y));
                let max = Vec2::new(to.max.x.min(full.max.x), to.max.y.min(full.max.y));
                let to = Rect::from_points(
                    min,
                    Vec2::new(max.x.max(min.x + 8.0), max.y.max(min.y + 8.0)),
                );
                let crop = Crop::of(&to, full);
                let nc = c + (to.center() - c).rotated(*rot);
                let mut d = base.clone();
                d.set_box(
                    id,
                    Rect::from_min_size(nc - to.size() / 2.0, to.size()),
                    Some(crop),
                );
                self.doc = d;
            }
            Drag::CropPan {
                base,
                id,
                start,
                rect,
                full,
                rot,
            } => {
                let mut dl = (w - *start).rotated(-*rot);
                dl.x = dl.x.clamp(rect.max.x - full.max.x, rect.min.x - full.min.x);
                dl.y = dl.y.clamp(rect.max.y - full.max.y, rect.min.y - full.min.y);
                let crop = Crop::of(rect, &full.translate(dl));
                let mut d = base.clone();
                d.set_box(id, *rect, Some(crop));
                self.doc = d;
            }
            Drag::Move { base, start, .. } => {
                let mut delta = w - *start;
                if shift {
                    // Keep to the axis moved along most.
                    if delta.x.abs() > delta.y.abs() {
                        delta.y = 0.0;
                    } else {
                        delta.x = 0.0;
                    }
                }
                let base = base.clone();
                self.snaps.clear();
                if snapping {
                    let (d, lines) = self.snap_move(&base, &selection, delta);
                    delta = d;
                    self.snaps = lines;
                }
                let mut d = base;
                d.translate(&selection, delta);
                self.doc = d;
            }
            Drag::Rotate {
                before,
                center,
                start,
            } => {
                let d = w - *center;
                let mut angle = d.y.atan2(d.x) - *start;
                angle = if shift {
                    (angle / ROTATE_STEP).round() * ROTATE_STEP
                } else {
                    angle.to_degrees().round().to_radians()
                };
                let mut doc = before.clone();
                doc.rotate(&selection, *center, angle);
                self.doc = doc;
            }
            Drag::Laser => {
                if let Some(line) = self.laser.last_mut()
                    && line.last().is_none_or(|l| l.distance(w) * zoom > 1.5)
                {
                    line.push(w);
                }
                self.laser_at = self.now;
            }
            Drag::Resize {
                before,
                handle,
                from,
                rot,
            } => {
                let c = from.center();
                let local = c + (w - c).rotated(-*rot);
                let mut to = handle.drag(from, local);
                if keep_aspect && from.width() > 0.0 && from.height() > 0.0 {
                    // Keep the aspect ratio: scale both sides by the larger change.
                    let k = (to.width() / from.width()).max(to.height() / from.height());
                    let anchor = handle_opposite(*handle).at(from);
                    let size = from.size() * k;
                    let dir = Vec2::new(
                        if handle.fx < 0.5 { -1.0 } else { 1.0 },
                        if handle.fy < 0.5 { -1.0 } else { 1.0 },
                    );
                    to = Rect::from_points(
                        anchor,
                        anchor + Vec2::new(size.x * dir.x, size.y * dir.y),
                    );
                }
                let mut d = before.clone();
                if *rot != 0.0
                    && let [id] = selection.as_slice()
                {
                    // A turned shape resizes in its own frame; its centre moves on the page.
                    let nc = c + (to.center() - c).rotated(*rot);
                    d.set_box(
                        id,
                        Rect::from_min_size(nc - to.size() / 2.0, to.size()),
                        None,
                    );
                } else {
                    d.resize(&selection, *from, to);
                }
                self.doc = d;
            }
            Drag::Marquee { start, now, base } => {
                *now = w;
                let area = Rect::from_points(*start, w);
                let mut sel = base.clone();
                let inside: Vec<String> = self
                    .doc
                    .ids_in_rect(&area)
                    .into_iter()
                    .filter(|id| self.doc.get(id).is_some_and(|s| !s.locked))
                    .collect();
                for id in self.doc.with_groups(&inside) {
                    if !sel.contains(&id) {
                        sel.push(id);
                    }
                }
                self.selection = sel;
            }
            Drag::Create { id, start, .. } => {
                let mut end = w;
                if shift {
                    let d = w - *start;
                    let side = d.x.abs().max(d.y.abs());
                    end = *start + Vec2::new(side.copysign(d.x), side.copysign(d.y));
                }
                if let Some(s) = self.doc.get_mut(id) {
                    match &mut s.kind {
                        Kind::Geo { rect, .. }
                        | Kind::Note { rect, .. }
                        | Kind::Frame { rect, .. } => *rect = Rect::from_points(*start, end),
                        Kind::Line { points } => {
                            if let Some(last) = points.last_mut() {
                                *last = end;
                            }
                        }
                        _ => {}
                    }
                }
            }
            Drag::ArrowEnd { id, which, .. } => {
                let mut exclude = vec![id.clone()];
                if let Some(Kind::Arrow { start, end, .. }) = self.doc.get(id).map(|s| &s.kind) {
                    let other = if *which == Which::End { start } else { end };
                    exclude.extend(other.bind.clone());
                }
                let target = self.doc.bind_target(w, &exclude);
                if let Some(Kind::Arrow { start, end, .. }) =
                    self.doc.get_mut(id).map(|s| &mut s.kind)
                {
                    let e = if *which == Which::End { end } else { start };
                    e.point = w;
                    e.bind = None;
                }
                self.bind_hint = target;
            }
            Drag::Pen { id, .. } => {
                if let Some(Kind::Pen { points } | Kind::Highlight { points }) =
                    self.doc.get_mut(id).map(|s| &mut s.kind)
                    && points.last().is_none_or(|l| l.distance(w) * zoom > 1.5)
                    && points.len() < board_core::model::MAX_POINTS
                {
                    points.push(w);
                }
            }
            Drag::Erase { .. } => {
                if let Some(id) = self.pick(w) {
                    let ids = self.grouped(id);
                    if let Drag::Erase { hits } = &mut self.drag {
                        for id in ids {
                            if !hits.contains(&id) {
                                hits.push(id);
                            }
                        }
                    }
                }
            }
            Drag::None | Drag::Pan => {}
        }
    }

    fn drag_end(&mut self, ui: &egui::Ui) {
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        let zoom = self.camera.zoom;
        match drag {
            Drag::Move { before, .. } => {
                self.snaps.clear();
                let moved: Vec<String> = self.selection.clone();
                self.doc.reparent(&moved);
                self.commit(before);
            }
            Drag::Resize { before, .. } | Drag::Rotate { before, .. } => self.commit(before),
            Drag::Laser | Drag::Crop { .. } | Drag::CropPan { .. } => {}
            Drag::Create { before, id, .. } => {
                let tiny = self.doc.get(&id).is_some_and(|s| {
                    let b = self.doc.bounds(s);
                    b.width().max(b.height()) * zoom < 4.0
                });
                if tiny {
                    // Too small to be meant: treat it as a click instead.
                    let start = self.doc.get(&id).map(|s| self.doc.bounds(s).center());
                    self.doc = before;
                    if let Some(w) = start {
                        self.click(ui, w, false);
                    }
                    return;
                }
                let note = matches!(self.doc.get(&id).map(|s| &s.kind), Some(Kind::Note { .. }));
                if self.doc.get(&id).is_some_and(Shape::is_frame) {
                    self.doc.adopt(&id);
                } else {
                    self.doc.reparent(std::slice::from_ref(&id));
                }
                self.after_create();
                if note {
                    self.start_text(id, before);
                } else {
                    self.selection = vec![id];
                    self.commit(before);
                }
            }
            Drag::ArrowEnd { before, id, which } => {
                let bind = self.bind_hint.take();
                if let Some(Kind::Arrow { start, end, .. }) =
                    self.doc.get_mut(&id).map(|s| &mut s.kind)
                {
                    let e = if which == Which::End { end } else { start };
                    e.bind = bind;
                }
                let short = self
                    .doc
                    .get(&id)
                    .and_then(|s| self.doc.arrow_points(s))
                    .is_some_and(|(a, b)| a.distance(b) * zoom < 6.0);
                if short && before.get(&id).is_none() {
                    self.doc = before;
                    return;
                }
                if self.tool == Tool::Arrow {
                    self.after_create();
                    self.selection = vec![id];
                }
                self.commit(before);
            }
            Drag::Pen { before, id } => {
                self.doc.reparent(&[id]);
                self.commit(before);
            }
            Drag::Erase { hits } => {
                if !hits.is_empty() {
                    let before = self.doc.clone();
                    self.doc.delete(&hits);
                    self.selection.retain(|s| !hits.contains(s));
                    self.commit(before);
                }
            }
            Drag::Marquee { .. } | Drag::None | Drag::Pan => {}
        }
    }

    // ---------------------------------------------------------------- painting

    fn paint(&self, ui: &egui::Ui, look: &Look) {
        let painter = ui.painter_at(self.view);
        let [r, g, b] = look.theme.paper();
        painter.rect_filled(self.view, 0.0, Color32::from_rgb(r, g, b));
        self.paint_grid(&painter, look);

        // Shapes in a frame are painted with it, clipped to it.
        let top: Vec<&Shape> = self
            .doc
            .shapes
            .iter()
            .filter(|s| s.frame.as_deref().is_none_or(|f| self.doc.get(f).is_none()))
            .collect();
        self.paint_layer(&painter, &top, look);

        // Selection.
        let accent = look.accent;
        let mut groups: Vec<&str> = Vec::new();
        for id in &self.selection {
            if let Some(s) = self.doc.get(id) {
                if let Some(g) = s.group.as_deref()
                    && !groups.contains(&g)
                {
                    groups.push(g);
                }
                if let Some((a, b)) = self.doc.arrow_points(s) {
                    if self.selection.len() == 1 {
                        for p in [a, b] {
                            painter.circle(
                                self.to_screen(p),
                                5.0,
                                Color32::WHITE,
                                Stroke::new(1.5, accent),
                            );
                        }
                    }
                    continue;
                }
                let stroke = Stroke::new(1.0, accent.gamma_multiply(0.6));
                match s.corners() {
                    Some(c) if s.rotation != 0.0 => {
                        let pts: Vec<Pos2> = c.iter().map(|p| self.to_screen(*p)).collect();
                        painter.add(egui::Shape::closed_line(pts, stroke));
                    }
                    _ => {
                        let r = self.screen_rect(&self.doc.bounds(s)).expand(3.0);
                        painter.rect_stroke(r, 2.0, stroke, StrokeKind::Middle);
                    }
                }
            }
        }
        // A group shows as a dashed box around its members.
        for g in groups {
            let ids: Vec<String> = self
                .doc
                .shapes
                .iter()
                .filter(|s| s.group.as_deref() == Some(g))
                .map(|s| s.id.clone())
                .collect();
            if let Some(b) = self.doc.bounds_of(&ids) {
                let r = self.screen_rect(&b).expand(7.0);
                let pts = vec![
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                    r.left_top(),
                ];
                painter.extend(egui::Shape::dashed_line(
                    &pts,
                    Stroke::new(1.0, accent),
                    6.0,
                    4.0,
                ));
            }
        }
        // While cropping, the rest of the picture shows faintly round the trim.
        if let Some((id, rect, full, rot)) = self.crop_state()
            && let Some(Asset::Ready(tex)) = self.doc.get(&id).and_then(|s| match &s.kind {
                Kind::Image { asset, .. } => self.assets.get(asset),
                _ => None,
            })
        {
            let c = rect.center();
            let corner = |p: Vec2| self.to_screen(c + (p - c).rotated(rot));
            let mut mesh = egui::Mesh::with_texture(tex.id());
            let tint = Color32::WHITE.gamma_multiply(0.35);
            let flip = self
                .doc
                .get(&id)
                .map_or((false, false), |s| (s.flip_x, s.flip_y));
            let (u0, u1) = if flip.0 { (1.0, 0.0) } else { (0.0, 1.0) };
            let (v0, v1) = if flip.1 { (1.0, 0.0) } else { (0.0, 1.0) };
            for (p, uv) in [
                (full.min, egui::pos2(u0, v0)),
                (Vec2::new(full.max.x, full.min.y), egui::pos2(u1, v0)),
                (full.max, egui::pos2(u1, v1)),
                (Vec2::new(full.min.x, full.max.y), egui::pos2(u0, v1)),
            ] {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: corner(p),
                    uv,
                    color: tint,
                });
            }
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            painter.add(mesh);
            let outline: Vec<Pos2> = [
                full.min,
                Vec2::new(full.max.x, full.min.y),
                full.max,
                Vec2::new(full.min.x, full.max.y),
            ]
            .into_iter()
            .map(corner)
            .collect();
            painter.add(egui::Shape::dashed_line(
                &[outline.clone(), vec![outline[0]]].concat(),
                Stroke::new(1.0, accent),
                4.0,
                3.0,
            ));
            // The trimmed picture again on top of its faint whole.
            if let Some(s) = self.doc.get(&id) {
                self.paint_shape(&painter, s, look.theme, false, false, 1.0);
            }
        }
        if let Some((b, rot)) = self.handle_frame() {
            let corners: Vec<Pos2> = [
                b.min,
                Vec2::new(b.max.x, b.min.y),
                b.max,
                Vec2::new(b.min.x, b.max.y),
            ]
            .into_iter()
            .map(|p| self.to_screen(Self::frame_point(&b, rot, p)))
            .collect();
            if rot == 0.0 {
                let r = self.screen_rect(&b).expand(3.0);
                painter.rect_stroke(r, 0.0, Stroke::new(1.5, accent), StrokeKind::Middle);
            } else {
                painter.add(egui::Shape::closed_line(corners, Stroke::new(1.5, accent)));
            }
            let cropping = self.cropping.is_some();
            for h in Handle::ALL {
                let c = self.to_screen(Self::frame_point(&b, rot, h.at(&b)));
                if cropping {
                    // Crop handles are thick corner and edge bars, as in the reference.
                    let size = if h.fx == 0.5 || h.fy == 0.5 {
                        egui::vec2(10.0, 10.0)
                    } else {
                        egui::vec2(12.0, 12.0)
                    };
                    painter.rect_filled(egui::Rect::from_center_size(c, size), 1.0, accent);
                    continue;
                }
                let hr = egui::Rect::from_center_size(c, egui::vec2(8.0, 8.0));
                painter.rect(
                    hr,
                    1.5,
                    Color32::WHITE,
                    Stroke::new(1.5, accent),
                    StrokeKind::Middle,
                );
            }
            if let Some(h) = self.rotate_handle() {
                let top =
                    self.to_screen(Self::frame_point(&b, rot, Vec2::new(b.center().x, b.min.y)));
                painter.line_segment([top, h], Stroke::new(1.0, accent));
                painter.circle(h, 5.0, Color32::WHITE, Stroke::new(1.5, accent));
            }
        }
        // Snap lines with a cross at each end.
        let snap = Color32::from_rgb(0xe6, 0x4b, 0x4b);
        for (a, b) in &self.snaps {
            let (a, b) = (self.to_screen(*a), self.to_screen(*b));
            painter.line_segment([a, b], Stroke::new(1.0, snap));
            for p in [a, b] {
                let k = 2.5;
                painter.line_segment(
                    [p + egui::vec2(-k, -k), p + egui::vec2(k, k)],
                    Stroke::new(1.0, snap),
                );
                painter.line_segment(
                    [p + egui::vec2(-k, k), p + egui::vec2(k, -k)],
                    Stroke::new(1.0, snap),
                );
            }
        }
        if let Some(id) = &self.bind_hint
            && let Some(poly) = self.doc.get(id).and_then(Shape::outline)
        {
            let mut pts: Vec<Pos2> = poly.iter().map(|p| self.to_screen(*p)).collect();
            if let Some(f) = pts.first().copied() {
                pts.push(f);
            }
            painter.add(egui::Shape::line(
                pts,
                Stroke::new(3.0, accent.gamma_multiply(0.7)),
            ));
        }
        if let Drag::Marquee { start, now, .. } = &self.drag {
            let r = egui::Rect::from_two_pos(self.to_screen(*start), self.to_screen(*now));
            painter.rect(
                r,
                0.0,
                accent.gamma_multiply(0.08),
                Stroke::new(1.0, accent),
                StrokeKind::Middle,
            );
        }
        self.paint_laser(ui, &painter);
        if self.doc.shapes.is_empty() && self.editing.is_none() {
            let ink = Color::Grey.rgb(look.theme);
            painter.text(
                self.view.center(),
                egui::Align2::CENTER_CENTER,
                look.empty_hint,
                FontId::new(18.0, FontFamily::Name(HAND.into())),
                Color32::from_rgb(ink[0], ink[1], ink[2]),
            );
        }
    }

    /// One layer of shapes: highlighter strokes under the rest, the rest (frames with their
    /// children), the highlighter strokes faintly again on top.
    fn paint_layer(&self, painter: &egui::Painter, shapes: &[&Shape], look: &Look) {
        let erasing: &[String] = match &self.drag {
            Drag::Erase { hits } => hits,
            _ => &[],
        };
        let editing = self.editing.as_ref().map(|t| t.id.as_str());
        let highlight = |s: &Shape| matches!(s.kind, Kind::Highlight { .. });
        let draw = |s: &Shape, k: f32| {
            let faded = erasing.contains(&s.id);
            self.paint_shape(
                painter,
                s,
                look.theme,
                faded,
                editing == Some(s.id.as_str()),
                k,
            );
        };
        for s in shapes.iter().filter(|s| highlight(s)) {
            draw(s, board_core::svg::HIGHLIGHT_UNDER);
        }
        for s in shapes.iter().filter(|s| !highlight(s)) {
            draw(s, 1.0);
            if s.is_frame() {
                let kids: Vec<&Shape> = self
                    .doc
                    .shapes
                    .iter()
                    .filter(|c| c.frame.as_deref() == Some(s.id.as_str()))
                    .collect();
                if !kids.is_empty() {
                    let clip = self.screen_rect(&self.doc.bounds(s));
                    let inner = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
                    self.paint_layer(&inner, &kids, look);
                }
            }
        }
        for s in shapes.iter().filter(|s| highlight(s)) {
            draw(s, board_core::svg::HIGHLIGHT_OVER);
        }
    }

    fn paint_laser(&self, ui: &egui::Ui, painter: &egui::Painter) {
        if self.laser.is_empty() {
            return;
        }
        let age = self.now - self.laser_at;
        let fade = if matches!(self.drag, Drag::Laser) || age < LASER_HOLD {
            1.0
        } else {
            let t = ((age - LASER_HOLD) / LASER_FADE).clamp(0.0, 1.0);
            1.0 - t * t
        };
        if fade <= 0.0 {
            return;
        }
        let red = Color32::from_rgb(255, 0, 0).gamma_multiply(0.7 * fade as f32);
        for line in &self.laser {
            let pts: Vec<Pos2> = line.iter().map(|p| self.to_screen(*p)).collect();
            if pts.len() == 1 {
                painter.circle_filled(pts[0], 2.5, red);
            } else {
                painter.add(egui::Shape::line(pts, Stroke::new(4.0, red)));
            }
        }
        ui.ctx().request_repaint();
    }

    fn paint_grid(&self, painter: &egui::Painter, look: &Look) {
        let step = GRID * self.camera.zoom;
        if step < 10.0 {
            return;
        }
        let dot = match look.theme {
            Theme::Light => Color32::from_rgba_unmultiplied(0, 0, 0, 34),
            Theme::Dark => Color32::from_rgba_unmultiplied(255, 255, 255, 26),
        };
        let start = self.to_world(self.view.min);
        let first = Vec2::new(
            (start.x / GRID).floor() * GRID,
            (start.y / GRID).floor() * GRID,
        );
        let mut shapes = Vec::new();
        let mut y = first.y;
        let end = self.to_world(self.view.max);
        while y <= end.y {
            let mut x = first.x;
            while x <= end.x {
                shapes.push(egui::Shape::circle_filled(
                    self.to_screen(Vec2::new(x, y)),
                    1.0,
                    dot,
                ));
                x += GRID;
            }
            y += GRID;
        }
        painter.extend(shapes);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_shape(
        &self,
        painter: &egui::Painter,
        s: &Shape,
        theme: Theme,
        faded: bool,
        hide_text: bool,
        k: f32,
    ) {
        let z = self.camera.zoom;
        let alpha = if faded { 0.25 } else { 1.0 } * s.style.alpha() * k;
        let c32 = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b).gamma_multiply(alpha);
        let color = c32(s.style.color.rgb(theme));
        let hand = |px: f32| FontId::new((px * z).clamp(1.0, 200.0), FontFamily::Name(HAND.into()));
        let rot = s.rotation;
        // A galley whose top-left is at the local point `at` of the shape, turned with it.
        let text_at = |at: Vec2, galley: std::sync::Arc<egui::Galley>, color: Color32| {
            let pos = self.to_screen(s.to_page(at));
            painter.add(egui::epaint::TextShape::new(pos, galley, color).with_angle(rot));
        };
        for prim in render::shape_prims(&self.doc, s, theme) {
            self.paint_prim(painter, &prim, alpha, k == 1.0);
        }
        match &s.kind {
            Kind::Geo { rect, label, .. } => {
                if !label.is_empty() && !hide_text {
                    let g = painter.layout(
                        label.clone(),
                        hand(s.style.size.label_px()),
                        color,
                        (rect.width() * z - 2.0 * LABEL_PADDING * z).max(8.0),
                    );
                    let size = Vec2::new(g.size().x, g.size().y) / z;
                    text_at(rect.center() - size / 2.0, g, color);
                }
            }
            Kind::Note { rect, text } => {
                let paper = c32(s.style.color.note_fill(theme));
                if rot == 0.0 {
                    let sr = self.screen_rect(rect);
                    // A paper note lifted off the canvas: two soft shadows under it.
                    for (dy, blur, a) in [(1.0, 2.0, 30.0), (4.0, 10.0, 22.0)] {
                        painter.add(
                            egui::epaint::RectShape::filled(
                                sr.translate(egui::vec2(0.0, dy * z)),
                                6.0 * z,
                                Color32::from_rgba_unmultiplied(15, 23, 31, (a * alpha) as u8),
                            )
                            .with_blur_width(blur * z),
                        );
                    }
                    painter.rect_filled(sr, 6.0 * z, paper);
                } else if let Some(c) = s.corners() {
                    let pts: Vec<Pos2> = c.iter().map(|p| self.to_screen(*p)).collect();
                    painter.add(egui::Shape::convex_polygon(pts, paper, Stroke::NONE));
                }
                if !text.is_empty() && !hide_text {
                    let ink = c32(s.style.color.note_text(theme));
                    let pad = NOTE_PADDING * z;
                    let mut job = egui::text::LayoutJob::simple(
                        text.clone(),
                        hand(s.style.size.label_px()),
                        ink,
                        (rect.width() * z - 2.0 * pad).max(8.0),
                    );
                    job.halign = egui::Align::Center;
                    let g = painter.layout_job(job);
                    let h = g.size().y / z;
                    let at = Vec2::new(rect.center().x, rect.center().y - h / 2.0);
                    if rot == 0.0 {
                        painter.with_clip_rect(self.screen_rect(rect)).galley(
                            self.to_screen(at),
                            g,
                            ink,
                        );
                    } else {
                        text_at(at, g, ink);
                    }
                }
            }
            Kind::Text { rect, text } => {
                if !hide_text {
                    let g =
                        painter.layout_no_wrap(text.clone(), hand(s.style.size.font_px()), color);
                    text_at(rect.min, g, color);
                }
            }
            Kind::Arrow { label, .. } => {
                if !label.is_empty()
                    && !hide_text
                    && let Some((a, b)) = self.doc.arrow_points(s)
                {
                    let g = painter.layout(
                        label.clone(),
                        hand(s.style.size.arrow_label_px()),
                        color,
                        240.0 * z,
                    );
                    let mid = self.to_screen((a + b) / 2.0);
                    let box_ =
                        egui::Rect::from_center_size(mid, g.size() + egui::vec2(8.5, 4.0) * z);
                    let [pr, pg, pb] = theme.paper();
                    painter.rect_filled(box_, 3.0 * z, Color32::from_rgb(pr, pg, pb));
                    painter.galley(mid - g.size() / 2.0, g, color);
                }
            }
            Kind::Frame { name, .. } => {
                let [fill, stroke, _, text] = board_core::style::frame_tones(theme);
                if let Some(c) = s.corners() {
                    let pts: Vec<Pos2> = c.iter().map(|p| self.to_screen(*p)).collect();
                    painter.add(egui::Shape::convex_polygon(
                        pts,
                        c32(fill),
                        Stroke::new(1.0, c32(stroke)),
                    ));
                }
                if !hide_text && let Some(h) = self.heading_rect(s) {
                    let label = if name.is_empty() {
                        "Frame"
                    } else {
                        name.as_str()
                    };
                    painter.with_clip_rect(h.expand(1.0)).text(
                        egui::pos2(h.min.x, h.center().y),
                        egui::Align2::LEFT_CENTER,
                        label,
                        FontId::proportional(HEADING_FONT * self.heading_scale()),
                        c32(text),
                    );
                }
            }
            Kind::Image { asset, crop, .. } => {
                self.paint_image(painter, s, asset, crop.unwrap_or(Crop::FULL), alpha)
            }
            Kind::Line { .. } | Kind::Pen { .. } | Kind::Highlight { .. } => {}
        }
    }

    fn paint_image(&self, painter: &egui::Painter, s: &Shape, asset: &str, crop: Crop, alpha: f32) {
        let Some(c) = s.corners() else { return };
        let pts: Vec<Pos2> = c.iter().map(|p| self.to_screen(*p)).collect();
        match self.assets.get(asset) {
            Some(Asset::Ready(tex)) => {
                let tint = Color32::WHITE.gamma_multiply(alpha);
                let (u0, u1) = if s.flip_x {
                    (crop.x1, crop.x0)
                } else {
                    (crop.x0, crop.x1)
                };
                let (v0, v1) = if s.flip_y {
                    (crop.y1, crop.y0)
                } else {
                    (crop.y0, crop.y1)
                };
                let uv = [
                    egui::pos2(u0, v0),
                    egui::pos2(u1, v0),
                    egui::pos2(u1, v1),
                    egui::pos2(u0, v1),
                ];
                let mut mesh = egui::Mesh::with_texture(tex.id());
                for (p, uv) in pts.iter().zip(uv) {
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos: *p,
                        uv,
                        color: tint,
                    });
                }
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
                painter.add(egui::Shape::mesh(mesh));
            }
            state => {
                if state.is_none() {
                    self.missing.borrow_mut().push(asset.to_owned());
                }
                let grey = Color32::from_gray(128).gamma_multiply(0.15 * alpha);
                painter.add(egui::Shape::convex_polygon(
                    pts.clone(),
                    grey,
                    Stroke::new(1.0, Color32::from_gray(128).gamma_multiply(0.5 * alpha)),
                ));
                let mid = pts.iter().fold(egui::Vec2::ZERO, |a, p| a + p.to_vec2()) / 4.0;
                let label = if matches!(state, Some(Asset::Failed)) {
                    "×"
                } else {
                    "…"
                };
                painter.text(
                    mid.to_pos2(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(16.0),
                    Color32::from_gray(128),
                );
            }
        }
    }

    fn paint_prim(&self, painter: &egui::Painter, prim: &Prim, alpha: f32, smooth_edges: bool) {
        let z = self.camera.zoom;
        let c32 = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b).gamma_multiply(alpha);
        match prim {
            Prim::Ribbon { sides, color } => {
                let c = c32(*color);
                let mut mesh = egui::Mesh::default();
                let (l, r) = (&sides.left, &sides.right);
                let n = l.len().max(r.len());
                if n >= 2 && !l.is_empty() && !r.is_empty() {
                    for i in 0..n {
                        let li = i * (l.len() - 1) / (n - 1);
                        let ri = i * (r.len() - 1) / (n - 1);
                        mesh.colored_vertex(self.to_screen(l[li]), c);
                        mesh.colored_vertex(self.to_screen(r[ri]), c);
                    }
                    for i in 0..(n - 1) as u32 {
                        let a = 2 * i;
                        mesh.add_triangle(a, a + 1, a + 2);
                        mesh.add_triangle(a + 1, a + 3, a + 2);
                    }
                }
                // Each cap is a fan about its centre, closed onto the sides' ends so no
                // wedge is left open where the arc does not quite meet them.
                let start: Vec<Vec2> = r
                    .first()
                    .into_iter()
                    .chain(&sides.start_cap)
                    .chain(l.first())
                    .copied()
                    .collect();
                let end: Vec<Vec2> = l
                    .last()
                    .into_iter()
                    .chain(&sides.end_cap)
                    .chain(r.last())
                    .copied()
                    .collect();
                for (cap, center) in [(start, sides.start_center), (end, sides.end_center)] {
                    if cap.len() < 2 {
                        continue;
                    }
                    let base = mesh.vertices.len() as u32;
                    mesh.colored_vertex(self.to_screen(center), c);
                    for p in &cap {
                        mesh.colored_vertex(self.to_screen(*p), c);
                    }
                    for i in 0..(cap.len() - 1) as u32 {
                        mesh.add_triangle(base, base + 1 + i, base + 2 + i);
                    }
                }
                painter.add(egui::Shape::mesh(mesh));
                // A hairline along each side and cap smooths the mesh's hard edges. They are
                // drawn apart: joined, the sharp turn where a cap meets a side would make egui
                // draw a long miter spike.
                if smooth_edges && alpha >= 0.999 {
                    for part in [&sides.left, &sides.right, &sides.start_cap, &sides.end_cap] {
                        let pts: Vec<Pos2> = part.iter().map(|p| self.to_screen(*p)).collect();
                        if pts.len() > 1 {
                            painter.add(egui::Shape::line(pts, Stroke::new(0.75, c)));
                        }
                    }
                }
            }
            Prim::Fill { poly, color } => {
                if poly.len() < 3 {
                    return;
                }
                let fill = c32(*color);
                let mut mesh = egui::Mesh::default();
                for p in poly {
                    mesh.colored_vertex(self.to_screen(*p), fill);
                }
                for [a, b, c] in board_core::geom::triangulate(poly) {
                    mesh.add_triangle(a as u32, b as u32, c as u32);
                }
                painter.add(egui::Shape::mesh(mesh));
            }
            Prim::Stroke {
                pts,
                closed,
                width,
                color,
                dash,
                ..
            } => {
                let mut sp: Vec<Pos2> = pts.iter().map(|p| self.to_screen(*p)).collect();
                if *closed && let Some(f) = sp.first().copied() {
                    sp.push(f);
                }
                let w = (width * z).max(0.75);
                let color = c32(*color);
                if sp.len() == 1 {
                    painter.circle_filled(sp[0], w / 2.0, color);
                    return;
                }
                let stroke = Stroke::new(w, color);
                match dash.as_slice() {
                    [d, g] if *d < width * 0.2 => {
                        painter.extend(egui::Shape::dotted_line(&sp, color, (d + g) * z, w / 2.0));
                    }
                    [d, g] => {
                        painter.extend(egui::Shape::dashed_line(&sp, stroke, d * z, g * z));
                    }
                    _ => {
                        painter.add(egui::Shape::line(sp, stroke));
                        // Round the ends, as the reference's strokes have round caps.
                        if let (Some(a), Some(b)) = (pts.first(), pts.last())
                            && !*closed
                        {
                            painter.circle_filled(self.to_screen(*a), w / 2.0, color);
                            painter.circle_filled(self.to_screen(*b), w / 2.0, color);
                        }
                    }
                }
            }
            Prim::Segments { segs, width, color } => {
                let stroke = Stroke::new((width * z).max(0.5), c32(*color));
                for (a, b) in segs {
                    painter.line_segment([self.to_screen(*a), self.to_screen(*b)], stroke);
                }
            }
        }
    }

    // ------------------------------------------------------------- text editing

    fn text_overlay(&mut self, ui: &mut egui::Ui, look: &Look) {
        let Some(id) = self.editing.as_ref().map(|t| t.id.clone()) else {
            return;
        };
        let Some(shape) = self.doc.get(&id).cloned() else {
            self.editing = None;
            return;
        };
        let z = self.camera.zoom;
        let px = match shape.kind {
            Kind::Text { .. } => shape.style.size.font_px(),
            Kind::Arrow { .. } => shape.style.size.arrow_label_px(),
            _ => shape.style.size.label_px(),
        };
        let font = FontId::new((px * z).clamp(1.0, 200.0), FontFamily::Name(HAND.into()));
        let [r, g, b] = match shape.kind {
            Kind::Note { .. } => shape.style.color.note_text(look.theme),
            _ => shape.style.color.rgb(look.theme),
        };
        let color = Color32::from_rgb(r, g, b);
        // Where the editor sits and how wide it may grow, by kind.
        let (pos, width, align) = match &shape.kind {
            Kind::Text { rect, .. } => (
                self.to_screen(rect.min),
                (self.view.max.x - self.to_screen(rect.min).x).max(120.0),
                egui::Align2::LEFT_TOP,
            ),
            Kind::Note { rect, .. } => {
                let sr = self.screen_rect(rect);
                let w = (sr.width() - 2.0 * NOTE_PADDING * z).max(40.0);
                (
                    egui::pos2(
                        sr.center().x - w / 2.0,
                        sr.center().y - font.size * LINE_HEIGHT / 2.0,
                    ),
                    w,
                    egui::Align2::CENTER_TOP,
                )
            }
            Kind::Geo { rect, .. } => {
                let sr = self.screen_rect(rect);
                let w = (sr.width() - 2.0 * LABEL_PADDING * z).max(60.0);
                (
                    egui::pos2(
                        sr.center().x - w / 2.0,
                        sr.center().y - font.size * LINE_HEIGHT / 2.0,
                    ),
                    w,
                    egui::Align2::CENTER_TOP,
                )
            }
            Kind::Arrow { .. } => {
                let (a, b) = self.doc.arrow_points(&shape).unwrap_or_default();
                let mid = self.to_screen((a + b) / 2.0);
                let w = 240.0 * z;
                (
                    egui::pos2(mid.x - w / 2.0, mid.y - font.size * LINE_HEIGHT / 2.0),
                    w,
                    egui::Align2::CENTER_TOP,
                )
            }
            _ => return,
        };
        let pivot = shape.rect().map(|r| self.to_screen(r.center()));
        let view = self.view;
        let Some(editing) = self.editing.as_mut() else {
            return;
        };
        let mut done = false;
        let turn = match shape.kind {
            Kind::Arrow { .. } => 0.0,
            _ => shape.rotation,
        };
        let shown = egui::Area::new(egui::Id::unique(("text-edit", &id)))
            .fixed_pos(pos)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                let edit = egui::TextEdit::multiline(&mut editing.buffer)
                    .font(font.clone())
                    .text_color(color)
                    .frame(egui::Frame::NONE)
                    .background_color(Color32::TRANSPARENT)
                    .desired_width(width)
                    .desired_rows(1)
                    .align(align)
                    .lock_focus(true);
                let res = ui.add(edit);
                if editing.focus {
                    res.request_focus();
                    editing.focus = false;
                } else if res.lost_focus() {
                    done = true;
                }
                if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
                    done = true;
                }
            });
        // A turned shape's text is edited turned: what the editor painted is turned after it,
        // about the shape's centre. (Clicks inside it still land as if it were upright.)
        if turn != 0.0
            && let Some(pivot) = pivot
        {
            let layer = shown.response.layer_id;
            ui.ctx().graphics_mut(|g| {
                let list = g.entry(layer);
                for i in 0..list.next_idx().0 {
                    list.mutate_shape(egui::layers::ShapeIdx(i), |c| {
                        c.clip_rect = view;
                        turn_shape(&mut c.shape, pivot, turn);
                    });
                }
            });
        }
        // Free text grows with what is typed, so the selection box and hit area follow it.
        if let Some(Kind::Text { rect, .. }) = self.doc.get(&id).map(|s| s.kind.clone()) {
            let m = Self::measure(ui, &editing.buffer, shape.style.size);
            if let Some(Kind::Text { rect: r, .. }) = self.doc.get_mut(&id).map(|s| &mut s.kind) {
                *r = Rect::from_min_size(rect.min, m);
            }
        }
        if done {
            self.finish_text();
        }
    }
}

/// Turns a painted shape by `angle` about `pivot`, on screen.
fn turn_shape(shape: &mut egui::Shape, pivot: Pos2, angle: f32) {
    let rot = egui::emath::Rot2::from_angle(angle);
    let turn = |p: Pos2| pivot + rot * (p - pivot);
    match shape {
        egui::Shape::Vec(v) => v.iter_mut().for_each(|s| turn_shape(s, pivot, angle)),
        egui::Shape::Text(t) => {
            t.pos = turn(t.pos);
            t.angle += angle;
        }
        egui::Shape::LineSegment { points, .. } => points.iter_mut().for_each(|p| *p = turn(*p)),
        egui::Shape::Path(p) => p.points.iter_mut().for_each(|q| *q = turn(*q)),
        egui::Shape::Circle(c) => c.center = turn(c.center),
        egui::Shape::Mesh(m) => {
            if let Some(m) = std::sync::Arc::get_mut(m) {
                m.vertices.iter_mut().for_each(|v| v.pos = turn(v.pos));
            }
        }
        egui::Shape::Rect(r) => {
            let c = [
                r.rect.left_top(),
                r.rect.right_top(),
                r.rect.right_bottom(),
                r.rect.left_bottom(),
            ];
            let pts: Vec<Pos2> = c.into_iter().map(turn).collect();
            *shape = egui::Shape::Path(egui::epaint::PathShape::convex_polygon(
                pts,
                r.fill,
                egui::epaint::PathStroke::new(r.stroke.width, r.stroke.color),
            ));
        }
        _ => {}
    }
}

fn handle_opposite(h: Handle) -> Handle {
    Handle {
        fx: 1.0 - h.fx,
        fy: 1.0 - h.fy,
    }
}

/// The style panel's choices, in display order.
pub const SIZES: [Size; 4] = Size::ALL;
pub const FILLS: [Fill; 5] = Fill::ALL;
pub const DASHES: [Dash; 4] = Dash::ALL;
pub const COLORS: [Color; 13] = Color::ALL;
