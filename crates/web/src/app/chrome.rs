//! The floating chrome around the canvas, laid out like the reference whiteboard: the board and
//! main menu top left, the language and theme switches top right above the style panel, the
//! tool bar bottom centre with its quick actions above it, the zoom menu bottom left, and the
//! context menu on the canvas.

use board_core::{Geo, Theme, svg};
use egui::{Align2, Color32, Popup, RectAlign, RichText, Sense, Stroke};

use super::{Icon, Lang, SaveState, ThemePref, WhiteboardApp, paint_icon};
use crate::editor::Tool;
use crate::platform;

/// Gap between the chrome and the window's edges.
pub const EDGE: f32 = 8.0;
const TOOL: f32 = 40.0;

/// The geo shapes of the tool bar's overflow, four to a row, in the reference order.
const MORE_GEOS: [Geo; 16] = [
    Geo::Rect,
    Geo::Ellipse,
    Geo::Triangle,
    Geo::Diamond,
    Geo::Hexagon,
    Geo::Oval,
    Geo::Rhombus,
    Geo::Star,
    Geo::Cloud,
    Geo::Heart,
    Geo::XBox,
    Geo::CheckBox,
    Geo::ArrowLeft,
    Geo::ArrowUp,
    Geo::ArrowDown,
    Geo::ArrowRight,
];

pub fn geo_name(g: Geo, l: Lang) -> &'static str {
    match g {
        Geo::Rect => l.t("Rectangle", "矩形"),
        Geo::Ellipse => l.t("Ellipse", "椭圆"),
        Geo::Triangle => l.t("Triangle", "三角形"),
        Geo::Diamond => l.t("Diamond", "菱形"),
        Geo::Pentagon => l.t("Pentagon", "五边形"),
        Geo::Hexagon => l.t("Hexagon", "六边形"),
        Geo::Octagon => l.t("Octagon", "八边形"),
        Geo::Star => l.t("Star", "星形"),
        Geo::Rhombus => l.t("Rhombus", "平行四边形"),
        Geo::Rhombus2 => l.t("Rhombus 2", "平行四边形 2"),
        Geo::Oval => l.t("Oval", "胶囊形"),
        Geo::Trapezoid => l.t("Trapezoid", "梯形"),
        Geo::ArrowRight => l.t("Arrow right", "右箭头"),
        Geo::ArrowLeft => l.t("Arrow left", "左箭头"),
        Geo::ArrowUp => l.t("Arrow up", "上箭头"),
        Geo::ArrowDown => l.t("Arrow down", "下箭头"),
        Geo::XBox => l.t("X box", "叉号框"),
        Geo::CheckBox => l.t("Check box", "勾选框"),
        Geo::Cloud => l.t("Cloud", "云朵"),
        Geo::Heart => l.t("Heart", "心形"),
    }
}

fn geo_key(g: Geo) -> &'static str {
    match g {
        Geo::Rect => "R",
        Geo::Ellipse => "O",
        _ => "",
    }
}

/// A frame for a floating panel: the window fill, rounded, with the popup shadow.
pub fn panel(ui: &egui::Ui) -> egui::Frame {
    egui::Frame::popup(ui.style())
        .inner_margin(egui::Margin::same(4))
        .corner_radius(12.0)
}

/// The quieter grey frame of the quick actions and the zoom control.
fn tray(ui: &egui::Ui) -> egui::Frame {
    let fill = if ui.visuals().dark_mode {
        Color32::from_gray(38)
    } else {
        Color32::from_gray(238)
    };
    egui::Frame::new()
        .fill(fill)
        .inner_margin(egui::Margin::same(2))
        .corner_radius(egui::CornerRadius {
            nw: 10,
            ne: 10,
            sw: 0,
            se: 0,
        })
}

/// A square tool button: the accent behind the icon when picked, a grey wash on hover.
fn tool_button(
    ui: &mut egui::Ui,
    icon: Icon,
    size: egui::Vec2,
    picked: bool,
    enabled: bool,
    accent: Color32,
) -> egui::Response {
    let (rect, res) = ui.allocate_exact_size(
        size,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let p = ui.painter();
    let inner = rect.shrink(2.0);
    if picked {
        p.rect_filled(inner, 8.0, accent);
    } else if enabled && res.hovered() {
        p.rect_filled(inner, 8.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let color = if picked {
        Color32::WHITE
    } else if enabled {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color().gamma_multiply(0.6)
    };
    let side = 18.0_f32.min(size.x - 12.0);
    let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(side, side));
    paint_icon(p, icon, icon_rect, Stroke::new(1.5, color));
    res
}

/// A menu entry with its shortcut on the right.
fn item(ui: &mut egui::Ui, text: &str, keys: &str, enabled: bool) -> bool {
    let b = egui::Button::new(text).shortcut_text(RichText::new(keys).weak());
    ui.add_enabled(enabled, b).clicked()
}

impl WhiteboardApp {
    pub(super) fn chrome(&mut self, ui: &mut egui::Ui, area: egui::Rect, canvas: &egui::Response) {
        self.menu_zone(ui, area);
        self.top_right(ui, area);
        self.tool_dock(ui, area);
        self.zoom_zone(ui, area);
        self.context_menu(ui, canvas);
    }

    // ------------------------------------------------------------- top left

    fn menu_zone(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let l = self.lang;
        egui::Area::new(egui::Id::unique("menu-zone"))
            .fixed_pos(area.min + egui::vec2(EDGE, EDGE))
            .order(egui::Order::Middle)
            .show(ui.ctx(), |ui| {
                panel(ui).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let res = tool_button(
                            ui,
                            Icon::Menu,
                            egui::vec2(36.0, 32.0),
                            false,
                            true,
                            self.accent_now(ui),
                        )
                        .on_hover_text(l.t("Menu", "菜单"));
                        Popup::menu(&res)
                            .align(RectAlign::BOTTOM_START)
                            .width(220.0)
                            .show(|ui| self.main_menu(ui));
                        self.board_menu(ui);
                    });
                });
            });
    }

    fn main_menu(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        let has_sel = !self.editor.selection.is_empty();
        let ctx = ui.ctx().clone();
        ui.menu_button(l.t("Edit", "编辑"), |ui| {
            if item(
                ui,
                l.t("Undo", "撤销"),
                "⌘ Z",
                self.editor.history.can_undo(),
            ) {
                self.editor.undo();
            }
            if item(
                ui,
                l.t("Redo", "重做"),
                "⇧ ⌘ Z",
                self.editor.history.can_redo(),
            ) {
                self.editor.redo();
            }
            ui.separator();
            self.edit_items(ui, &ctx, has_sel);
        });
        ui.menu_button(l.t("View", "视图"), |ui| self.zoom_items(ui));
        ui.menu_button(l.t("Export", "导出"), |ui| self.export_items(ui));
        ui.separator();
        ui.menu_button(l.t("Preferences", "偏好设置"), |ui| {
            ui.label(RichText::new(l.t("Color theme", "颜色主题")).small().weak());
            for (pref, en, zh) in [
                (ThemePref::System, "System", "跟随系统"),
                (ThemePref::Light, "Light", "浅色"),
                (ThemePref::Dark, "Dark", "深色"),
            ] {
                if ui.radio(self.theme == pref, l.t(en, zh)).clicked() {
                    self.set_theme(ui.ctx(), pref);
                }
            }
        });
        ui.menu_button(l.t("Language", "语言"), |ui| {
            if ui.radio(self.lang == Lang::En, "English").clicked() {
                self.set_lang(Lang::En);
            }
            if ui.radio(self.lang == Lang::Zh, "简体中文").clicked() {
                self.set_lang(Lang::Zh);
            }
        });
    }

    fn edit_items(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, has_sel: bool) {
        let l = self.lang;
        if item(ui, l.t("Cut", "剪切"), "⌘ X", has_sel) {
            self.editor.cut(ctx);
            ui.close();
        }
        if item(ui, l.t("Copy", "复制"), "⌘ C", has_sel) {
            self.editor.copy_selection(ctx);
            ui.close();
        }
        if item(ui, l.t("Paste", "粘贴"), "⌘ V", self.editor.has_clip()) {
            self.editor.paste_last(ui);
            ui.close();
        }
        if item(ui, l.t("Duplicate", "创建副本"), "⌘ D", has_sel) {
            self.editor.duplicate();
            ui.close();
        }
        if item(ui, l.t("Delete", "删除"), "⌫", has_sel) {
            self.editor.delete_selection();
            ui.close();
        }
        ui.separator();
        if item(
            ui,
            l.t("Select all", "全选"),
            "⌘ A",
            !self.editor.doc.shapes.is_empty(),
        ) {
            self.editor.select_all();
            ui.close();
        }
    }

    fn reorder_items(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        if item(ui, l.t("Bring to front", "置于顶层"), "⇧ ]", true) {
            self.editor.reorder(true);
            ui.close();
        }
        if item(ui, l.t("Bring forward", "上移一层"), "]", true) {
            self.editor.reorder_step(true);
            ui.close();
        }
        if item(ui, l.t("Send backward", "下移一层"), "[", true) {
            self.editor.reorder_step(false);
            ui.close();
        }
        if item(ui, l.t("Send to back", "置于底层"), "⇧ [", true) {
            self.editor.reorder(false);
            ui.close();
        }
    }

    fn zoom_items(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        if item(ui, l.t("Zoom in", "放大"), "⌘ =", true) {
            self.editor.zoom_by(2.0);
        }
        if item(ui, l.t("Zoom out", "缩小"), "⌘ -", true) {
            self.editor.zoom_by(0.5);
        }
        let not_100 = (self.editor.camera.zoom - 1.0).abs() > 1e-3;
        if item(ui, l.t("Zoom to 100%", "缩放到 100%"), "⇧ 0", not_100) {
            self.editor.reset_zoom();
            ui.close();
        }
        if item(
            ui,
            l.t("Zoom to fit", "缩放到适合"),
            "⇧ 1",
            !self.editor.doc.shapes.is_empty(),
        ) {
            self.editor.fit();
            ui.close();
        }
        if item(
            ui,
            l.t("Zoom to selection", "缩放到选中"),
            "⇧ 2",
            !self.editor.selection.is_empty(),
        ) {
            self.editor.zoom_to_selection();
            ui.close();
        }
    }

    fn export_items(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        let name = self
            .current
            .as_ref()
            .map(|c| self.board_name(&c.name).to_owned())
            .unwrap_or_default();
        let theme = if ui.visuals().dark_mode {
            Theme::Dark
        } else {
            Theme::Light
        };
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
    }

    // ------------------------------------------------------------- top right

    /// Save state, 中 / EN and the theme button, in the corner above the style panel.
    fn top_right(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let l = self.lang;
        egui::Area::new(egui::Id::unique("top-right"))
            .anchor(Align2::RIGHT_TOP, egui::vec2(-EDGE, area.min.y + EDGE))
            .order(egui::Order::Middle)
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let (text, warn) = match self.save {
                        SaveState::Idle | SaveState::Saved => ("", false),
                        SaveState::Saving => (l.t("Saving…", "保存中…"), false),
                        SaveState::Offline => (l.t("Offline, retrying", "离线，重试中"), true),
                        SaveState::Conflict => (l.t("Changed elsewhere", "已在别处修改"), true),
                    };
                    if !text.is_empty() {
                        let mut t = RichText::new(text).small();
                        t = if warn {
                            t.color(Color32::from_rgb(0xe0, 0x31, 0x31))
                        } else {
                            t.weak()
                        };
                        ui.label(t);
                        ui.add_space(6.0);
                    }
                    panel(ui).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            for (lang, label) in [(Lang::Zh, "中"), (Lang::En, "EN")] {
                                let on = self.lang == lang;
                                let (rect, res) =
                                    ui.allocate_exact_size(egui::vec2(32.0, 32.0), Sense::click());
                                if on {
                                    ui.painter().rect_filled(
                                        rect.shrink(2.0),
                                        8.0,
                                        ui.visuals().widgets.hovered.weak_bg_fill,
                                    );
                                }
                                let color = if on {
                                    ui.visuals().strong_text_color()
                                } else {
                                    ui.visuals().weak_text_color()
                                };
                                ui.painter().text(
                                    rect.center(),
                                    Align2::CENTER_CENTER,
                                    label,
                                    egui::FontId::proportional(13.0),
                                    color,
                                );
                                if res.clicked() {
                                    self.set_lang(lang);
                                }
                            }
                            self.theme_button(ui);
                        });
                    });
                });
            });
    }

    // ------------------------------------------------------------- bottom

    fn tool_dock(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let l = self.lang;
        let accent = self.accent_now(ui);
        let ctx = ui.ctx().clone();
        let geo = self.last_geo;
        let tools: [(Tool, Icon, &str, &str, &str); 8] = [
            (Tool::Select, Icon::Select, "Select", "选择", "V"),
            (Tool::Hand, Icon::Hand, "Hand", "抓手", "H"),
            (Tool::Pen, Icon::Pen, "Draw", "画笔", "D"),
            (Tool::Eraser, Icon::Eraser, "Eraser", "橡皮擦", "E"),
            (Tool::Arrow, Icon::Arrow, "Arrow", "箭头", "A"),
            (Tool::Text, Icon::Text, "Text", "文字", "T"),
            (Tool::Note, Icon::Note, "Note", "便签", "N"),
            (Tool::Geo(geo), Icon::Shape(geo), "", "", ""),
        ];
        let narrow = area.width() < 480.0;
        let size = if narrow {
            egui::vec2(36.0, 40.0)
        } else {
            egui::vec2(TOOL, TOOL)
        };
        let resp = egui::Area::new(egui::Id::unique("tool-dock"))
            .anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -EDGE))
            .order(egui::Order::Middle)
            .show(&ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                    self.quick_actions(ui, accent);
                    panel(ui).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            for (tool, icon, en, zh, key) in tools {
                                let (en, zh, key) = match tool {
                                    Tool::Geo(g) => {
                                        (geo_name(g, Lang::En), geo_name(g, Lang::Zh), geo_key(g))
                                    }
                                    _ => (en, zh, key),
                                };
                                let tip = if key.is_empty() {
                                    l.t(en, zh).to_owned()
                                } else {
                                    format!("{} — {key}", l.t(en, zh))
                                };
                                if tool_button(
                                    ui,
                                    icon,
                                    size,
                                    self.editor.tool == tool,
                                    true,
                                    accent,
                                )
                                .on_hover_text(tip)
                                .clicked()
                                {
                                    self.editor.set_tool(tool);
                                }
                            }
                            let more = tool_button(
                                ui,
                                Icon::ChevronUp,
                                egui::vec2(size.x, size.y),
                                false,
                                true,
                                accent,
                            )
                            .on_hover_text(l.t("More", "更多"));
                            Popup::menu(&more)
                                .align(RectAlign::TOP_END)
                                .gap(8.0)
                                .show(|ui| self.more_tools(ui, accent));
                        });
                    });
                });
            });
        let _ = resp;
    }

    fn more_tools(&mut self, ui: &mut egui::Ui, accent: Color32) {
        let l = self.lang;
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        let cell = egui::vec2(38.0, 36.0);
        for row in MORE_GEOS.chunks(4) {
            ui.horizontal(|ui| {
                for g in row {
                    let tool = Tool::Geo(*g);
                    let key = geo_key(*g);
                    let tip = if key.is_empty() {
                        geo_name(*g, l).to_owned()
                    } else {
                        format!("{} — {key}", geo_name(*g, l))
                    };
                    if tool_button(
                        ui,
                        Icon::Shape(*g),
                        cell,
                        self.editor.tool == tool,
                        true,
                        accent,
                    )
                    .on_hover_text(tip)
                    .clicked()
                    {
                        self.last_geo = *g;
                        self.editor.set_tool(tool);
                        ui.close();
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            if tool_button(
                ui,
                Icon::Line,
                cell,
                self.editor.tool == Tool::Line,
                true,
                accent,
            )
            .on_hover_text(format!("{} — L", l.t("Line", "直线")))
            .clicked()
            {
                self.editor.set_tool(Tool::Line);
                ui.close();
            }
        });
    }

    fn quick_actions(&mut self, ui: &mut egui::Ui, accent: Color32) {
        let l = self.lang;
        let size = egui::vec2(36.0, 32.0);
        let has_sel = !self.editor.selection.is_empty();
        tray(ui).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let undo = self.editor.history.can_undo();
                if tool_button(ui, Icon::Undo, size, false, undo, accent)
                    .on_hover_text(format!("{} — ⌘ Z", l.t("Undo", "撤销")))
                    .clicked()
                {
                    self.editor.undo();
                }
                let redo = self.editor.history.can_redo();
                if tool_button(ui, Icon::Redo, size, false, redo, accent)
                    .on_hover_text(format!("{} — ⇧ ⌘ Z", l.t("Redo", "重做")))
                    .clicked()
                {
                    self.editor.redo();
                }
                if tool_button(ui, Icon::Trash, size, false, has_sel, accent)
                    .on_hover_text(format!("{} — ⌫", l.t("Delete", "删除")))
                    .clicked()
                {
                    self.editor.delete_selection();
                }
                if tool_button(ui, Icon::Duplicate, size, false, has_sel, accent)
                    .on_hover_text(format!("{} — ⌘ D", l.t("Duplicate", "创建副本")))
                    .clicked()
                {
                    self.editor.duplicate();
                }
                let more = tool_button(ui, Icon::More, size, false, has_sel, accent)
                    .on_hover_text(l.t("More actions", "更多操作"));
                Popup::menu(&more)
                    .align(RectAlign::TOP)
                    .gap(6.0)
                    .show(|ui| self.reorder_items(ui));
            });
        });
    }

    fn zoom_zone(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let _ = area;
        egui::Area::new(egui::Id::unique("zoom-zone"))
            .anchor(Align2::LEFT_BOTTOM, egui::vec2(0.0, 0.0))
            .order(egui::Order::Middle)
            .show(ui.ctx(), |ui| {
                let fill = if ui.visuals().dark_mode {
                    Color32::from_gray(38)
                } else {
                    Color32::from_gray(238)
                };
                egui::Frame::new()
                    .fill(fill)
                    .inner_margin(egui::Margin::same(4))
                    .corner_radius(egui::CornerRadius {
                        nw: 0,
                        ne: 10,
                        sw: 0,
                        se: 0,
                    })
                    .show(ui, |ui| {
                        let pct = format!("{:.0}%", self.editor.camera.zoom * 100.0);
                        let res = ui.add(
                            egui::Button::new(RichText::new(pct).size(13.0))
                                .frame(false)
                                .min_size(egui::vec2(64.0, 28.0)),
                        );
                        Popup::menu(&res)
                            .align(RectAlign::TOP_START)
                            .width(220.0)
                            .show(|ui| self.zoom_items(ui));
                    });
            });
    }

    // ------------------------------------------------------------- canvas

    fn context_menu(&mut self, ui: &mut egui::Ui, canvas: &egui::Response) {
        if canvas.secondary_clicked()
            && let Some(p) = canvas.interact_pointer_pos()
        {
            self.editor.context_select(p);
        }
        let l = self.lang;
        let ctx = ui.ctx().clone();
        Popup::context_menu(canvas).width(220.0).show(|ui| {
            let has_sel = !self.editor.selection.is_empty();
            if has_sel {
                ui.menu_button(l.t("Reorder", "排列顺序"), |ui| self.reorder_items(ui));
                ui.separator();
            }
            self.edit_items(ui, &ctx, has_sel);
            if has_sel {
                ui.separator();
                ui.menu_button(l.t("Copy as", "复制为"), |ui| {
                    if ui.button("SVG").clicked() {
                        let theme = if ui.visuals().dark_mode {
                            Theme::Dark
                        } else {
                            Theme::Light
                        };
                        let doc = self.editor.selection_doc();
                        ui.ctx().copy_text(svg::export(&doc, theme));
                        ui.close();
                    }
                });
            }
            ui.separator();
            ui.menu_button(l.t("Export", "导出"), |ui| self.export_items(ui));
        });
    }
}
