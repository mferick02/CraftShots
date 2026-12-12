//! Typography, colours and pieces shared by every screen.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Response, RichText, Role, Sense,
    Stroke, StrokeKind, TextStyle, TextWrapMode, Theme, Ui, UiBuilder, Vec2, Visuals, WidgetInfo, WidgetText, vec2,
};

/// Green of the primary buttons and the toggles.
pub const GREEN: Color32 = Color32::from_rgb(46, 125, 50);
const LIGHT_GREEN: Color32 = Color32::from_rgb(102, 187, 106);

const BOLD: &str = "bold";
const ICONS: &str = "icons";

/// Space between the content and the edges of the window.
pub const MARGIN: f32 = 24.0;

/// Icons from the font that comes with Windows (Segoe Fluent Icons or MDL2).
pub mod icon {
    pub const PREVIOUS: &str = "\u{E76B}";
    pub const NEXT: &str = "\u{E76C}";
    pub const BACK: &str = "\u{E72B}";
    pub const CLOSE: &str = "\u{E711}";
    pub const DELETE: &str = "\u{E74D}";
    pub const COPY: &str = "\u{E8C8}";
    pub const LINK: &str = "\u{E71B}";
    pub const FOLDER: &str = "\u{E838}";
    pub const FULLSCREEN: &str = "\u{E740}";
    pub const EXIT_FULLSCREEN: &str = "\u{E73F}";
    pub const ZOOM_IN: &str = "\u{E8A3}";
    pub const ZOOM_OUT: &str = "\u{E71F}";
    pub const MARKS: &str = "\u{E890}";
    pub const NO_MARKS: &str = "\u{ED1A}";
    pub const PHOTO: &str = "\u{E91B}";
    pub const WARNING: &str = "\u{E783}";
}

struct Palette {
    background: Color32,
    surface: Color32,
    border: Color32,
    fov: Color32,
    button: Color32,
    button_hovered: Color32,
    button_pressed: Color32,
    text: Color32,
    dim: Color32,
    error: Color32,
}

const DARK: Palette = Palette {
    background: Color32::from_rgb(19, 20, 22),
    surface: Color32::from_rgb(27, 28, 31),
    border: Color32::from_rgb(43, 45, 49),
    fov: Color32::from_rgb(15, 16, 18),
    button: Color32::from_rgb(38, 40, 44),
    button_hovered: Color32::from_rgb(50, 53, 58),
    button_pressed: Color32::from_rgb(60, 63, 69),
    text: Color32::from_rgb(232, 233, 236),
    dim: Color32::from_rgb(155, 159, 167),
    error: Color32::from_rgb(242, 125, 115),
};

const LIGHT: Palette = Palette {
    background: Color32::from_rgb(247, 248, 249),
    surface: Color32::from_rgb(255, 255, 255),
    border: Color32::from_rgb(226, 228, 232),
    fov: Color32::from_rgb(247, 248, 249),
    button: Color32::from_rgb(241, 242, 244),
    button_hovered: Color32::from_rgb(230, 232, 236),
    button_pressed: Color32::from_rgb(217, 220, 225),
    text: Color32::from_rgb(28, 30, 33),
    dim: Color32::from_rgb(98, 103, 112),
    error: Color32::from_rgb(190, 45, 35),
};

/// Sets up the Windows typography and the light and dark themes.
pub fn prepare(ctx: &egui::Context) {
    ctx.set_fonts(typography());
    ctx.all_styles_mut(|style| {
        style.text_styles.insert(TextStyle::Body, FontId::proportional(14.5));
        style.text_styles.insert(TextStyle::Button, FontId::proportional(14.5));
        style.text_styles.insert(TextStyle::Small, FontId::proportional(12.5));
        style.text_styles.insert(TextStyle::Heading, bold_font(22.0));
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(14.0, 7.0);
        style.spacing.interact_size.y = 32.0;
        style.interaction.selectable_labels = false;
    });
    ctx.set_visuals_of(Theme::Dark, visuals(Visuals::dark(), &DARK));
    ctx.set_visuals_of(Theme::Light, visuals(Visuals::light(), &LIGHT));
}

fn typography() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let windows = std::env::var_os("WINDIR").map(PathBuf::from);
    let dir = windows.unwrap_or_else(|| PathBuf::from("C:\\Windows")).join("Fonts");
    let mut load = |name: &str, files: &[&str]| {
        let bytes = files.iter().find_map(|a| std::fs::read(dir.join(a)).ok())?;
        fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
        Some(name.to_string())
    };
    let normal = load("segoe", &["segoeui.ttf"]);
    let bold = load("segoe-bold", &["seguisb.ttf", "segoeuib.ttf"]);
    let icons = load("segoe-icons", &["SegoeIcons.ttf", "segmdl2.ttf"]);

    let base = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let family = |preferred: [&Option<String>; 2]| {
        preferred.into_iter().flatten().cloned().chain(base.iter().cloned()).collect::<Vec<_>>()
    };
    let families = [
        (FontFamily::Proportional, family([&normal, &None])),
        (FontFamily::Name(BOLD.into()), family([&bold, &normal])),
        (FontFamily::Name(ICONS.into()), family([&icons, &normal])),
    ];
    fonts.families.extend(families);
    fonts
}

fn visuals(mut v: Visuals, p: &Palette) -> Visuals {
    let border = Stroke::new(1.0, p.border);
    let radio = CornerRadius::same(8);
    v.panel_fill = p.background;
    v.window_fill = p.surface;
    v.window_stroke = border;
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = radio;
    v.faint_bg_color = p.surface;
    v.extreme_bg_color = p.fov;
    v.weak_text_color = Some(p.dim);
    v.error_fg_color = p.error;
    v.selection.bg_fill = GREEN.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, p.text);

    v.widgets.noninteractive.bg_stroke = border;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.noninteractive.corner_radius = radio;
    for (w, fill) in [
        (&mut v.widgets.inactive, p.button),
        (&mut v.widgets.hovered, p.button_hovered),
        (&mut v.widgets.active, p.button_pressed),
        (&mut v.widgets.open, p.button_hovered),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = border;
        w.fg_stroke = Stroke::new(1.0, p.text);
        w.corner_radius = radio;
        w.expansion = 0.0;
    }
    v
}

pub fn bold_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD.into()))
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(ICONS.into()))
}

pub fn bold(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(bold_font(size))
}

pub fn dim(ui: &Ui, text: impl Into<String>) -> RichText {
    RichText::new(text).color(ui.visuals().weak_text_color())
}

/// Green that reads well on the background of the current theme.
pub fn text_green(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { LIGHT_GREEN } else { GREEN }
}

/// Box that groups a block of text and controls.
pub fn card_box<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    boxed(ui, 16, content)
}

/// Box for a list of [`row`]s, which bring their own spacing.
pub fn list<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    boxed(ui, 6, |ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 2.0);
        content(ui)
    })
}

fn boxed<R>(ui: &mut Ui, vertical_margin: i8, content: impl FnOnce(&mut Ui) -> R) -> R {
    let visuals = ui.visuals();
    egui::Frame::new()
        .fill(visuals.faint_bg_color)
        .stroke(visuals.widgets.noninteractive.bg_stroke)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(20, vertical_margin))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui)
        })
        .inner
}

/// Centred column with a maximum width, so that on large screens texts and controls do not end up
/// at opposite ends.
pub fn column<R>(ui: &mut Ui, max_width: f32, content: impl FnOnce(&mut Ui) -> R) -> R {
    let free = ui.available_rect_before_wrap();
    let width = (free.width() - MARGIN * 2.0).min(max_width);
    let left = (free.center().x - width / 2.0).round();
    let rect = Rect::from_min_max(egui::pos2(left, free.top()), egui::pos2(left + width, free.bottom()));
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)), content).inner
}

pub fn primary_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).color(Color32::WHITE)).fill(GREEN).stroke(Stroke::new(1.0, GREEN))
}

/// Thin progress bar.
pub fn progress(done: usize, total: usize) -> egui::ProgressBar {
    egui::ProgressBar::new(done as f32 / total.max(1) as f32).desired_height(6.0).fill(GREEN)
}

/// Square button with an icon. `hint` explains it on hover.
pub fn icon_button(ui: &mut Ui, icon: &str, hint: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), hint));
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        if response.hovered() || response.has_focus() {
            ui.painter().rect_filled(rect, CornerRadius::same(8), v.widgets.hovered.bg_fill);
        }
        let color = if response.hovered() { v.text_color() } else { v.text_color().gamma_multiply(0.85) };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, icon_font(16.0), color);
    }
    response.on_hover_text(hint)
}

/// On/off toggle. Changes `value` when clicked.
pub fn toggle(ui: &mut Ui, value: &mut bool, nametag: &str) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *value, nametag));
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool(response.id, *value);
        let v = ui.visuals();
        let off_color = if v.dark_mode { Color32::from_gray(78) } else { Color32::from_gray(186) };
        let background = off_color.lerp_to_gamma(GREEN, t);
        ui.painter().rect_filled(rect, CornerRadius::same(11), background);
        if response.has_focus() {
            let border = Stroke::new(1.5, v.text_color());
            ui.painter().rect_stroke(rect.expand(2.0), CornerRadius::same(13), border, StrokeKind::Middle);
        }
        let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
        ui.painter().circle_filled(Pos2::new(x, rect.center().y), 8.0, Color32::WHITE);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Row with a title and a detail on the left and controls on the right.
pub fn row<R>(
    ui: &mut Ui,
    title: impl Into<WidgetText>,
    detail: impl Into<String>,
    controls: impl FnOnce(&mut Ui) -> R,
) -> R {
    const HEIGHT: f32 = 54.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let mut right = ui.new_child(
        UiBuilder::new().id_salt(rect.top() as i32).max_rect(rect).layout(Layout::right_to_left(Align::Center)),
    );
    let outcome = controls(&mut right);
    let width = (rect.width() - right.min_rect().width() - 20.0).max(40.0);

    let color = ui.visuals().text_color();
    let title = title.into().into_galley(ui, Some(TextWrapMode::Truncate), width, TextStyle::Body);
    let detail = WidgetText::from(dim(ui, detail).small()).into_galley(
        ui,
        Some(TextWrapMode::Truncate),
        width,
        TextStyle::Small,
    );
    let height = title.size().y + detail.size().y;
    let up = egui::pos2(rect.left(), rect.center().y - height / 2.0);
    let below = up + vec2(0.0, title.size().y);
    ui.painter().galley(up, title, color);
    ui.painter().galley(below, detail, color);
    outcome
}

/// Thin line between two rows of a card.
pub fn separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, ui.visuals().widgets.noninteractive.bg_stroke);
}
