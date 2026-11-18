//! The canvas: camera, tools, pointer and keyboard handling, and painting the document.
//!
//! Every edit goes through board-core. A drag recomputes its result from the document as it was
//! when the drag began (`before`) on every frame, so rounding never accumulates and the finished
//! drag is one undo step.

use board_core::arrange::Align;
use board_core::render::{self, Prim};
use board_core::svg::{LABEL_PADDING, LINE_HEIGHT, NOTE_PADDING};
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
}

impl Tool {
    pub fn creates(self) -> bool {
        !matches!(self, Tool::Select | Tool::Hand | Tool::Eraser)
    }
    /// Tools that tool lock keeps after a shape is made (not freehand ones, which stay anyway).
    pub fn lockable(self) -> bool {
        matches!(
            self,
            Tool::Geo(_) | Tool::Line | Tool::Arrow | Tool::Text | Tool::Note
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
    Move {
        before: Document,
        start: Vec2,
    },
    Resize {
        before: Document,
        handle: Handle,
        from: Rect,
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
        }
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
        self.selection = self.doc.shapes.iter().map(|s| s.id.clone()).collect();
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
            Some(id) => self.selection = vec![id],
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
        ];
        for (key, tool) in tools {
            if pressed(Modifiers::NONE, key) {
                self.set_tool(tool);
            }
        }
    }

    /// The selection's bounds, when it can be resized with handles.
    fn handle_box(&self) -> Option<Rect> {
        match self.selection.as_slice() {
            [] => None,
            [one] if matches!(self.doc.get(one).map(|s| &s.kind), Some(Kind::Arrow { .. })) => None,
            ids => self.doc.bounds_of(ids),
        }
    }

    fn handle_under(&self, p: Pos2) -> Option<(Handle, Rect)> {
        let b = self.handle_box()?;
        Handle::ALL
            .into_iter()
            .find(|h| self.to_screen(h.at(&b)).distance(p) <= HANDLE_PX)
            .map(|h| (h, b))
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
        let shift = ui.input(|i| i.modifiers.shift);
        let hover = response.hover_pos();

        // Cursor feedback before anything is pressed.
        if let Some(p) = hover
            && matches!(self.drag, Drag::None)
        {
            if self.tool == Tool::Select {
                if let Some((h, _)) = self.handle_under(p) {
                    ui.ctx().set_cursor_icon(h.cursor());
                } else if self.arrow_end_under(p).is_some() {
                    ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                } else if self
                    .doc
                    .hit_test(self.to_world(p), self.tolerance())
                    .is_some()
                {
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
                match self
                    .doc
                    .hit_test(w, self.tolerance())
                    .filter(|s| s.text().is_some())
                    .map(|s| s.id.clone())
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
                self.drag_start(p, shift);
            }
        }
        if response.dragged_by(egui::PointerButton::Primary)
            && let Some(p) = response.interact_pointer_pos()
        {
            self.drag_update(p, shift);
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
                let hit = self.doc.hit_test(w, self.tolerance()).map(|s| s.id.clone());
                match (hit, shift) {
                    (Some(id), true) => {
                        if let Some(i) = self.selection.iter().position(|s| *s == id) {
                            self.selection.remove(i);
                        } else {
                            self.selection.push(id);
                        }
                    }
                    (Some(id), false) => self.selection = vec![id],
                    (None, false) => self.selection.clear(),
                    (None, true) => {}
                }
            }
            Tool::Eraser => {
                if let Some(id) = self.doc.hit_test(w, self.tolerance()).map(|s| s.id.clone()) {
                    let before = self.doc.clone();
                    self.doc.delete(&[id]);
                    self.commit(before);
                }
            }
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
                self.doc
                    .add(self.new_shape_style(), Kind::Pen { points: vec![w] });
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

    fn drag_start(&mut self, p: Pos2, shift: bool) {
        let w = self.to_world(p);
        let before = self.doc.clone();
        self.drag = match self.tool {
            Tool::Select => {
                if let Some((id, which)) = self.arrow_end_under(p) {
                    Drag::ArrowEnd { before, id, which }
                } else if let Some((handle, from)) = self.handle_under(p) {
                    Drag::Resize {
                        before,
                        handle,
                        from,
                    }
                } else if let Some(id) =
                    self.doc.hit_test(w, self.tolerance()).map(|s| s.id.clone())
                {
                    if !self.selection.contains(&id) {
                        if shift {
                            self.selection.push(id);
                        } else {
                            self.selection = vec![id];
                        }
                    }
                    Drag::Move { before, start: w }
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
            Tool::Eraser => Drag::Erase { hits: Vec::new() },
            Tool::Text | Tool::Hand => Drag::None,
        };
    }

    fn drag_update(&mut self, p: Pos2, shift: bool) {
        let w = self.to_world(p);
        let tol = self.tolerance();
        let zoom = self.camera.zoom;
        let selection = self.selection.clone();
        match &mut self.drag {
            Drag::Move { before, start } => {
                let mut d = before.clone();
                d.translate(&selection, w - *start);
                self.doc = d;
            }
            Drag::Resize {
                before,
                handle,
                from,
            } => {
                let mut to = handle.drag(from, w);
                if shift && from.width() > 0.0 && from.height() > 0.0 {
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
                d.resize(&selection, *from, to);
                self.doc = d;
            }
            Drag::Marquee { start, now, base } => {
                *now = w;
                let area = Rect::from_points(*start, w);
                let mut sel = base.clone();
                for id in self.doc.ids_in_rect(&area) {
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
                        Kind::Geo { rect, .. } | Kind::Note { rect, .. } => {
                            *rect = Rect::from_points(*start, end)
                        }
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
                if let Some(Kind::Pen { points }) = self.doc.get_mut(id).map(|s| &mut s.kind)
                    && points.last().is_none_or(|l| l.distance(w) * zoom > 1.5)
                    && points.len() < board_core::model::MAX_POINTS
                {
                    points.push(w);
                }
            }
            Drag::Erase { hits } => {
                if let Some(id) = self.doc.hit_test(w, tol).map(|s| s.id.clone())
                    && !hits.contains(&id)
                {
                    hits.push(id);
                }
            }
            Drag::None | Drag::Pan => {}
        }
    }

    fn drag_end(&mut self, ui: &egui::Ui) {
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        let zoom = self.camera.zoom;
        match drag {
            Drag::Move { before, .. } | Drag::Resize { before, .. } => self.commit(before),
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
            Drag::Pen { before, .. } => self.commit(before),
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

        let erasing: &[String] = match &self.drag {
            Drag::Erase { hits } => hits,
            _ => &[],
        };
        let editing = self.editing.as_ref().map(|t| t.id.as_str());
        for s in &self.doc.shapes {
            let faded = erasing.contains(&s.id);
            self.paint_shape(
                &painter,
                s,
                look.theme,
                faded,
                editing == Some(s.id.as_str()),
            );
        }

        // Selection.
        let accent = look.accent;
        for id in &self.selection {
            if let Some(s) = self.doc.get(id) {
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
                let r = self.screen_rect(&self.doc.bounds(s)).expand(3.0);
                painter.rect_stroke(
                    r,
                    2.0,
                    Stroke::new(1.0, accent.gamma_multiply(0.6)),
                    StrokeKind::Middle,
                );
            }
        }
        if let Some(b) = self.handle_box() {
            let r = self.screen_rect(&b).expand(3.0);
            painter.rect_stroke(r, 0.0, Stroke::new(1.5, accent), StrokeKind::Middle);
            for h in Handle::ALL {
                let c = self.to_screen(h.at(&b));
                let hr = egui::Rect::from_center_size(c, egui::vec2(8.0, 8.0));
                painter.rect(
                    hr,
                    1.5,
                    Color32::WHITE,
                    Stroke::new(1.5, accent),
                    StrokeKind::Middle,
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

    fn paint_shape(
        &self,
        painter: &egui::Painter,
        s: &Shape,
        theme: Theme,
        faded: bool,
        hide_text: bool,
    ) {
        let z = self.camera.zoom;
        let alpha = if faded { 0.25 } else { 1.0 } * s.style.alpha();
        let c32 = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b).gamma_multiply(alpha);
        let color = c32(s.style.color.rgb(theme));
        let hand = |px: f32| FontId::new((px * z).clamp(1.0, 200.0), FontFamily::Name(HAND.into()));
        for prim in render::shape_prims(&self.doc, s, theme) {
            self.paint_prim(painter, &prim, alpha);
        }
        match &s.kind {
            Kind::Geo { rect, label, .. } => {
                if !label.is_empty() && !hide_text {
                    let sr = self.screen_rect(rect);
                    let g = painter.layout(
                        label.clone(),
                        hand(s.style.size.label_px()),
                        color,
                        (sr.width() - 2.0 * LABEL_PADDING * z).max(8.0),
                    );
                    let pos = sr.center() - g.size() / 2.0;
                    painter.galley(pos, g, color);
                }
            }
            Kind::Note { rect, text } => {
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
                painter.rect_filled(sr, 6.0 * z, c32(s.style.color.note_fill(theme)));
                if !text.is_empty() && !hide_text {
                    let ink = c32(s.style.color.note_text(theme));
                    let pad = NOTE_PADDING * z;
                    let mut job = egui::text::LayoutJob::simple(
                        text.clone(),
                        hand(s.style.size.label_px()),
                        ink,
                        (sr.width() - 2.0 * pad).max(8.0),
                    );
                    job.halign = egui::Align::Center;
                    let g = painter.layout_job(job);
                    let pos = egui::pos2(sr.center().x, sr.center().y - g.size().y / 2.0);
                    painter.with_clip_rect(sr).galley(pos, g, ink);
                }
            }
            Kind::Text { rect, text } => {
                if !hide_text {
                    let g =
                        painter.layout_no_wrap(text.clone(), hand(s.style.size.font_px()), color);
                    painter.galley(self.to_screen(rect.min), g, color);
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
            Kind::Line { .. } | Kind::Pen { .. } => {}
        }
    }

    fn paint_prim(&self, painter: &egui::Painter, prim: &Prim, alpha: f32) {
        let z = self.camera.zoom;
        let c32 = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b).gamma_multiply(alpha);
        match prim {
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
        let Some(editing) = self.editing.as_mut() else {
            return;
        };
        let mut done = false;
        egui::Area::new(egui::Id::unique(("text-edit", &id)))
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
