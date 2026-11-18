//! The chrome around the canvas, laid out like the reference whiteboard's default editor: the
//! menu zone flush in the top left corner (main menu, board menu, quick actions), the style
//! panel top right, the tool bar bottom centre with its overflow and the tool lock, the
//! navigation flush in the bottom left corner (minimap, zoom, fit, help), and the context menu
//! on the canvas.

use board_core::arrange::Align;
use board_core::{Geo, Rect, Theme, Vec2, svg};
use egui::{Align2, Color32, Popup, RectAlign, RichText, Sense, Stroke};

use super::{Icon, Lang, SaveState, ThemePref, WhiteboardApp, paint_icon};
use crate::editor::Tool;
use crate::platform;

/// Gap between the chrome and the window's edges.
pub const EDGE: f32 = 8.0;
/// Side of a tool bar button.
const TOOL: f32 = 48.0;
/// Height of the minimap.
const MAP_H: f32 = 96.0;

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

/// The "low" background of the zones flush against the window's corners, rounded only on
/// the corner that faces the canvas.
fn corner_zone(ui: &egui::Ui, round: egui::CornerRadius) -> egui::Frame {
    let fill = if ui.visuals().dark_mode {
        Color32::from_rgb(0x1a, 0x1a, 0x1c)
    } else {
        // hsl(204, 16%, 94%)
        Color32::from_rgb(0xec, 0xef, 0xf1)
    };
    egui::Frame::new()
        .fill(fill)
        .inner_margin(egui::Margin::same(4))
        .corner_radius(round)
}

fn round(nw: u8, ne: u8, sw: u8, se: u8) -> egui::CornerRadius {
    egui::CornerRadius { nw, ne, sw, se }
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
        self.tool_bar(ui, area);
        self.nav_zone(ui, area);
        self.context_menu(ui, canvas);
    }

    // ------------------------------------------------------------- top left

    fn menu_zone(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let l = self.lang;
        let accent = self.accent_now(ui);
        egui::Area::new(egui::Id::unique("menu-zone"))
            .fixed_pos(area.min)
            .order(egui::Order::Middle)
            .show(ui.ctx(), |ui| {
                corner_zone(ui, round(0, 0, 0, 11)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let size = egui::vec2(36.0, 36.0);
                        let res = tool_button(ui, Icon::Menu, size, false, true, accent)
                            .on_hover_text(l.t("Menu", "菜单"));
                        Popup::menu(&res)
                            .align(RectAlign::BOTTOM_START)
                            .width(220.0)
                            .show(|ui| self.main_menu(ui));
                        self.board_menu(ui);
                        self.save_note(ui);
                        ui.add_space(4.0);
                        self.quick_actions(ui, accent);
                    });
                });
            });
    }

    /// "Saving…" and the like, only while there is something to say.
    fn save_note(&self, ui: &mut egui::Ui) {
        let l = self.lang;
        let (text, warn) = match self.save {
            SaveState::Idle | SaveState::Saved => return,
            SaveState::Saving => (l.t("Saving…", "保存中…"), false),
            SaveState::Offline => (l.t("Offline, retrying", "离线，重试中"), true),
            SaveState::Conflict => (l.t("Changed elsewhere", "已在别处修改"), true),
        };
        let t = RichText::new(text).small();
        ui.label(if warn {
            t.color(Color32::from_rgb(0xe0, 0x31, 0x31))
        } else {
            t.weak()
        });
        ui.add_space(4.0);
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
            ui.separator();
            self.arrange_items(ui);
        });
        ui.menu_button(l.t("View", "视图"), |ui| {
            self.zoom_items(ui);
            ui.separator();
            if ui
                .checkbox(&mut self.show_map, l.t("Minimap", "缩略图"))
                .changed()
            {
                platform::storage_set("whiteboard.map", if self.show_map { "1" } else { "0" });
            }
        });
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
            ui.separator();
            ui.checkbox(&mut self.editor.tool_lock, l.t("Tool lock", "工具锁定"));
            if ui
                .checkbox(&mut self.editor.snap_mode, l.t("Always snap", "始终吸附"))
                .changed()
            {
                platform::storage_set(
                    "whiteboard.snap",
                    if self.editor.snap_mode { "1" } else { "0" },
                );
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

    /// Group, flip, rotate and lock.
    fn transform_items(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        let n = self.editor.selection.len();
        if item(ui, l.t("Group", "编组"), "⌘ G", n >= 2) {
            self.editor.group_selection();
            ui.close();
        }
        if item(
            ui,
            l.t("Ungroup", "取消编组"),
            "⇧ ⌘ G",
            self.editor.can_ungroup(),
        ) {
            self.editor.ungroup_selection();
            ui.close();
        }
        if let Some(id) = self.editor.single_image()
            && item(ui, l.t("Crop", "裁剪"), "", true)
        {
            self.editor.start_crop(id);
            ui.close();
        }
        if item(ui, l.t("Flip horizontal", "水平翻转"), "⇧ H", n >= 1) {
            self.editor.flip(true);
            ui.close();
        }
        if item(ui, l.t("Flip vertical", "垂直翻转"), "⇧ V", n >= 1) {
            self.editor.flip(false);
            ui.close();
        }
        if item(
            ui,
            l.t("Rotate 90° clockwise", "顺时针旋转 90°"),
            "",
            n >= 1,
        ) {
            self.editor.rotate_by(std::f32::consts::FRAC_PI_2);
            ui.close();
        }
        if item(
            ui,
            l.t("Rotate 90° counter-clockwise", "逆时针旋转 90°"),
            "",
            n >= 1,
        ) {
            self.editor.rotate_by(-std::f32::consts::FRAC_PI_2);
            ui.close();
        }
        if item(ui, l.t("Lock / unlock", "锁定 / 解锁"), "⇧ L", n >= 1) {
            self.editor.toggle_lock();
            ui.close();
        }
        if item(
            ui,
            l.t("Unlock all", "全部解锁"),
            "",
            self.editor.any_locked(),
        ) {
            self.editor.unlock_all();
            ui.close();
        }
    }

    fn reorder_items(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        if item(ui, l.t("Bring to front", "置于顶层"), "]", true) {
            self.editor.reorder(true);
            ui.close();
        }
        if item(ui, l.t("Bring forward", "上移一层"), "⌥ ]", true) {
            self.editor.reorder_step(true);
            ui.close();
        }
        if item(ui, l.t("Send backward", "下移一层"), "⌥ [", true) {
            self.editor.reorder_step(false);
            ui.close();
        }
        if item(ui, l.t("Send to back", "置于底层"), "[", true) {
            self.editor.reorder(false);
            ui.close();
        }
    }

    /// Align, distribute, stack, stretch and reorder, as submenus; each needs enough shapes.
    fn arrange_items(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        let n = self.editor.selection.len();
        ui.add_enabled_ui(n >= 2, |ui| {
            ui.menu_button(l.t("Align", "对齐"), |ui| {
                for (how, en, zh, keys) in [
                    (Align::Left, "Align left", "左对齐", "⌥ A"),
                    (
                        Align::CenterH,
                        "Align centre horizontally",
                        "水平居中",
                        "⌥ H",
                    ),
                    (Align::Right, "Align right", "右对齐", "⌥ D"),
                    (Align::Top, "Align top", "顶对齐", "⌥ W"),
                    (Align::CenterV, "Align centre vertically", "垂直居中", "⌥ V"),
                    (Align::Bottom, "Align bottom", "底对齐", "⌥ S"),
                ] {
                    if item(ui, l.t(en, zh), keys, true) {
                        self.editor.align(how);
                        ui.close();
                    }
                }
            });
        });
        ui.add_enabled_ui(n >= 3, |ui| {
            ui.menu_button(l.t("Distribute", "等距分布"), |ui| {
                if item(ui, l.t("Horizontally", "水平"), "⇧ ⌥ H", true) {
                    self.editor.distribute(true);
                    ui.close();
                }
                if item(ui, l.t("Vertically", "垂直"), "⇧ ⌥ V", true) {
                    self.editor.distribute(false);
                    ui.close();
                }
            });
            ui.menu_button(l.t("Stack", "堆叠"), |ui| {
                if item(ui, l.t("Horizontally", "水平"), "", true) {
                    self.editor.stack(true);
                    ui.close();
                }
                if item(ui, l.t("Vertically", "垂直"), "", true) {
                    self.editor.stack(false);
                    ui.close();
                }
            });
        });
        ui.add_enabled_ui(n >= 2, |ui| {
            ui.menu_button(l.t("Stretch", "拉伸"), |ui| {
                if item(ui, l.t("Horizontally", "水平"), "", true) {
                    self.editor.stretch(true);
                    ui.close();
                }
                if item(ui, l.t("Vertically", "垂直"), "", true) {
                    self.editor.stretch(false);
                    ui.close();
                }
            });
        });
        ui.add_enabled_ui(n >= 1, |ui| {
            ui.menu_button(l.t("Reorder", "排列顺序"), |ui| self.reorder_items(ui));
        });
        ui.separator();
        self.transform_items(ui);
    }

    fn zoom_items(&mut self, ui: &mut egui::Ui) {
        let l = self.lang;
        if item(ui, l.t("Zoom in", "放大"), "⌘ =", true) {
            self.editor.zoom_step(true);
        }
        if item(ui, l.t("Zoom out", "缩小"), "⌘ -", true) {
            self.editor.zoom_step(false);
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
        if ui.button(l.t("PNG, light", "PNG（浅色）")).clicked() {
            self.png_export(Theme::Light);
            ui.close();
        }
        if ui.button(l.t("PNG, dark", "PNG（深色）")).clicked() {
            self.png_export(Theme::Dark);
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

    fn quick_actions(&mut self, ui: &mut egui::Ui, accent: Color32) {
        let l = self.lang;
        let size = egui::vec2(36.0, 36.0);
        let has_sel = !self.editor.selection.is_empty();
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
            .on_hover_text(l.t("Actions", "更多操作"));
        Popup::menu(&more)
            .align(RectAlign::BOTTOM_START)
            .width(200.0)
            .show(|ui| self.arrange_items(ui));
    }

    // ------------------------------------------------------------- bottom centre

    /// Every tool bar entry in the reference order; what does not fit goes to the overflow.
    fn bar_tools() -> Vec<Tool> {
        let mut v = vec![
            Tool::Select,
            Tool::Hand,
            Tool::Pen,
            Tool::Eraser,
            Tool::Arrow,
            Tool::Text,
            Tool::Note,
        ];
        v.push(Tool::Asset);
        v.extend(MORE_GEOS.iter().map(|g| Tool::Geo(*g)));
        v.extend([Tool::Line, Tool::Highlight, Tool::Laser, Tool::Frame]);
        v
    }

    fn tool_tip(&self, tool: Tool) -> (Icon, String) {
        let l = self.lang;
        let (icon, en, zh, key) = match tool {
            Tool::Select => (Icon::Select, "Select", "选择", "V"),
            Tool::Hand => (Icon::Hand, "Hand", "抓手", "H"),
            Tool::Pen => (Icon::Pen, "Draw", "画笔", "D"),
            Tool::Eraser => (Icon::Eraser, "Eraser", "橡皮擦", "E"),
            Tool::Arrow => (Icon::Arrow, "Arrow", "箭头", "A"),
            Tool::Text => (Icon::Text, "Text", "文字", "T"),
            Tool::Note => (Icon::Note, "Note", "便签", "N"),
            Tool::Line => (Icon::Line, "Line", "直线", "L"),
            Tool::Highlight => (Icon::Highlighter, "Highlight", "荧光笔", "⇧ D"),
            Tool::Laser => (Icon::Laser, "Laser", "激光笔", "K"),
            Tool::Frame => (Icon::Frame, "Frame", "框架", "F"),
            Tool::Asset => (Icon::Image, "Image", "图片", "⌘ U"),
            Tool::Geo(g) => (
                Icon::Shape(g),
                geo_name(g, Lang::En),
                geo_name(g, Lang::Zh),
                geo_key(g),
            ),
        };
        let name = l.t(en, zh);
        let tip = if key.is_empty() {
            name.to_owned()
        } else {
            format!("{name} — {key}")
        };
        (icon, tip)
    }

    /// A tool bar click: the image entry opens the file chooser, the rest pick a tool.
    fn use_tool(&mut self, tool: Tool) {
        if tool == Tool::Asset {
            self.choose_image();
        } else {
            self.editor.set_tool(tool);
        }
    }

    fn tool_bar(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let l = self.lang;
        let accent = self.accent_now(ui);
        let ctx = ui.ctx().clone();
        let side = if area.width() < 480.0 { 40.0 } else { TOOL };
        let size = egui::vec2(side, side);
        let all = Self::bar_tools();
        // How many fit beside the lock and the overflow button, leaving room for the
        // navigation zone on wide windows.
        let room = (area.width() - 2.0 * 220.0_f32.min(area.width() * 0.2)) / side - 2.0;
        let shown = (room.floor() as usize).clamp(5, 14).min(all.len());
        let mut bar: Vec<Tool> = all[..shown].to_vec();
        let current = self.editor.tool;
        // A tool picked from the overflow takes the last place on the bar.
        if !bar.contains(&current)
            && all.contains(&current)
            && let Some(last) = bar.last_mut()
        {
            *last = current;
        }
        let rest: Vec<Tool> = all.iter().copied().filter(|t| !bar.contains(t)).collect();
        egui::Area::new(egui::Id::unique("tool-bar"))
            .anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -EDGE))
            .order(egui::Order::Middle)
            .show(&ctx, |ui| {
                panel(ui).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let locked = self.editor.tool_lock;
                        let lock_icon = if locked { Icon::Lock } else { Icon::Unlock };
                        if tool_button(ui, lock_icon, egui::vec2(32.0, side), locked, true, accent)
                            .on_hover_text(format!("{} — Q", l.t("Tool lock", "工具锁定")))
                            .clicked()
                        {
                            self.editor.tool_lock = !locked;
                        }
                        ui.add(egui::Separator::default().vertical().spacing(6.0));
                        for tool in bar {
                            let (icon, tip) = self.tool_tip(tool);
                            if tool_button(ui, icon, size, current == tool, true, accent)
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.use_tool(tool);
                            }
                        }
                        if !rest.is_empty() {
                            let more = tool_button(
                                ui,
                                Icon::ChevronUp,
                                egui::vec2(32.0, side),
                                false,
                                true,
                                accent,
                            )
                            .on_hover_text(l.t("More tools", "更多工具"));
                            Popup::menu(&more)
                                .align(RectAlign::TOP_END)
                                .gap(10.0)
                                .show(|ui| self.overflow(ui, &rest, accent));
                        }
                    });
                });
            });
    }

    /// The tools that did not fit, four to a row.
    fn overflow(&mut self, ui: &mut egui::Ui, rest: &[Tool], accent: Color32) {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        let cell = egui::vec2(TOOL, TOOL);
        for row in rest.chunks(4) {
            ui.horizontal(|ui| {
                for tool in row {
                    let (icon, tip) = self.tool_tip(*tool);
                    if tool_button(ui, icon, cell, self.editor.tool == *tool, true, accent)
                        .on_hover_text(tip)
                        .clicked()
                    {
                        self.use_tool(*tool);
                        ui.close();
                    }
                }
            });
        }
    }

    // ------------------------------------------------------------- bottom left

    fn nav_zone(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let l = self.lang;
        let accent = self.accent_now(ui);
        egui::Area::new(egui::Id::unique("nav-zone"))
            .anchor(Align2::LEFT_BOTTOM, egui::vec2(area.min.x, 0.0))
            .order(egui::Order::Middle)
            .show(ui.ctx(), |ui| {
                corner_zone(ui, round(0, 11, 0, 0)).show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(0.0, 4.0);
                        if self.show_map {
                            self.minimap(ui, egui::vec2(36.0 * 4.0 + 64.0 + 36.0, MAP_H));
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let size = egui::vec2(36.0, 36.0);
                            let map = self.show_map;
                            if tool_button(ui, Icon::Map, size, false, true, accent)
                                .on_hover_text(if map {
                                    l.t("Hide minimap", "隐藏缩略图")
                                } else {
                                    l.t("Show minimap", "显示缩略图")
                                })
                                .clicked()
                            {
                                self.show_map = !map;
                                platform::storage_set(
                                    "whiteboard.map",
                                    if self.show_map { "1" } else { "0" },
                                );
                            }
                            if tool_button(ui, Icon::Minus, size, false, true, accent)
                                .on_hover_text(format!("{} — ⌘ -", l.t("Zoom out", "缩小")))
                                .clicked()
                            {
                                self.editor.zoom_step(false);
                            }
                            let pct = format!("{:.0}%", self.editor.camera.zoom * 100.0);
                            let res = ui
                                .add(
                                    egui::Button::new(RichText::new(pct).size(13.0))
                                        .frame(false)
                                        .min_size(egui::vec2(64.0, 36.0)),
                                )
                                .on_hover_text(l.t("Zoom", "缩放"));
                            Popup::menu(&res)
                                .align(RectAlign::TOP_START)
                                .width(220.0)
                                .show(|ui| self.zoom_items(ui));
                            if tool_button(ui, Icon::Plus, size, false, true, accent)
                                .on_hover_text(format!("{} — ⌘ =", l.t("Zoom in", "放大")))
                                .clicked()
                            {
                                self.editor.zoom_step(true);
                            }
                            let any = !self.editor.doc.shapes.is_empty();
                            if tool_button(ui, Icon::Fit, size, false, any, accent)
                                .on_hover_text(format!(
                                    "{} — ⇧ 1",
                                    l.t("Zoom to fit", "缩放到适合")
                                ))
                                .clicked()
                            {
                                self.editor.fit();
                            }
                            let help = tool_button(ui, Icon::Help, size, false, true, accent)
                                .on_hover_text(l.t("Keyboard shortcuts", "快捷键"));
                            Popup::menu(&help)
                                .align(RectAlign::TOP_START)
                                .gap(10.0)
                                .show(|ui| self.shortcuts(ui));
                        });
                    });
                });
            });
    }

    /// The whole board in a small box, the view as a frame on it; click or drag to move there.
    fn minimap(&mut self, ui: &mut egui::Ui, size: egui::Vec2) {
        let (rect, res) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let p = ui.painter_at(rect);
        let dark = ui.visuals().dark_mode;
        p.rect_filled(
            rect,
            6.0,
            if dark {
                Color32::from_rgb(0x10, 0x10, 0x11)
            } else {
                Color32::from_rgb(0xf9, 0xfa, 0xfb)
            },
        );
        let view = self.editor.view();
        if view.width() <= 0.0 {
            return;
        }
        let seen = Rect::from_points(
            self.editor.to_world(view.min),
            self.editor.to_world(view.max),
        );
        let doc = &self.editor.doc;
        let world = doc
            .shapes
            .iter()
            .map(|s| doc.bounds(s))
            .fold(seen, Rect::union)
            .expand(40.0);
        let inner = rect.shrink(6.0);
        let k = (inner.width() / world.width()).min(inner.height() / world.height());
        let off = inner.center() - egui::vec2(world.center().x, world.center().y) * k;
        let map = |v: Vec2| off + egui::vec2(v.x, v.y) * k;
        let ink = if dark {
            Color32::from_gray(110)
        } else {
            Color32::from_gray(170)
        };
        for s in &doc.shapes {
            let b = doc.bounds(s);
            let r = egui::Rect::from_two_pos(map(b.min), map(b.max));
            let r = egui::Rect::from_center_size(r.center(), r.size().max(egui::vec2(2.0, 2.0)));
            p.rect_filled(r, 1.0, ink);
        }
        let frame = egui::Rect::from_two_pos(map(seen.min), map(seen.max));
        p.rect_stroke(
            frame,
            2.0,
            Stroke::new(1.5, self.accent_now(ui)),
            egui::StrokeKind::Middle,
        );
        if (res.clicked() || res.dragged())
            && let Some(at) = res.interact_pointer_pos()
        {
            let w = (at - off) / k;
            self.editor.center_on(Vec2::new(w.x, w.y));
        }
    }

    fn shortcuts(&self, ui: &mut egui::Ui) {
        let l = self.lang;
        ui.label(RichText::new(l.t("Keyboard shortcuts", "快捷键")).strong());
        ui.add_space(4.0);
        let rows: [(&str, &str, &str); 31] = [
            ("Select", "选择", "V"),
            ("Hand", "抓手", "H / Space"),
            ("Draw", "画笔", "D"),
            ("Eraser", "橡皮擦", "E"),
            ("Arrow", "箭头", "A"),
            ("Text", "文字", "T"),
            ("Note", "便签", "N"),
            ("Rectangle", "矩形", "R"),
            ("Ellipse", "椭圆", "O"),
            ("Last shape", "上次的图形", "G"),
            ("Line", "直线", "L"),
            ("Tool lock", "工具锁定", "Q"),
            (
                "Highlight / laser / frame",
                "荧光笔 / 激光笔 / 框架",
                "⇧ D / K / F",
            ),
            ("Insert image", "插入图片", "⌘ U"),
            ("Crop image", "裁剪图片", "2× click"),
            ("Group / ungroup", "编组 / 取消编组", "⌘ G / ⇧ ⌘ G"),
            ("Flip", "翻转", "⇧ H / ⇧ V"),
            ("Lock", "锁定", "⇧ L"),
            ("Duplicate while moving", "拖动时复制", "⌥ drag"),
            ("Snap while moving", "移动时吸附", "⌘ drag"),
            ("Rotate in 15° steps", "按 15° 旋转", "⇧ rotate"),
            ("Undo / redo", "撤销 / 重做", "⌘ Z / ⇧ ⌘ Z"),
            ("Duplicate", "创建副本", "⌘ D"),
            ("Select all", "全选", "⌘ A"),
            ("Front / back", "置顶 / 置底", "] / ["),
            ("Forward / backward", "上移 / 下移一层", "⌥ ] / ⌥ ["),
            ("Align left … bottom", "左对齐 … 底对齐", "⌥ A D W S"),
            ("Distribute", "等距分布", "⇧ ⌥ H / V"),
            ("Zoom in / out", "放大 / 缩小", "+ / −"),
            ("Zoom to 100% / fit", "100% / 适合", "⇧ 0 / ⇧ 1"),
            ("Zoom to selection", "缩放到选中", "⇧ 2"),
        ];
        egui::Grid::new("shortcuts")
            .num_columns(2)
            .spacing(egui::vec2(24.0, 4.0))
            .show(ui, |ui| {
                for (en, zh, keys) in rows {
                    ui.label(l.t(en, zh));
                    ui.label(RichText::new(keys).weak().monospace());
                    ui.end_row();
                }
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
                self.arrange_items(ui);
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
