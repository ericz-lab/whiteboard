//! The page around the canvas: top bar, tool bar, style panel, board menu, saving.
//!
//! Page rules of ai-space (docs/app-spec.md#app-pages): full-bleed, every string in Chinese and
//! English with a visible 中 / EN switch, a system → light → dark theme button that survives a
//! reload, and the panel's accent colour.

use board_core::{Color, Dash, Fill, Geo, Size, StyleChange, Theme, svg};
use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use egui::{
    Color32, FontData, FontDefinitions, FontFamily, Popup, Pos2, RichText, Sense, Stroke,
    StrokeKind, ThemePreference,
};

use crate::api::{Api, Msg, Saved, Summary};
use crate::editor::{Asset, COLORS, DASHES, Editor, FILLS, HAND, Look, SIZES};
use crate::platform;

mod chrome;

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
    /// Whether the minimap is open above the navigation zone.
    show_map: bool,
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
    /// Pictures' bytes and types by asset id, for PNG export.
    asset_bytes: std::collections::HashMap<String, (Vec<u8>, String)>,
    /// A message shown at the top until the time given.
    notice: Option<(String, f64)>,
}

/// Longest side a picture is decoded to.
const MAX_TEXTURE: u32 = 2048;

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
        // The drawing font: Shantell Sans, Informal (OFL), Latin only and built in so drawings
        // never flash in another face. CJK falls through to LXGW WenKai once it has loaded.
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert(
            "shantell".into(),
            std::sync::Arc::new(FontData::from_static(include_bytes!(
                "../../../web/fonts/shantell-informal.ttf"
            ))),
        );
        let mut hand = vec!["shantell".to_owned()];
        hand.extend(
            fonts
                .families
                .get(&FontFamily::Proportional)
                .cloned()
                .unwrap_or_default(),
        );
        fonts.families.insert(FontFamily::Name(HAND.into()), hand);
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
        let post = api.poster();
        platform::listen_image_paste(move |bytes, mime| {
            post(Msg::Picked {
                bytes,
                mime,
                at: None,
            })
        });
        let app = WhiteboardApp {
            api,
            editor: Editor::new(board_core::Document::default()),
            current: None,
            boards: Vec::new(),
            lang,
            theme,
            show_map: platform::storage_get("whiteboard.map").as_deref() == Some("1"),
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
            asset_bytes: std::collections::HashMap::new(),
            notice: None,
        };
        let mut app = app;
        app.editor.snap_mode = platform::storage_get("whiteboard.snap").as_deref() == Some("1");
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
                                priority: FontPriority::Lowest,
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
                Msg::Picked { bytes, mime, at } => self.api.upload(bytes, mime, at),
                Msg::Uploaded {
                    result: Ok(up),
                    bytes,
                    mime,
                    at,
                } => {
                    self.got_asset(&up.id, bytes, mime);
                    self.editor
                        .insert_image(up.id, board_core::Vec2::new(up.width, up.height), at);
                }
                Msg::Uploaded { result: Err(e), .. } => {
                    log::warn!("upload: {e}");
                    self.notice = Some((
                        self.lang
                            .t(
                                "That picture could not be added (PNG, JPEG, GIF or WebP, up to 10 MB).",
                                "图片没能加上（支持 PNG、JPEG、GIF、WebP，最大 10 MB）。",
                            )
                            .to_owned(),
                        now + 5.0,
                    ));
                }
                Msg::AssetBytes {
                    id,
                    result: Ok((bytes, mime)),
                } => self.got_asset(&id, bytes, mime),
                Msg::AssetBytes { id, result: Err(e) } => {
                    log::warn!("asset {id}: {e}");
                    self.editor.assets.insert(id, Asset::Failed);
                }
                Msg::Decoded { id, image } => {
                    let state = match image {
                        Some((w, h, rgba)) if rgba.len() == w * h * 4 => {
                            let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                            Asset::Ready(ctx.load_texture(
                                format!("asset-{id}"),
                                img,
                                egui::TextureOptions::LINEAR,
                            ))
                        }
                        _ => Asset::Failed,
                    };
                    self.editor.assets.insert(id, state);
                }
            }
        }
    }

    /// A picture's bytes arrived: keep them for export and have the browser decode them.
    fn got_asset(&mut self, id: &str, bytes: Vec<u8>, mime: String) {
        self.editor.assets.insert(id.to_owned(), Asset::Loading);
        self.asset_bytes
            .insert(id.to_owned(), (bytes.clone(), mime.clone()));
        let post = self.api.poster();
        let id = id.to_owned();
        platform::decode_image(bytes, mime, MAX_TEXTURE, move |image| {
            post(Msg::Decoded { id, image });
        });
    }

    /// Fetches the pictures the canvas asked for while painting.
    fn load_missing(&mut self) {
        let wanted: Vec<String> = self.editor.missing.borrow_mut().drain(..).collect();
        for id in wanted {
            if !self.editor.assets.contains_key(&id) && board_core::model::is_asset_id(&id) {
                self.editor.assets.insert(id.clone(), Asset::Loading);
                self.api.asset(&id);
            }
        }
    }

    /// Opens the file chooser; the chosen picture is uploaded and placed.
    pub(super) fn choose_image(&mut self) {
        let post = self.api.poster();
        platform::pick_image(move |bytes, mime| {
            post(Msg::Picked {
                bytes,
                mime,
                at: None,
            });
        });
    }

    /// Pictures dropped on the window are uploaded and placed where they fell.
    fn take_drops(&mut self, ctx: &egui::Context) {
        let (files, at) = ctx.input(|i| (i.raw.dropped_files.clone(), i.pointer.hover_pos()));
        for f in files {
            let name = f.path().to_string_lossy().to_lowercase();
            let mime = if name.ends_with(".png") {
                "image/png"
            } else if name.ends_with(".jpg") || name.ends_with(".jpeg") {
                "image/jpeg"
            } else if name.ends_with(".gif") {
                "image/gif"
            } else if name.ends_with(".webp") {
                "image/webp"
            } else {
                continue;
            }
            .to_owned();
            let post = self.api.poster();
            #[cfg(target_arch = "wasm32")]
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(bytes) = f.bytes_async().await {
                    post(Msg::Picked { bytes, mime, at });
                }
            });
            #[cfg(not(target_arch = "wasm32"))]
            if let Ok(bytes) = f.bytes() {
                post(Msg::Picked { bytes, mime, at });
            }
        }
    }

    /// The board as SVG with pictures inline and the drawing font embedded, for a PNG.
    pub(super) fn png_export(&self, theme: Theme) {
        let doc = &self.editor.doc;
        let href = |id: &str| match self.asset_bytes.get(id) {
            Some((bytes, mime)) => format!("data:{mime};base64,{}", svg::base64(bytes)),
            None => String::new(),
        };
        let font = svg::base64(include_bytes!("../../../web/fonts/shantell-informal.ttf"));
        let style = format!(
            "@font-face{{font-family:'Shantell Sans';src:url(data:font/ttf;base64,{font})}}"
        );
        let text = svg::export_with(
            doc,
            theme,
            &svg::ExportOptions {
                href: &href,
                style: &style,
            },
        );
        let area = svg::export_area(doc);
        let name = self
            .current
            .as_ref()
            .map(|c| self.board_name(&c.name).to_owned())
            .unwrap_or_default();
        platform::download_png(
            &format!("{name}.png"),
            &text,
            area.width(),
            area.height(),
            2.0,
        );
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
        // The board menu's button: the layers icon, the board's name and a caret.
        let label = format!("{title}  ▾");
        let galley = ui.painter().layout_no_wrap(
            label,
            egui::FontId::proportional(13.0),
            ui.visuals().text_color(),
        );
        let (rect, res) = ui.allocate_exact_size(
            egui::vec2(36.0 + galley.size().x + 10.0, 36.0),
            Sense::click(),
        );
        if res.hovered() || Popup::is_id_open(ui.ctx(), Popup::default_response_id(&res)) {
            ui.painter().rect_filled(
                rect.shrink(2.0),
                8.0,
                ui.visuals().widgets.hovered.weak_bg_fill,
            );
        }
        let icon = egui::Rect::from_center_size(
            egui::pos2(rect.min.x + 18.0, rect.center().y),
            egui::vec2(18.0, 18.0),
        );
        paint_icon(
            ui.painter(),
            Icon::Layers,
            icon,
            Stroke::new(1.5, ui.visuals().text_color()),
        );
        ui.painter().galley(
            egui::pos2(rect.min.x + 36.0, rect.center().y - galley.size().y / 2.0),
            galley,
            ui.visuals().text_color(),
        );
        let res = res.on_hover_text(l.t("Boards", "白板"));
        Popup::menu(&res)
            .align(egui::RectAlign::BOTTOM_START)
            .width(280.0)
            .show(|ui| {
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
                            if ui.selectable_label(b.id == current, label).clicked()
                                && b.id != current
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

    fn set_theme(&mut self, ctx: &egui::Context, pref: ThemePref) {
        self.theme = pref;
        let stored = match pref {
            ThemePref::System => "system",
            ThemePref::Light => "light",
            ThemePref::Dark => "dark",
        };
        platform::storage_set("whiteboard.theme", stored);
        self.apply_theme(ctx);
    }

    /// The floating panel for the selection's style (or the next shape's), top right: colours
    /// four to a row, opacity, fill, dash, size, as in the reference layout.
    fn style_panel(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let show = !self.editor.selection.is_empty() || self.editor.tool.creates();
        if !show {
            return;
        }
        let theme = if ui.visuals().dark_mode {
            Theme::Dark
        } else {
            Theme::Light
        };
        let accent = self.accent_now(ui);
        let current = self.editor.shown_style();
        let mut change = StyleChange::default();
        let mut opacity: Option<(u8, bool)> = None; // (value, while dragging)
        let mut opacity_done = false;
        const CELL: f32 = 36.0;
        const PAD: f32 = 4.0;
        let width = CELL * 4.0 + PAD * 2.0;
        egui::Area::new(egui::Id::unique("style-panel"))
            .fixed_pos(Pos2::new(
                area.max.x - width - chrome::EDGE,
                area.min.y + chrome::EDGE,
            ))
            .order(egui::Order::Middle)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(egui::Margin::same(PAD as i8))
                    .corner_radius(12.0)
                    .show(ui, |ui| {
                        ui.set_width(CELL * 4.0);
                        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                        for row in COLORS.chunks(4) {
                            ui.horizontal(|ui| {
                                for c in row {
                                    let (rect, res) = cell(ui, CELL, current.color == *c);
                                    let [r, g, b] = c.rgb(theme);
                                    let dot = Color32::from_rgb(r, g, b);
                                    ui.painter().circle_filled(rect.center(), 9.0, dot);
                                    if *c == Color::White
                                        || (*c == Color::Black && theme == Theme::Dark)
                                    {
                                        ui.painter().circle_stroke(
                                            rect.center(),
                                            9.0,
                                            Stroke::new(
                                                1.0,
                                                ui.visuals().weak_text_color().gamma_multiply(0.6),
                                            ),
                                        );
                                    }
                                    if res.clicked() {
                                        change.color = Some(*c);
                                    }
                                }
                            });
                        }
                        // Opacity: 10 % to 100 %, a step of 10 %.
                        ui.add_space(6.0);
                        let mut v = f32::from(current.opacity.clamp(10, 100)) / 100.0;
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            ui.spacing_mut().slider_width = CELL * 4.0 - 16.0;
                            ui.visuals_mut().selection.bg_fill = accent;
                            let res = ui.add(
                                egui::Slider::new(&mut v, 0.1..=1.0)
                                    .step_by(0.1)
                                    .show_value(false)
                                    .trailing_fill(true),
                            );
                            let value = (v * 100.0).round() as u8;
                            if res.changed() {
                                opacity = Some((value, res.dragged()));
                            }
                            if res.drag_stopped() {
                                opacity_done = true;
                            }
                        });
                        ui.add_space(6.0);
                        rule(ui);
                        row(
                            ui,
                            CELL,
                            &FILLS,
                            current.fill,
                            |ui, f, rect| fill_glyph(ui, *f, rect, theme),
                            |f| change.fill = Some(f),
                        );
                        row(
                            ui,
                            CELL,
                            &DASHES,
                            current.dash,
                            |ui, d, rect| dash_glyph(ui, *d, rect),
                            |d| change.dash = Some(d),
                        );
                        row(
                            ui,
                            CELL,
                            &SIZES,
                            current.size,
                            |ui, s, rect| size_glyph(ui, *s, rect),
                            |s| change.size = Some(s),
                        );
                    });
            });
        if change != StyleChange::default() {
            self.editor.restyle(change);
        }
        if let Some((value, dragging)) = opacity {
            let change = StyleChange {
                opacity: Some(value),
                ..StyleChange::default()
            };
            if dragging {
                self.editor.restyle_live(change);
            } else {
                self.editor.restyle(change);
            }
        }
        if opacity_done {
            self.editor.restyle_end();
        }
    }

    /// A short message at the top for a few seconds.
    fn notice_banner(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let now = ui.input(|i| i.time);
        let Some((text, until)) = self.notice.clone() else {
            return;
        };
        if now > until {
            self.notice = None;
            return;
        }
        egui::Area::new(egui::Id::unique("notice"))
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, area.min.y + 12.0))
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(text);
                });
            });
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(until - now));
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
            let canvas = self.editor.show(ui, &look);
            self.load_missing();
            self.take_drops(ui.ctx());
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::U)) {
                self.choose_image();
            }
            self.notice_banner(ui, area);
            self.chrome(ui, area, &canvas);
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
            // Floating panels: white on light paper, a lifted grey on dark.
            s.visuals.window_fill = if theme == egui::Theme::Light {
                Color32::WHITE
            } else {
                Color32::from_rgb(0x21, 0x21, 0x24)
            };
            s.visuals.window_corner_radius = 12.into();
            s.visuals.popup_shadow = egui::epaint::Shadow {
                offset: [0, 2],
                blur: 12,
                spread: 0,
                color: Color32::from_black_alpha(if theme == egui::Theme::Light { 28 } else { 90 }),
            };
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

/// The grey of a picked cell in the style panel and its hover.
fn cell_bg(ui: &egui::Ui, picked: bool) -> Color32 {
    match (ui.visuals().dark_mode, picked) {
        (false, true) => Color32::from_gray(232),
        (false, false) => Color32::from_gray(243),
        (true, true) => Color32::from_gray(62),
        (true, false) => Color32::from_gray(48),
    }
}

/// One square cell of the style panel.
fn cell(ui: &mut egui::Ui, size: f32, picked: bool) -> (egui::Rect, egui::Response) {
    let (rect, res) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    let inner = rect.shrink(2.0);
    if picked {
        ui.painter().rect_filled(inner, 8.0, cell_bg(ui, true));
    } else if res.hovered() {
        ui.painter().rect_filled(inner, 8.0, cell_bg(ui, false));
    }
    (rect, res)
}

/// A row of options spread over the panel's width.
fn row<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    size: f32,
    options: &[T],
    current: T,
    glyph: impl Fn(&egui::Ui, &T, egui::Rect),
    mut pick: impl FnMut(T),
) {
    let w = size * 4.0 / options.len() as f32;
    ui.horizontal(|ui| {
        for o in options {
            let (rect, res) = ui.allocate_exact_size(egui::vec2(w, size), Sense::click());
            let inner = rect.shrink(2.0);
            if *o == current {
                ui.painter().rect_filled(inner, 8.0, cell_bg(ui, true));
            } else if res.hovered() {
                ui.painter().rect_filled(inner, 8.0, cell_bg(ui, false));
            }
            glyph(ui, o, rect);
            if res.clicked() {
                pick(*o);
            }
        }
    });
}

/// A hairline across the panel between groups.
fn rule(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 9.0), Sense::hover());
    let y = rect.center().y;
    ui.painter().hline(
        rect.x_range().expand(4.0),
        y,
        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
    );
}

fn ink(ui: &egui::Ui) -> Color32 {
    ui.visuals().text_color()
}

fn fill_glyph(ui: &egui::Ui, f: Fill, rect: egui::Rect, theme: Theme) {
    let c = rect.center();
    let r = 8.0;
    let p = ui.painter();
    let line = Stroke::new(1.6, ink(ui));
    let [pr, pg, pb] = theme.paper();
    match f {
        Fill::None => {}
        Fill::Semi => {
            p.circle_filled(c, r, Color32::from_rgb(pr, pg, pb));
        }
        Fill::Solid => {
            let grey = if theme == Theme::Light { 196 } else { 110 };
            p.circle_filled(c, r, Color32::from_gray(grey));
        }
        Fill::Pattern => {
            let s = std::f32::consts::FRAC_1_SQRT_2;
            let along = egui::vec2(s, -s);
            let normal = egui::vec2(s, s);
            for o in [-4.5_f32, 0.0, 4.5] {
                let half = (r * r - o * o).max(0.0).sqrt();
                let m = c + normal * o;
                p.line_segment(
                    [m - along * half, m + along * half],
                    Stroke::new(1.3, ink(ui)),
                );
            }
        }
        Fill::Fill => {
            p.circle_filled(c, r, ink(ui));
        }
    }
    p.circle_stroke(c, r, line);
}

fn dash_glyph(ui: &egui::Ui, d: Dash, rect: egui::Rect) {
    let a = rect.left_center() + egui::vec2(9.0, 0.0);
    let b = rect.right_center() - egui::vec2(9.0, 0.0);
    let stroke = Stroke::new(2.0, ink(ui));
    let p = ui.painter();
    match d {
        Dash::Draw => {
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let t = i as f32 / 20.0;
                    let x = a.x + (b.x - a.x) * t;
                    Pos2::new(x, a.y - 3.0 * (t * std::f32::consts::TAU).sin())
                })
                .collect();
            p.add(egui::Shape::line(pts, Stroke::new(2.2, ink(ui))));
        }
        Dash::Solid => {
            p.line_segment([a, b], stroke);
        }
        Dash::Dashed => {
            p.extend(egui::Shape::dashed_line(&[a, b], stroke, 5.0, 3.5));
        }
        Dash::Dotted => {
            p.extend(egui::Shape::dotted_line(&[a, b], ink(ui), 3.6, 1.1));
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
    // Bold by overprinting: the UI font has no bold face.
    for dx in [0.0, 0.6] {
        ui.painter().text(
            rect.center() + egui::vec2(dx, 0.0),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(14.0),
            ink(ui),
        );
    }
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
    Shape(Geo),
    Menu,
    Trash,
    Duplicate,
    More,
    ChevronUp,
    Undo,
    Redo,
    Layers,
    Lock,
    Unlock,
    Minus,
    Plus,
    Fit,
    Highlighter,
    Laser,
    Frame,
    Image,
    Help,
    Map,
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
            // A pencil, tip at the bottom left.
            p.add(egui::Shape::closed_line(
                vec![
                    at(0.08, 0.92),
                    at(0.14, 0.66),
                    at(0.7, 0.1),
                    at(0.9, 0.3),
                    at(0.34, 0.86),
                ],
                s,
            ));
            line(vec![at(0.6, 0.2), at(0.8, 0.4)]);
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
        Icon::Shape(g) => {
            let box_ = board_core::Rect::from_points(
                board_core::Vec2::new(r.min.x, r.min.y + r.height() * 0.12),
                board_core::Vec2::new(r.max.x, r.max.y - r.height() * 0.12),
            );
            let square = matches!(
                g,
                Geo::Rect
                    | Geo::Ellipse
                    | Geo::Pentagon
                    | Geo::Hexagon
                    | Geo::Octagon
                    | Geo::Star
                    | Geo::Cloud
                    | Geo::Heart
                    | Geo::XBox
                    | Geo::CheckBox
                    | Geo::Triangle
                    | Geo::Diamond
                    | Geo::ArrowLeft
                    | Geo::ArrowRight
                    | Geo::ArrowUp
                    | Geo::ArrowDown
            );
            let box_ = if square {
                board_core::Rect::from_points(
                    board_core::Vec2::new(r.min.x + 1.0, r.min.y + 1.0),
                    board_core::Vec2::new(r.max.x - 1.0, r.max.y - 1.0),
                )
            } else {
                box_
            };
            let to = |v: &board_core::Vec2| Pos2::new(v.x, v.y);
            let pts: Vec<Pos2> = board_core::outline::geo_outline(g, &box_)
                .iter()
                .map(to)
                .collect();
            p.add(egui::Shape::closed_line(pts, s));
            for mark in board_core::outline::geo_marks(g, &box_) {
                line(mark.iter().map(to).collect());
            }
        }
        Icon::Menu => {
            for y in [0.2, 0.5, 0.8] {
                p.circle_filled(at(0.5, y), 1.6, s.color);
            }
        }
        Icon::More => {
            for y in [0.22, 0.5, 0.78] {
                p.circle_filled(at(0.5, y), 1.4, s.color);
            }
        }
        Icon::Trash => {
            line(vec![at(0.1, 0.22), at(0.9, 0.22)]);
            line(vec![
                at(0.38, 0.22),
                at(0.38, 0.08),
                at(0.62, 0.08),
                at(0.62, 0.22),
            ]);
            p.add(egui::Shape::closed_line(
                vec![at(0.2, 0.22), at(0.26, 0.95), at(0.74, 0.95), at(0.8, 0.22)],
                s,
            ));
            line(vec![at(0.42, 0.4), at(0.42, 0.78)]);
            line(vec![at(0.58, 0.4), at(0.58, 0.78)]);
        }
        Icon::Duplicate => {
            p.rect_stroke(
                egui::Rect::from_min_max(at(0.32, 0.32), at(0.95, 0.95)),
                2.0,
                s,
                StrokeKind::Middle,
            );
            line(vec![
                at(0.68, 0.18),
                at(0.68, 0.05),
                at(0.05, 0.05),
                at(0.05, 0.68),
                at(0.18, 0.68),
            ]);
        }
        Icon::ChevronUp => {
            line(vec![at(0.2, 0.65), at(0.5, 0.35), at(0.8, 0.65)]);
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
        Icon::Layers => {
            // Two stacked sheets seen at an angle.
            for dy in [0.0, 0.26] {
                p.add(egui::Shape::closed_line(
                    vec![
                        at(0.5, 0.18 + dy),
                        at(0.92, 0.38 + dy),
                        at(0.5, 0.58 + dy),
                        at(0.08, 0.38 + dy),
                    ],
                    s,
                ));
            }
        }
        Icon::Lock | Icon::Unlock => {
            let body = egui::Rect::from_min_max(at(0.18, 0.45), at(0.82, 0.92));
            p.rect_stroke(body, 2.0, s, egui::StrokeKind::Middle);
            let open = matches!(icon, Icon::Unlock);
            let (cx, top) = (0.5, 0.1);
            let arc: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
                    at(cx + 0.22 * a.cos(), top + 0.2 + 0.2 * a.sin())
                })
                .collect();
            let mut pts = vec![at(0.28, if open { 0.3 } else { 0.45 })];
            pts.extend(arc);
            pts.push(at(0.72, 0.45));
            if open {
                // The shackle swung up and to the left.
                let shift = egui::vec2(-r.width() * 0.0, -r.height() * 0.08);
                pts = pts.into_iter().map(|q| q + shift).collect();
            }
            line(pts);
        }
        Icon::Minus => line(vec![at(0.2, 0.5), at(0.8, 0.5)]),
        Icon::Plus => {
            line(vec![at(0.2, 0.5), at(0.8, 0.5)]);
            line(vec![at(0.5, 0.2), at(0.5, 0.8)]);
        }
        Icon::Fit => {
            // Four corner brackets.
            for (x, y, dx, dy) in [
                (0.12, 0.12, 1.0, 1.0),
                (0.88, 0.12, -1.0, 1.0),
                (0.12, 0.88, 1.0, -1.0),
                (0.88, 0.88, -1.0, -1.0),
            ] {
                line(vec![at(x, y + 0.26 * dy), at(x, y), at(x + 0.26 * dx, y)]);
            }
        }
        Icon::Help => {
            p.circle_stroke(r.center(), r.width() * 0.45, s);
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "?",
                egui::FontId::proportional(r.width() * 0.62),
                s.color,
            );
        }
        Icon::Highlighter => {
            // A chisel-tipped marker, tilted.
            line(vec![
                at(0.2, 0.8),
                at(0.35, 0.95),
                at(0.85, 0.45),
                at(0.7, 0.3),
                at(0.2, 0.8),
            ]);
            line(vec![
                at(0.7, 0.3),
                at(0.78, 0.12),
                at(0.95, 0.28),
                at(0.85, 0.45),
            ]);
            line(vec![at(0.1, 0.95), at(0.28, 0.95)]);
        }
        Icon::Laser => {
            // A pointer dot with rays.
            p.circle_filled(at(0.35, 0.65), r.width() * 0.1, s.color);
            line(vec![at(0.35, 0.65), at(0.85, 0.15)]);
            for (x, y) in [(0.62, 0.62), (0.38, 0.38)] {
                line(vec![at(x, y), at(x + 0.12, y + 0.12)]);
            }
        }
        Icon::Frame => {
            // A hash: the reference's frame icon.
            line(vec![at(0.3, 0.1), at(0.3, 0.9)]);
            line(vec![at(0.7, 0.1), at(0.7, 0.9)]);
            line(vec![at(0.1, 0.3), at(0.9, 0.3)]);
            line(vec![at(0.1, 0.7), at(0.9, 0.7)]);
        }
        Icon::Image => {
            let outer = egui::Rect::from_min_max(at(0.08, 0.15), at(0.92, 0.85));
            p.rect_stroke(outer, 2.0, s, egui::StrokeKind::Middle);
            p.circle_stroke(at(0.68, 0.38), r.width() * 0.08, s);
            line(vec![
                at(0.08, 0.75),
                at(0.38, 0.45),
                at(0.62, 0.7),
                at(0.75, 0.58),
                at(0.92, 0.75),
            ]);
        }
        Icon::Map => {
            let outer = egui::Rect::from_min_max(at(0.08, 0.18), at(0.92, 0.82));
            p.rect_stroke(outer, 2.0, s, egui::StrokeKind::Middle);
            let inner = egui::Rect::from_min_max(at(0.42, 0.38), at(0.76, 0.66));
            p.rect_filled(inner, 1.0, s.color);
        }
    }
}
