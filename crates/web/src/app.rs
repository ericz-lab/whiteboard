//! The page around the canvas: top bar, tool bar, style panel, board menu, saving.
//!
//! Page rules of ai-space (docs/app-spec.md#app-pages): full-bleed, every string in Chinese and
//! English with a visible 中 / EN switch, a system → light → dark theme button that survives a
//! reload, and the panel's accent colour.

use board_core::{Color, Dash, Fill, Geo, Size, StyleChange, Theme, svg};
use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use egui::{
    Color32, FontData, FontDefinitions, FontFamily, Pos2, RichText, Sense, Stroke, StrokeKind,
    ThemePreference,
};

use crate::api::{Api, Msg, Saved, Summary};
use crate::editor::{COLORS, DASHES, Editor, FILLS, HAND, Look, SIZES, Tool};
use crate::platform;

/// Must match the preload link in web/index.html, query included, or the font downloads twice.
/// Bump `v` when the font file changes: the server caches versioned URLs for a year.
const FONT_PATH: &str = "fonts/wenkai-subset.ttf?v=1";
const SAVE_DELAY: f64 = 0.6;
const RETRY_DELAY: f64 = 3.0;
const LOAD_RETRY: f64 = 5.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Zh,
}

impl Lang {
    fn t(self, en: &'static str, zh: &'static str) -> &'static str {
        match self {
            Lang::En => en,
            Lang::Zh => zh,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ThemePref {
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SaveState {
    Idle,
    Saved,
    Saving,
    Offline,
    Conflict,
}

enum FontState {
    Loading,
    Ready,
    Failed,
}

struct Current {
    id: String,
    name: String,
    revision: i64,
}

/// What to do with the next board the server sends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opening {
    /// Show it (a board was picked, or the edits here were dropped).
    Show,
    /// Keep the edits here and save them over its revision (a conflict resolved as "keep mine").
    KeepMine,
}

pub struct WhiteboardApp {
    api: Api,
    editor: Editor,
    current: Option<Current>,
    boards: Vec<Summary>,
    lang: Lang,
    theme: ThemePref,
    accent: (Color32, Color32),
    save: SaveState,
    edits: u64,
    saved_edits: u64,
    in_flight: bool,
    next_save_at: f64,
    pending_name: Option<String>,
    opening: Opening,
    font: FontState,
    started: f64,
    rename: String,
    confirm_delete: bool,
    booted: bool,
    /// The first load failed: shown instead of the spinner, retried every few seconds.
    load_failed: Option<f64>,
}

fn parse_hex(s: &str) -> Option<Color32> {
    let s = s.trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(s, 16).ok()?;
    Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

/// The panel's accent, `<light>.<dark>` as six hex digits each (ai-space docs/ui-kit.md#accent).
fn accent() -> (Color32, Color32) {
    let parse = |v: &str| {
        let (l, d) = v.split_once('.')?;
        Some((parse_hex(l)?, parse_hex(d)?))
    };
    if let Some(q) = platform::query_param("accent")
        && parse(&q).is_some()
    {
        platform::storage_set("space.accent", &q);
    }
    platform::storage_get("space.accent")
        .and_then(|v| parse(&v))
        .unwrap_or((
            Color32::from_rgb(0x6d, 0x4a, 0xe0),
            Color32::from_rgb(0xa3, 0x8b, 0xfa),
        ))
}

impl WhiteboardApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> WhiteboardApp {
        let ctx = cc.egui_ctx.clone();
        let mut fonts = FontDefinitions::default();
        let proportional = fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        fonts
            .families
            .insert(FontFamily::Name(HAND.into()), proportional);
        ctx.set_fonts(fonts);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);

        let lang = if platform::document_lang().is_some_and(|l| l.starts_with("zh")) {
            Lang::Zh
        } else {
            Lang::En
        };
        let theme = match platform::storage_get("whiteboard.theme").as_deref() {
            Some("light") => ThemePref::Light,
            Some("dark") => ThemePref::Dark,
            _ => ThemePref::System,
        };
        let api = Api::new(ctx.clone(), platform::base_url());
        api.font(FONT_PATH);
        api.list();
        let app = WhiteboardApp {
            api,
            editor: Editor::new(board_core::Document::default()),
            current: None,
            boards: Vec::new(),
            lang,
            theme,
            accent: accent(),
            save: SaveState::Idle,
            edits: 0,
            saved_edits: 0,
            in_flight: false,
            next_save_at: 0.0,
            pending_name: None,
            opening: Opening::Show,
            font: FontState::Loading,
            started: ctx.input(|i| i.time),
            rename: String::new(),
            confirm_delete: false,
            booted: false,
            load_failed: None,
        };
        app.apply_theme(&ctx);
        style(&ctx, app.accent);
        app
    }

    fn apply_theme(&self, ctx: &egui::Context) {
        let (pref, attr) = match self.theme {
            ThemePref::System => (ThemePreference::System, None),
            ThemePref::Light => (ThemePreference::Light, Some("light")),
            ThemePref::Dark => (ThemePreference::Dark, Some("dark")),
        };
        ctx.set_theme(pref);
        platform::set_document_theme(attr);
    }

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
        let code = if lang == Lang::Zh { "zh" } else { "en" };
        platform::storage_set("whiteboard.lang", code);
        platform::set_document_lang(if lang == Lang::Zh { "zh-CN" } else { "en" });
        self.update_title();
    }

    fn update_title(&self) {
        let app = self.lang.t("Whiteboard", "白板");
        let name = self
            .current
            .as_ref()
            .map(|c| self.board_name(&c.name))
            .unwrap_or_default();
        platform::set_title(&if name.is_empty() {
            app.to_owned()
        } else {
            format!("{name} · {app}")
        });
    }

    fn board_name<'a>(&self, name: &'a str) -> &'a str {
        if name.trim().is_empty() {
            self.lang.t("Untitled board", "未命名白板")
        } else {
            name
        }
    }

    // ------------------------------------------------------------------ messages

    fn poll(&mut self, ctx: &egui::Context, now: f64) {
        while let Some(msg) = self.api.poll() {
            match msg {
                Msg::Font(Ok(bytes)) => {
                    ctx.add_font(FontInsert {
                        name: "wenkai".into(),
                        data: FontData::from_owned(bytes),
                        families: vec![
                            InsertFontFamily {
                                family: FontFamily::Name(HAND.into()),
                                priority: FontPriority::Highest,
                            },
                            InsertFontFamily {
                                family: FontFamily::Proportional,
                                priority: FontPriority::Lowest,
                            },
                        ],
                    });
                    self.font = FontState::Ready;
                }
                Msg::Font(Err(e)) => {
                    log::warn!("font: {e}");
                    self.font = FontState::Failed;
                }
                Msg::Boards(Ok(list)) => {
                    self.boards = list;
                    if !self.booted {
                        self.booted = true;
                        let wanted = platform::hash_board()
                            .filter(|id| self.boards.iter().any(|b| &b.id == id));
                        match wanted.or_else(|| self.boards.first().map(|b| b.id.clone())) {
                            Some(id) => self.api.open(&id),
                            None => self.api.create(self.lang.t("My board", "我的白板")),
                        }
                    }
                }
                Msg::Boards(Err(e)) => {
                    log::warn!("boards: {e}");
                    self.save = SaveState::Offline;
                    if self.current.is_none() {
                        self.load_failed = Some(now);
                    }
                }
                Msg::Opened(Ok(board)) => {
                    self.load_failed = None;
                    platform::set_hash_board(&board.id);
                    let keep = self.opening == Opening::KeepMine
                        && self.current.as_ref().is_some_and(|c| c.id == board.id);
                    self.opening = Opening::Show;
                    if keep {
                        if let Some(c) = self.current.as_mut() {
                            c.revision = board.revision;
                        }
                        self.edits += 1;
                        self.next_save_at = now;
                        self.save = SaveState::Saving;
                    } else {
                        self.editor.load(board.doc);
                        self.edits = 0;
                        self.saved_edits = 0;
                        self.save = SaveState::Saved;
                        self.rename = board.name.clone();
                        self.current = Some(Current {
                            id: board.id,
                            name: board.name,
                            revision: board.revision,
                        });
                    }
                    self.update_title();
                    self.api.list();
                }
                Msg::Opened(Err(e)) => {
                    log::warn!("open: {e}");
                    self.save = SaveState::Offline;
                    if self.current.is_none() {
                        self.booted = false;
                        self.load_failed = Some(now);
                    }
                }
                Msg::Saved {
                    id,
                    sent_at,
                    result,
                } => {
                    if self.current.as_ref().is_none_or(|c| c.id != id) {
                        continue;
                    }
                    self.in_flight = false;
                    match result {
                        Saved::Ok { revision } => {
                            if let Some(c) = self.current.as_mut() {
                                c.revision = revision;
                            }
                            self.saved_edits = self.saved_edits.max(sent_at);
                            self.save = if self.saved_edits >= self.edits {
                                SaveState::Saved
                            } else {
                                SaveState::Saving
                            };
                        }
                        Saved::Conflict => self.save = SaveState::Conflict,
                        Saved::Failed(e) => {
                            log::warn!("save: {e}");
                            self.save = SaveState::Offline;
                            self.next_save_at = now + RETRY_DELAY;
                        }
                    }
                }
                Msg::Deleted(Ok(id)) => {
                    self.boards.retain(|b| b.id != id);
                    if self.current.as_ref().is_some_and(|c| c.id == id) {
                        self.current = None;
                        match self.boards.first() {
                            Some(b) => self.api.open(&b.id),
                            None => self.api.create(self.lang.t("My board", "我的白板")),
                        }
                    }
                }
                Msg::Deleted(Err(e)) => log::warn!("delete: {e}"),
            }
        }
    }

    /// Saves a moment after the last edit, one request at a time, and retries while offline.
    fn autosave(&mut self, ctx: &egui::Context, now: f64) {
        if self.editor.changed {
            self.editor.changed = false;
            self.edits += 1;
            self.next_save_at = now + SAVE_DELAY;
            if self.save != SaveState::Conflict {
                self.save = SaveState::Saving;
            }
        }
        if self.current.is_none() {
            return;
        }
        let wants = self.edits > self.saved_edits || self.pending_name.is_some();
        if !wants
            || self.in_flight
            || self.save == SaveState::Conflict
            || self.editor.editing.is_some()
        {
            return;
        }
        if now < self.next_save_at {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(self.next_save_at - now));
            return;
        }
        let mut doc = self.editor.doc.clone();
        doc.settle_arrows();
        let name = self.pending_name.take();
        if let Some(n) = &name
            && let Some(c) = self.current.as_mut()
        {
            c.name = n.clone();
        }
        if let Some(cur) = &self.current {
            self.api.save(
                &cur.id,
                cur.revision,
                name.as_deref(),
                Some(&doc),
                self.edits,
            );
        }
        self.in_flight = true;
        self.save = SaveState::Saving;
        if name.is_some() {
            self.update_title();
        }
    }

    fn switch_to(&mut self, id: &str) {
        self.editor.finish_text();
        self.flush_now();
        self.api.open(id);
    }

    /// Sends what is unsaved right away (before leaving a board).
    fn flush_now(&mut self) {
        if self.editor.changed {
            self.editor.changed = false;
            self.edits += 1;
        }
        if let Some(c) = &self.current
            && self.edits > self.saved_edits
            && self.save != SaveState::Conflict
        {
            let mut doc = self.editor.doc.clone();
            doc.settle_arrows();
            self.api.save(
                &c.id,
                c.revision,
                self.pending_name.take().as_deref(),
                Some(&doc),
                self.edits,
            );
        }
    }

    // ------------------------------------------------------------------- layout

    fn top_bar(&mut self, ui: &mut egui::Ui, narrow: bool) {
        let l = self.lang;
        ui.horizontal_centered(|ui| {
            ui.add_space(6.0);
            let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::hover());
            let accent = self.accent_now(ui);
            ui.painter().rect_filled(r, 4.0, accent);
            if !narrow {
                ui.label(RichText::new(l.t("Whiteboard", "白板")).strong());
                ui.separator();
            }
            self.board_menu(ui);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(6.0);
                self.theme_button(ui);
                self.lang_switch(ui);
                ui.separator();
                self.export_menu(ui);
                ui.separator();
                if !narrow {
                    if ui
                        .button("+")
                        .on_hover_text(l.t("Zoom in (⌘ =)", "放大 (⌘ =)"))
                        .clicked()
                    {
                        self.editor.zoom_by(1.25);
                    }
                    let pct = format!("{:.0}%", self.editor.camera.zoom * 100.0);
                    if ui
                        .button(pct)
                        .on_hover_text(l.t("Fit drawing (⇧ 1)", "显示全部 (⇧ 1)"))
                        .clicked()
                    {
                        self.editor.fit();
                    }
                    if ui
                        .button("-")
                        .on_hover_text(l.t("Zoom out (⌘ -)", "缩小 (⌘ -)"))
                        .clicked()
                    {
                        self.editor.zoom_by(0.8);
                    }
                    ui.separator();
                }
                let redo = self.editor.history.can_redo();
                if icon_button(ui, Icon::Redo, redo, false, self.accent_now(ui))
                    .on_hover_text(l.t("Redo (⇧ ⌘ Z)", "重做 (⇧ ⌘ Z)"))
                    .clicked()
                {
                    self.editor.redo();
                }
                let undo = self.editor.history.can_undo();
                if icon_button(ui, Icon::Undo, undo, false, self.accent_now(ui))
                    .on_hover_text(l.t("Undo (⌘ Z)", "撤销 (⌘ Z)"))
                    .clicked()
                {
                    self.editor.undo();
                }
                if narrow {
                    return;
                }
                ui.separator();
                let (text, tone) = match self.save {
                    SaveState::Idle => ("", Color::Grey),
                    SaveState::Saved => (l.t("Saved", "已保存"), Color::Grey),
                    SaveState::Saving => (l.t("Saving…", "保存中…"), Color::Grey),
                    SaveState::Offline => (l.t("Offline, retrying", "离线，重试中"), Color::Orange),
                    SaveState::Conflict => (l.t("Changed elsewhere", "已在别处修改"), Color::Red),
                };
                let theme = if ui.visuals().dark_mode {
                    Theme::Dark
                } else {
                    Theme::Light
                };
                let [r, g, b] = tone.rgb(theme);
                ui.label(
                    RichText::new(text)
                        .small()
                        .color(Color32::from_rgb(r, g, b)),
                );
            });
        });
    }

    fn accent_now(&self, ui: &egui::Ui) -> Color32 {
        if ui.visuals().dark_mode {
            self.accent.1
        } else {
            self.accent.0
        }
    }

    fn board_menu(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        let title = self
            .current
            .as_ref()
            .map(|c| self.board_name(&c.name).to_owned())
            .unwrap_or_default();
        ui.menu_button(format!("{title}  ▾"), |ui| {
            ui.set_min_width(260.0);
            ui.label(RichText::new(l.t("Name", "名称")).small().weak());
            let res = ui.add(
                egui::TextEdit::singleline(&mut self.rename)
                    .hint_text(l.t("Untitled board", "未命名白板")),
            );
            if res.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let changed = self.current.as_ref().is_some_and(|c| c.name != self.rename);
                if changed {
                    self.pending_name = Some(self.rename.trim().to_owned());
                    if let Some(c) = self.current.as_mut() {
                        c.name = self.rename.trim().to_owned();
                    }
                    self.update_title();
                }
            }
            ui.separator();
            if ui.button(l.t("＋ New board", "＋ 新建白板")).clicked() {
                self.editor.finish_text();
                self.flush_now();
                self.api.create("");
                ui.close();
            }
            ui.separator();
            ui.label(RichText::new(l.t("Boards", "全部白板")).small().weak());
            let current = self
                .current
                .as_ref()
                .map(|c| c.id.clone())
                .unwrap_or_default();
            let mut open = None;
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    for b in &self.boards {
                        let label = format!(
                            "{}\n{} · {}",
                            self.board_name(&b.name),
                            platform::local_time(&b.updated_at),
                            match l {
                                Lang::En => format!("{} shapes", b.shapes),
                                Lang::Zh => format!("{} 个图形", b.shapes),
                            }
                        );
                        if ui.selectable_label(b.id == current, label).clicked() && b.id != current
                        {
                            open = Some(b.id.clone());
                        }
                    }
                });
            if let Some(id) = open {
                self.switch_to(&id);
                ui.close();
            }
            ui.separator();
            let red = Color32::from_rgb(0xe0, 0x3e, 0x44);
            let text = if self.confirm_delete {
                l.t("Click again to delete for good", "再点一次永久删除")
            } else {
                l.t("Delete this board", "删除这块白板")
            };
            if ui.button(RichText::new(text).color(red)).clicked() {
                if self.confirm_delete {
                    self.confirm_delete = false;
                    self.api.delete(&current);
                    ui.close();
                } else {
                    self.confirm_delete = true;
                }
            }
        });
        if !ui.ctx().any_popup_open() {
            self.confirm_delete = false;
            if let Some(c) = &self.current
                && self.pending_name.is_none()
                && self.rename != c.name
            {
                self.rename = c.name.clone();
            }
        }
    }

    fn export_menu(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        ui.menu_button(l.t("Export", "导出"), |ui| {
            let name = self
                .current
                .as_ref()
                .map(|c| self.board_name(&c.name).to_owned())
                .unwrap_or_default();
            if ui.button(l.t("SVG, light", "SVG（浅色）")).clicked() {
                platform::download(
                    &format!("{name}.svg"),
                    "image/svg+xml",
                    &svg::export(&self.editor.doc, Theme::Light),
                );
                ui.close();
            }
            if ui.button(l.t("SVG, dark", "SVG（深色）")).clicked() {
                platform::download(
                    &format!("{name}.svg"),
                    "image/svg+xml",
                    &svg::export(&self.editor.doc, Theme::Dark),
                );
                ui.close();
            }
            if ui.button(l.t("Copy as SVG", "复制为 SVG")).clicked() {
                let theme = if ui.visuals().dark_mode {
                    Theme::Dark
                } else {
                    Theme::Light
                };
                ui.ctx().copy_text(svg::export(&self.editor.doc, theme));
                ui.close();
            }
            ui.separator();
            if ui
                .button(l.t("Board file (.json)", "白板文件（.json）"))
                .clicked()
            {
                let mut doc = self.editor.doc.clone();
                doc.settle_arrows();
                let json = serde_json::to_string_pretty(&doc).unwrap_or_default();
                platform::download(
                    &format!("{name}.whiteboard.json"),
                    "application/json",
                    &json,
                );
                ui.close();
            }
        });
    }

    fn lang_switch(&mut self, ui: &mut egui::Ui) {
        // Right-to-left layout: EN is added first so it shows last.
        let en = ui.selectable_label(self.lang == Lang::En, "EN");
        ui.label(RichText::new("/").weak());
        let zh = ui.selectable_label(self.lang == Lang::Zh, "中");
        if en.clicked() {
            self.set_lang(Lang::En);
        }
        if zh.clicked() {
            self.set_lang(Lang::Zh);
        }
    }

    fn theme_button(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        let (icon, tip) = match self.theme {
            ThemePref::System => (
                Icon::Auto,
                l.t(
                    "Theme: system (click for light)",
                    "主题：跟随系统（点击切到浅色）",
                ),
            ),
            ThemePref::Light => (
                Icon::Sun,
                l.t(
                    "Theme: light (click for dark)",
                    "主题：浅色（点击切到深色）",
                ),
            ),
            ThemePref::Dark => (
                Icon::Moon,
                l.t(
                    "Theme: dark (click to follow the system)",
                    "主题：深色（点击跟随系统）",
                ),
            ),
        };
        if icon_button(ui, icon, true, false, self.accent_now(ui))
            .on_hover_text(tip)
            .clicked()
        {
            self.theme = match self.theme {
                ThemePref::System => ThemePref::Light,
                ThemePref::Light => ThemePref::Dark,
                ThemePref::Dark => ThemePref::System,
            };
            let stored = match self.theme {
                ThemePref::System => "system",
                ThemePref::Light => "light",
                ThemePref::Dark => "dark",
            };
            platform::storage_set("whiteboard.theme", stored);
            self.apply_theme(ui.ctx());
        }
    }

    fn tool_bar(&mut self, ui: &mut egui::Ui, vertical: bool) {
        let l = self.lang;
        let accent = self.accent_now(ui);
        let tools: [(Tool, Icon, &str, &str, &str); 12] = [
            (Tool::Select, Icon::Select, "Select", "选择", "V"),
            (Tool::Hand, Icon::Hand, "Hand", "抓手", "H"),
            (Tool::Pen, Icon::Pen, "Pen", "画笔", "P"),
            (Tool::Eraser, Icon::Eraser, "Eraser", "橡皮", "E"),
            (Tool::Arrow, Icon::Arrow, "Arrow", "箭头", "A"),
            (Tool::Line, Icon::Line, "Line", "直线", "L"),
            (Tool::Text, Icon::Text, "Text", "文字", "T"),
            (Tool::Note, Icon::Note, "Sticky note", "便签", "N"),
            (Tool::Geo(Geo::Rect), Icon::Rect, "Rectangle", "矩形", "R"),
            (
                Tool::Geo(Geo::Ellipse),
                Icon::Ellipse,
                "Ellipse",
                "椭圆",
                "O",
            ),
            (
                Tool::Geo(Geo::Diamond),
                Icon::Diamond,
                "Diamond",
                "菱形",
                "D",
            ),
            (
                Tool::Geo(Geo::Triangle),
                Icon::Triangle,
                "Triangle",
                "三角形",
                "G",
            ),
        ];
        let mut add = |ui: &mut egui::Ui| {
            for (tool, icon, en, zh, key) in tools {
                let tip = format!("{}  {key}", l.t(en, zh));
                if icon_button(ui, icon, true, self.editor.tool == tool, accent)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.editor.set_tool(tool);
                }
            }
        };
        if vertical {
            ui.vertical_centered(|ui| {
                ui.add_space(6.0);
                add(ui);
            });
        } else {
            egui::ScrollArea::horizontal().show(ui, |ui| ui.horizontal_centered(|ui| add(ui)));
        }
    }

    /// The floating panel for the selection's style (or the next shape's), top right.
    fn style_panel(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let show = !self.editor.selection.is_empty() || self.editor.tool.creates();
        if !show {
            return;
        }
        let l = self.lang;
        let theme = if ui.visuals().dark_mode {
            Theme::Dark
        } else {
            Theme::Light
        };
        let accent = self.accent_now(ui);
        let current = self.editor.shown_style();
        let selected = !self.editor.selection.is_empty();
        let mut change = StyleChange::default();
        let mut action = None;
        let width = 196.0;
        egui::Area::new(egui::Id::unique("style-panel"))
            .fixed_pos(Pos2::new(area.max.x - width - 12.0, area.min.y + 12.0))
            .order(egui::Order::Middle)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(width - 16.0);
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 6.0);
                    egui::Grid::new("colors")
                        .spacing(egui::vec2(4.0, 4.0))
                        .show(ui, |ui| {
                            for (i, c) in COLORS.iter().enumerate() {
                                let [r, g, b] = c.rgb(theme);
                                let (rect, res) =
                                    ui.allocate_exact_size(egui::vec2(36.0, 26.0), Sense::click());
                                if current.color == *c {
                                    ui.painter().rect_stroke(
                                        rect.shrink(1.0),
                                        5.0,
                                        Stroke::new(1.5, accent),
                                        StrokeKind::Inside,
                                    );
                                } else if res.hovered() {
                                    ui.painter().rect_filled(
                                        rect,
                                        5.0,
                                        ui.visuals().widgets.hovered.weak_bg_fill,
                                    );
                                }
                                ui.painter().circle_filled(
                                    rect.center(),
                                    8.0,
                                    Color32::from_rgb(r, g, b),
                                );
                                if res.clicked() {
                                    change.color = Some(*c);
                                }
                                if i % 4 == 3 {
                                    ui.end_row();
                                }
                            }
                        });
                    ui.separator();
                    segmented(
                        ui,
                        &FILLS,
                        current.fill,
                        accent,
                        |ui, f, rect| fill_glyph(ui, *f, rect, theme),
                        |f| change.fill = Some(f),
                    );
                    segmented(
                        ui,
                        &DASHES,
                        current.dash,
                        accent,
                        |ui, d, rect| dash_glyph(ui, *d, rect),
                        |d| change.dash = Some(d),
                    );
                    segmented(
                        ui,
                        &SIZES,
                        current.size,
                        accent,
                        |ui, s, rect| size_glyph(ui, *s, rect),
                        |s| change.size = Some(s),
                    );
                    if selected {
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .small_button(l.t("Front", "置顶"))
                                .on_hover_text("]")
                                .clicked()
                            {
                                action = Some(0);
                            }
                            if ui
                                .small_button(l.t("Back", "置底"))
                                .on_hover_text("[")
                                .clicked()
                            {
                                action = Some(1);
                            }
                            if ui
                                .small_button(l.t("Duplicate", "复制"))
                                .on_hover_text("⌘ D")
                                .clicked()
                            {
                                action = Some(2);
                            }
                            if ui
                                .small_button(l.t("Delete", "删除"))
                                .on_hover_text("⌫")
                                .clicked()
                            {
                                action = Some(3);
                            }
                        });
                    }
                });
            });
        if change != StyleChange::default() {
            self.editor.restyle(change);
        }
        match action {
            Some(0) => self.editor.reorder(true),
            Some(1) => self.editor.reorder(false),
            Some(2) => self.editor.duplicate(),
            Some(3) => self.editor.delete_selection(),
            _ => {}
        }
    }

    fn conflict_banner(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        if self.save != SaveState::Conflict {
            return;
        }
        let l = self.lang;
        egui::Area::new(egui::Id::unique("conflict"))
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, area.min.y + 12.0))
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(l.t(
                            "This board was changed in another window.",
                            "这块白板在另一个窗口里改过了。",
                        ));
                        if ui.button(l.t("Load theirs", "载入那边的")).clicked() {
                            self.opening = Opening::Show;
                            self.save = SaveState::Saving;
                            if let Some(c) = &self.current {
                                self.api.open(&c.id);
                            }
                        }
                        if ui.button(l.t("Keep mine", "保留我的")).clicked() {
                            self.opening = Opening::KeepMine;
                            self.save = SaveState::Saving;
                            if let Some(c) = &self.current {
                                self.api.open(&c.id);
                            }
                        }
                    });
                });
            });
    }
}

impl eframe::App for WhiteboardApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        self.poll(&ctx, now);
        self.autosave(&ctx, now);

        // Chinese text needs the CJK font; hold the page briefly rather than flash empty boxes.
        let waiting_font = matches!(self.font, FontState::Loading)
            && self.lang == Lang::Zh
            && now - self.started < 8.0;
        if let (Some(at), None) = (self.load_failed, &self.current) {
            let l = self.lang;
            let mut retry = now - at > LOAD_RETRY;
            egui::CentralPanel::default().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() / 2.0 - 40.0);
                    ui.label(l.t(
                        "Cannot reach the whiteboard server. Retrying…",
                        "连不上白板服务，正在重试…",
                    ));
                    ui.add_space(8.0);
                    if ui.button(l.t("Retry now", "立即重试")).clicked() {
                        retry = true;
                    }
                });
            });
            if retry {
                self.load_failed = Some(now);
                self.booted = false;
                self.api.list();
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
            return;
        }
        if waiting_font || self.current.is_none() {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.centered_and_justified(|ui| {
                    ui.spinner();
                });
            });
            return;
        }

        let theme = if ui.visuals().dark_mode {
            Theme::Dark
        } else {
            Theme::Light
        };
        let narrow = ctx.content_rect().width() < 640.0;
        let bar = egui::Frame::new()
            .fill(ui.visuals().panel_fill)
            .inner_margin(egui::Margin::symmetric(6, 4));
        egui::Panel::top("top-bar")
            .exact_size(42.0)
            .frame(bar)
            .show(ui, |ui| self.top_bar(ui, narrow));
        if narrow {
            egui::Panel::bottom("tools")
                .exact_size(52.0)
                .frame(bar)
                .show(ui, |ui| self.tool_bar(ui, false));
        } else {
            egui::Panel::left("tools")
                .exact_size(52.0)
                .resizable(false)
                .frame(bar)
                .show(ui, |ui| self.tool_bar(ui, true));
        }
        let look = Look {
            theme,
            accent: self.accent_now(ui),
            empty_hint: self.lang.t(
                "Pick a tool and start drawing. Double-click to write.",
                "选一个工具开始画，双击空白处写字。",
            ),
        };
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let area = ui.max_rect();
            self.editor.show(ui, &look);
            self.style_panel(ui, area);
            self.conflict_banner(ui, area);
        });
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
}

/// A neutral, flat look in the manner of ai-space's Space Tiles kit: no gradients, 1 px rules,
/// the accent only for what is selected.
fn style(ctx: &egui::Context, accent: (Color32, Color32)) {
    for (theme, accent, panel, rule) in [
        (
            egui::Theme::Light,
            accent.0,
            Color32::from_rgb(0xf6, 0xf6, 0xf5),
            Color32::from_rgb(0xe3, 0xe3, 0xe0),
        ),
        (
            egui::Theme::Dark,
            accent.1,
            Color32::from_rgb(0x14, 0x14, 0x16),
            Color32::from_rgb(0x2c, 0x2c, 0x30),
        ),
    ] {
        ctx.style_mut_of(theme, |s| {
            s.visuals.panel_fill = panel;
            s.visuals.window_stroke = Stroke::new(1.0, rule);
            s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, rule);
            s.visuals.selection.bg_fill = accent.gamma_multiply(0.22);
            s.visuals.selection.stroke = Stroke::new(1.0, accent);
            s.visuals.hyperlink_color = accent;
            s.visuals.window_corner_radius = 8.into();
            s.visuals.menu_corner_radius = 8.into();
            s.visuals.popup_shadow = egui::epaint::Shadow {
                offset: [0, 4],
                blur: 16,
                spread: 0,
                color: Color32::from_black_alpha(30),
            };
            s.spacing.button_padding = egui::vec2(8.0, 4.0);
            s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        });
    }
}

fn segmented<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    options: &[T],
    current: T,
    accent: Color32,
    glyph: impl Fn(&egui::Ui, &T, egui::Rect),
    mut pick: impl FnMut(T),
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let w = (ui.available_width() - 2.0 * (options.len() as f32 - 1.0)) / options.len() as f32;
        for o in options {
            let (rect, res) = ui.allocate_exact_size(egui::vec2(w, 26.0), Sense::click());
            if *o == current {
                ui.painter()
                    .rect_filled(rect, 5.0, accent.gamma_multiply(0.18));
            } else if res.hovered() {
                ui.painter()
                    .rect_filled(rect, 5.0, ui.visuals().widgets.hovered.weak_bg_fill);
            }
            glyph(ui, o, rect);
            if res.clicked() {
                pick(*o);
            }
        }
    });
}

fn ink(ui: &egui::Ui) -> Color32 {
    ui.visuals().text_color()
}

fn fill_glyph(ui: &egui::Ui, f: Fill, rect: egui::Rect, theme: Theme) {
    let r = egui::Rect::from_center_size(rect.center(), egui::vec2(16.0, 12.0));
    let [cr, cg, cb] = Color::Ink.rgb(theme);
    let fill = f.alpha().map_or(Color32::TRANSPARENT, |a| {
        Color32::from_rgba_unmultiplied(cr, cg, cb, (a * 255.0) as u8)
    });
    ui.painter()
        .rect(r, 2.0, fill, Stroke::new(1.3, ink(ui)), StrokeKind::Middle);
}

fn dash_glyph(ui: &egui::Ui, d: Dash, rect: egui::Rect) {
    let a = rect.left_center() + egui::vec2(10.0, 0.0);
    let b = rect.right_center() - egui::vec2(10.0, 0.0);
    let stroke = Stroke::new(1.6, ink(ui));
    match d {
        Dash::Solid => {
            ui.painter().line_segment([a, b], stroke);
        }
        Dash::Dashed => {
            ui.painter()
                .extend(egui::Shape::dashed_line(&[a, b], stroke, 5.0, 3.0));
        }
        Dash::Dotted => {
            ui.painter()
                .extend(egui::Shape::dotted_line(&[a, b], ink(ui), 4.0, 1.0));
        }
    }
}

fn size_glyph(ui: &egui::Ui, s: Size, rect: egui::Rect) {
    let label = match s {
        Size::S => "S",
        Size::M => "M",
        Size::L => "L",
        Size::Xl => "XL",
    };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(12.0),
        ink(ui),
    );
}

#[derive(Clone, Copy)]
enum Icon {
    Select,
    Hand,
    Pen,
    Eraser,
    Arrow,
    Line,
    Text,
    Note,
    Rect,
    Ellipse,
    Diamond,
    Triangle,
    Undo,
    Redo,
    Sun,
    Moon,
    Auto,
}

/// A square button with a painted icon: the same look in every theme, no icon font needed.
fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    enabled: bool,
    active: bool,
    accent: Color32,
) -> egui::Response {
    let (rect, res) = ui.allocate_exact_size(
        egui::vec2(34.0, 32.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let p = ui.painter();
    if active {
        p.rect_filled(rect, 6.0, accent.gamma_multiply(0.18));
    } else if enabled && res.hovered() {
        p.rect_filled(rect, 6.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let color = if active {
        accent
    } else if enabled {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    paint_icon(p, icon, rect.shrink(9.0), Stroke::new(1.6, color));
    res
}

fn paint_icon(p: &egui::Painter, icon: Icon, r: egui::Rect, s: Stroke) {
    let at = |x: f32, y: f32| r.min + egui::vec2(r.width() * x, r.height() * y);
    let line = |pts: Vec<Pos2>| {
        p.add(egui::Shape::line(pts, s));
    };
    match icon {
        Icon::Select => {
            let pts = vec![
                at(0.2, 0.05),
                at(0.2, 0.85),
                at(0.42, 0.65),
                at(0.58, 0.98),
                at(0.7, 0.92),
                at(0.55, 0.6),
                at(0.85, 0.6),
            ];
            p.add(egui::Shape::closed_line(pts, s));
        }
        Icon::Hand => {
            for (x, top) in [(0.3, 0.2), (0.48, 0.05), (0.66, 0.12), (0.84, 0.3)] {
                line(vec![at(x, 0.55), at(x, top)]);
            }
            line(vec![
                at(0.3, 0.55),
                at(0.12, 0.42),
                at(0.3, 0.85),
                at(0.5, 1.0),
                at(0.75, 0.95),
                at(0.84, 0.7),
                at(0.84, 0.3),
            ]);
        }
        Icon::Pen => {
            line(
                (0..=20)
                    .map(|i| {
                        let t = i as f32 / 20.0;
                        at(
                            0.05 + 0.9 * t,
                            0.5 + 0.3 * (t * std::f32::consts::TAU * 1.2).sin(),
                        )
                    })
                    .collect(),
            );
        }
        Icon::Eraser => {
            let pts = vec![
                at(0.1, 0.62),
                at(0.5, 0.15),
                at(0.92, 0.5),
                at(0.55, 0.95),
                at(0.38, 0.95),
            ];
            p.add(egui::Shape::closed_line(pts, s));
            line(vec![at(0.3, 0.42), at(0.72, 0.78)]);
        }
        Icon::Arrow => {
            line(vec![at(0.1, 0.9), at(0.9, 0.1)]);
            line(vec![at(0.45, 0.1), at(0.9, 0.1), at(0.9, 0.55)]);
        }
        Icon::Line => line(vec![at(0.1, 0.9), at(0.9, 0.1)]),
        Icon::Text => {
            line(vec![
                at(0.12, 0.22),
                at(0.12, 0.08),
                at(0.88, 0.08),
                at(0.88, 0.22),
            ]);
            line(vec![at(0.5, 0.08), at(0.5, 0.95)]);
            line(vec![at(0.34, 0.95), at(0.66, 0.95)]);
        }
        Icon::Note => {
            let pts = vec![
                at(0.05, 0.05),
                at(0.95, 0.05),
                at(0.95, 0.62),
                at(0.62, 0.95),
                at(0.05, 0.95),
            ];
            p.add(egui::Shape::closed_line(pts, s));
            line(vec![at(0.95, 0.62), at(0.62, 0.62), at(0.62, 0.95)]);
        }
        Icon::Rect => {
            p.rect_stroke(
                egui::Rect::from_min_max(at(0.05, 0.15), at(0.95, 0.85)),
                2.5,
                s,
                StrokeKind::Middle,
            );
        }
        Icon::Ellipse => {
            p.add(egui::Shape::ellipse_stroke(
                r.center(),
                egui::vec2(r.width() * 0.47, r.height() * 0.37),
                s,
            ));
        }
        Icon::Diamond => {
            p.add(egui::Shape::closed_line(
                vec![at(0.5, 0.02), at(0.98, 0.5), at(0.5, 0.98), at(0.02, 0.5)],
                s,
            ));
        }
        Icon::Triangle => {
            p.add(egui::Shape::closed_line(
                vec![at(0.5, 0.05), at(0.97, 0.92), at(0.03, 0.92)],
                s,
            ));
        }
        Icon::Undo | Icon::Redo => {
            let flip = matches!(icon, Icon::Redo);
            let fx = |x: f32| if flip { 1.0 - x } else { x };
            // A tail up the right side, the upper half of a circle to the left, a head there.
            let arc: Vec<Pos2> = std::iter::once(at(fx(0.88), 0.95))
                .chain((0..=16).map(|i| {
                    let a = std::f32::consts::PI * i as f32 / 16.0;
                    at(fx(0.5 + 0.38 * a.cos()), 0.68 - 0.42 * a.sin())
                }))
                .collect();
            line(arc);
            line(vec![
                at(fx(0.0), 0.5),
                at(fx(0.12), 0.72),
                at(fx(0.34), 0.58),
            ]);
        }
        Icon::Sun => {
            p.circle_stroke(r.center(), r.width() * 0.22, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let d = egui::vec2(a.cos(), a.sin());
                p.line_segment(
                    [
                        r.center() + d * r.width() * 0.36,
                        r.center() + d * r.width() * 0.5,
                    ],
                    s,
                );
            }
        }
        Icon::Moon => {
            let c = r.center();
            let pts: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let a = std::f32::consts::PI * (0.35 + 1.3 * i as f32 / 24.0);
                    c + egui::vec2(a.cos(), a.sin()) * r.width() * 0.45
                })
                .chain((0..=24).map(|i| {
                    let a = std::f32::consts::PI * (1.65 - 1.3 * i as f32 / 24.0);
                    c + egui::vec2(0.18, -0.1) * r.width()
                        + egui::vec2(a.cos(), a.sin()) * r.width() * 0.34
                }))
                .collect();
            p.add(egui::Shape::closed_line(pts, s));
        }
        Icon::Auto => {
            p.circle_stroke(r.center(), r.width() * 0.45, s);
            let pts: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 24.0;
                    r.center() + egui::vec2(a.cos(), a.sin()) * r.width() * 0.45
                })
                .collect();
            p.add(egui::Shape::convex_polygon(pts, s.color, Stroke::NONE));
        }
    }
}
