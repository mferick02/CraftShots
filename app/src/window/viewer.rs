//! The viewer: one screenshot filling the window, with zoom, copy, show in folder and delete.
//! Always dark, so that the image stands out.

use std::path::PathBuf;

use craftshots_core::Screenshot;
use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Event, FontId, Key, Layout, Modifiers, Rect, RichText, Role,
    Sense, Stroke, TextWrapMode, Theme, Ui, UiBuilder, Vec2, ViewportCommand, WidgetInfo, pos2, vec2,
};

use crate::common::{file_size, number};
use super::images::{FullImage, Images, State};
use super::style::{self, icon};

const BAR_HEIGHT: f32 = 56.0;
/// Zoom limit: 8 screen pixels per image pixel.
const MAX_SCALE: f32 = 8.0;
/// In fullscreen, the controls hide after this long without moving the mouse.
const HIDE_AFTER: f32 = 2.5;

pub struct Viewer {
    pub index: usize,
    /// If the screenshots of a player are being viewed, their name.
    pub player: Option<String>,
    path: PathBuf,
    /// 1 = the whole image fits in the window.
    zoom: f32,
    /// Centre of the image relative to the centre of the window.
    offset: Vec2,
}

/// What the user asks for from the viewer.
#[derive(Debug, PartialEq)]
pub enum Order {
    Close,
    Delete,
    Copy,
    ShowInFolder,
    /// The player whose screenshots are being viewed is not in this one.
    NotPresent,
    /// Open the page of a player who is in the screenshot.
    OpenPlayer(String),
}

impl Viewer {
    pub fn new(index: usize, screenshot: &Screenshot, player: Option<String>) -> Viewer {
        Viewer { index, player, path: screenshot.path.clone(), zoom: 1.0, offset: Vec2::ZERO }
    }

    /// Moves to another screenshot, without leaving the list.
    pub fn go_to(&mut self, index: usize, screenshots: &[Screenshot]) {
        if let Some(screenshot) = screenshots.get(index) {
            if screenshot.path != self.path {
                *self = Viewer::new(index, screenshot, self.player.take());
            }
            self.index = index;
        }
    }

    /// The list changed: stays on the same screenshot or, if it is gone, on the one that takes its
    /// place. Returns `false` if there are none left.
    pub fn readjust(&mut self, screenshots: &[Screenshot]) -> bool {
        if screenshots.is_empty() {
            return false;
        }
        let same_one = screenshots.iter().position(|c| c.path == self.path);
        self.go_to(same_one.unwrap_or(self.index.min(screenshots.len() - 1)), screenshots);
        true
    }

    /// `players` are the ones in the visible screenshot.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        screenshots: &[Screenshot],
        players: &[String],
        images: &mut Images,
    ) -> Option<Order> {
        ui.set_style(ui.ctx().style_of(Theme::Dark));
        let is_complete = is_fullscreen(ui.ctx());
        let mut order = self.keyboard(ui, screenshots);

        let screenshot = &screenshots[self.index];
        let total = ui.max_rect();
        ui.painter().rect_filled(total, CornerRadius::ZERO, Color32::from_rgb(12, 13, 14));
        let bar = Rect::from_min_size(total.min, vec2(total.width(), BAR_HEIGHT));
        let area = if is_complete { total } else { Rect::from_min_max(bar.left_bottom(), total.max) };

        let full = images.full(screenshot);
        // The neighbours load in advance so that moving between them is immediate.
        for neighbor in [Some(self.index + 1), self.index.checked_sub(1)].into_iter().flatten() {
            if let Some(c) = screenshots.get(neighbor) {
                images.full(c);
            }
        }
        let mut list = None;
        match full {
            State::Ready(image) => {
                self.canvas(ui, area, &image);
                list = Some(image);
            }
            State::Loading => match images.ready_thumbnail(screenshot) {
                Some(preview) => {
                    let size = preview.resolution_vec2();
                    let scale = (area.width() / size.x).min(area.height() / size.y);
                    let rect = Rect::from_center_size(area.center(), size * scale);
                    ui.painter().image(preview.id(), rect, UV, Color32::WHITE);
                }
                None => {
                    ui.put(Rect::from_center_size(area.center(), Vec2::splat(32.0)), egui::Spinner::new().size(32.0));
                }
            },
            State::Broken => {
                let text = "This image cannot be opened";
                let color = ui.visuals().weak_text_color();
                ui.painter().text(area.center(), Align2::CENTER_CENTER, text, FontId::proportional(16.0), color);
            }
        }

        let settled = ui.input(|i| i.pointer.time_since_last_movement());
        let over_bar = ui.rect_contains_pointer(bar);
        if is_complete && !over_bar && settled > HIDE_AFTER {
            ui.ctx().set_cursor_icon(CursorIcon::None);
            return order;
        }
        if is_complete {
            ui.ctx().request_repaint_after_secs((HIDE_AFTER - settled).max(0.05));
        }
        if self.index > 0 && arrow(ui, area, Align::Min) {
            self.go_to(self.index - 1, screenshots);
        }
        if self.index + 1 < screenshots.len() && arrow(ui, area, Align::Max) {
            self.go_to(self.index + 1, screenshots);
        }
        // They are those of the screenshot that was visible, not of the one just moved to.
        if screenshots[self.index].path == screenshot.path
            && let Some(player) = player_chips(ui, area, players)
        {
            order = Some(Order::OpenPlayer(player));
        }
        order = self.bar(ui, bar, area, screenshot, screenshots.len(), list.as_ref()).or(order);
        order
    }

    fn keyboard(&mut self, ui: &Ui, screenshots: &[Screenshot]) -> Option<Order> {
        let (previous, next, delete, copy, close) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                fresh_press(i, Key::Delete),
                i.events.iter().any(|e| matches!(e, Event::Copy)),
                fresh_press(i, Key::Escape),
            )
        });
        if previous {
            self.go_to(self.index.saturating_sub(1), screenshots);
        }
        if next {
            self.go_to(self.index + 1, screenshots);
        }
        if close && is_fullscreen(ui.ctx()) {
            toggle_fullscreen(ui.ctx());
            return None;
        }
        if delete {
            Some(Order::Delete)
        } else if copy {
            Some(Order::Copy)
        } else if close {
            Some(Order::Close)
        } else {
            None
        }
    }

    /// The image, with the wheel to zoom and the mouse to move it.
    fn canvas(&mut self, ui: &mut Ui, area: Rect, image: &FullImage) {
        let response = ui.interact(area, ui.scope_id().with("canvas"), Sense::click_and_drag());
        let pointer = response.hover_pos().map_or(Vec2::ZERO, |p| p - area.center());
        if response.hovered() {
            let wheel = ui.input(|i| i.smooth_scroll_delta().y / 240.0 + i.zoom_delta().ln());
            if wheel != 0.0 {
                self.zoom_by(wheel.exp(), pointer, area, image, ui.pixels_per_point());
            }
        }
        if response.double_clicked() {
            let factor = if self.zoom > 1.0 {
                1.0 / self.zoom
            } else {
                // To its real size; if it is already shown that large, to twice that.
                (1.0 / self.scale(area, image, ui.pixels_per_point())).max(2.0)
            };
            self.zoom_by(factor, pointer, area, image, ui.pixels_per_point());
        }
        if self.zoom > 1.0 {
            let cursor = if response.dragged() { CursorIcon::Grabbing } else { CursorIcon::Grab };
            let over = response.hovered() || response.dragged();
            ui.ctx().set_cursor_icon(if over { cursor } else { CursorIcon::Default });
            self.offset += response.drag_delta();
        }
        let size = fitted(area, image) * self.zoom;
        self.offset = limit_offset(self.offset, size, area.size());
        let rect = Rect::from_center_size(area.center() + self.offset, size);
        ui.painter_at(area).image(image.texture.id(), rect, UV, Color32::WHITE);
    }

    /// Multiplies the zoom keeping still the point of the image under `anchor` (measured from the
    /// centre of the area).
    fn zoom_by(&mut self, factor: f32, anchor: Vec2, area: Rect, image: &FullImage, ppp: f32) {
        let maximum = (self.zoom * MAX_SCALE / self.scale(area, image, ppp)).max(1.0);
        let fresh = (self.zoom * factor).clamp(1.0, maximum);
        self.offset = anchor - (anchor - self.offset) * (fresh / self.zoom);
        self.zoom = fresh;
    }

    /// Screen pixels per image pixel.
    fn scale(&self, area: Rect, image: &FullImage, ppp: f32) -> f32 {
        fitted(area, image).x * self.zoom * ppp / image.original[0].max(1) as f32
    }

    fn bar(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        area: Rect,
        screenshot: &Screenshot,
        total: usize,
        image: Option<&FullImage>,
    ) -> Option<Order> {
        let mut order = None;
        let is_complete = is_fullscreen(ui.ctx());
        // On top of the image, so that clicks on the bar do not move it.
        ui.interact(bar, ui.scope_id().with("bar"), Sense::click_and_drag());
        let background = if is_complete { Color32::from_black_alpha(190) } else { ui.visuals().panel_fill };
        ui.painter().rect_filled(bar, CornerRadius::ZERO, background);

        let inside = bar.shrink2(vec2(12.0, 0.0));
        let mut right =
            ui.new_child(UiBuilder::new().max_rect(inside).layout(Layout::right_to_left(Align::Center)));
        {
            let ui = &mut right;
            ui.spacing_mut().item_spacing.x = 4.0;
            let red = ui.visuals().error_fg_color;
            let delete = egui::Button::new((
                RichText::new(icon::DELETE).font(style::icon_font(15.0)).color(red),
                RichText::new("Delete").color(red),
            ))
            .fill(red.gamma_multiply(0.14))
            .stroke(Stroke::NONE);
            if ui.add(delete).on_hover_text("Move to the recycle bin (Del)").clicked() {
                order = Some(Order::Delete);
            }
            if let Some(player) = &self.player {
                let hint = format!("Stops counting this screenshot as one of {player}'s; the file is left alone.");
                if ui.button(format!("{player} isn't here")).on_hover_text(hint).clicked() {
                    order = Some(Order::NotPresent);
                }
            }
            ui.add_space(8.0);
            let (bitmap, hint) = if is_complete {
                (icon::EXIT_FULLSCREEN, "Exit fullscreen (F11)")
            } else {
                (icon::FULLSCREEN, "Fullscreen (F11)")
            };
            if style::icon_button(ui, bitmap, hint).clicked() {
                toggle_fullscreen(ui.ctx());
            }
            if style::icon_button(ui, icon::FOLDER, "Show in folder").clicked() {
                order = Some(Order::ShowInFolder);
            }
            if let Some(image) = image {
                if style::icon_button(ui, icon::COPY, "Copy image (Ctrl+C)").clicked() {
                    order = Some(Order::Copy);
                }
                ui.add_space(8.0);
                let ppp = ui.pixels_per_point();
                if style::icon_button(ui, icon::ZOOM_IN, "Zoom in (mouse wheel)").clicked() {
                    self.zoom_by(1.5, Vec2::ZERO, area, image, ppp);
                }
                let percent = format!("{:.0} %", self.scale(area, image, ppp) * 100.0);
                ui.add_sized(vec2(48.0, 20.0), egui::Label::new(style::dim(ui, percent).small()));
                if style::icon_button(ui, icon::ZOOM_OUT, "Zoom out (mouse wheel)").clicked() {
                    self.zoom_by(1.0 / 1.5, Vec2::ZERO, area, image, ppp);
                }
            }
        }

        let limit = right.min_rect().left() - 16.0;
        let gap = Rect::from_min_max(inside.min, pos2(limit.max(inside.left() + 60.0), inside.bottom()));
        let mut left = ui.new_child(UiBuilder::new().max_rect(gap).layout(Layout::left_to_right(Align::Center)));
        if style::icon_button(&mut left, icon::BACK, "Back to the gallery (Esc)").clicked() {
            order = Some(Order::Close);
        }
        let mut data = vec![format!("{} of {}", number(self.index + 1), number(total)), file_size(screenshot.size)];
        if let Some(image) = image {
            data.insert(1, format!("{} × {}", image.original[0], image.original[1]));
        }
        let x = left.min_rect().right() + 10.0;
        let width = (gap.right() - x).max(0.0);
        let line = |text: RichText, y: f32| {
            let galera = egui::WidgetText::from(text).into_galley(
                &left,
                Some(TextWrapMode::Truncate),
                width,
                egui::TextStyle::Body,
            );
            let up = pos2(x, bar.center().y + y - galera.size().y / 2.0);
            left.painter().galley(up, galera, left.visuals().text_color());
        };
        line(style::bold(screenshot.long_date(), 14.5), -9.0);
        line(style::dim(&left, format!("{}  ·  {}", data.join("  ·  "), screenshot.name)).small(), 10.0);
        order
    }
}

const UV: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

/// Size at which the whole image just fits in the area.
fn fitted(area: Rect, image: &FullImage) -> Vec2 {
    let size = vec2(image.original[0].max(1) as f32, image.original[1].max(1) as f32);
    size * (area.width() / size.x).min(area.height() / size.y)
}

/// Keeps the image from leaving the edges: it only moves along the side on which it does not fit.
fn limit_offset(offset: Vec2, image: Vec2, area: Vec2) -> Vec2 {
    let excess = ((image - area) / 2.0).max(Vec2::ZERO);
    offset.clamp(-excess, excess)
}

/// The names of whoever is in the screenshot, over its bottom edge. Returns the one clicked.
fn player_chips(ui: &mut Ui, area: Rect, players: &[String]) -> Option<String> {
    /// In a crowd, the most frequent ones: they come first.
    const MOST: usize = 12;
    const HEIGHT: f32 = 28.0;
    let mut clicked = None;
    let mut corner = pos2(area.left() + 16.0, area.bottom() - 16.0 - HEIGHT);
    for name in players.iter().take(MOST) {
        let text = ui.painter().layout_no_wrap(name.clone(), FontId::proportional(13.5), Color32::WHITE);
        let size = vec2(text.size().x + 24.0, HEIGHT);
        if corner.x + size.x > area.right() - 16.0 && corner.x > area.left() + 16.0 {
            corner = pos2(area.left() + 16.0, corner.y - HEIGHT - 6.0);
        }
        let rect = Rect::from_min_size(corner, size);
        let response = ui.interact(rect, ui.scope_id().with(("player", name)), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        let hovered = response.hovered() || response.has_focus();
        let fill = Color32::from_black_alpha(if hovered { 220 } else { 150 });
        ui.painter().rect_filled(rect, CornerRadius::same(14), fill);
        ui.painter().galley(rect.center() - text.size() / 2.0, text, Color32::WHITE);
        let hint = format!("All the screenshots with {name}");
        if response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked() {
            clicked = Some(name.clone());
        }
        corner.x += size.x + 6.0;
    }
    clicked
}

/// Round button to change screenshot, on the left or right edge.
fn arrow(ui: &mut Ui, area: Rect, side: Align) -> bool {
    let (x, bitmap, hint) = match side {
        Align::Min => (area.left() + 36.0, icon::PREVIOUS, "Previous (←)"),
        _ => (area.right() - 36.0, icon::NEXT, "Next (→)"),
    };
    let rect = Rect::from_center_size(pos2(x, area.center().y), Vec2::splat(44.0));
    let response = ui.interact(rect, ui.scope_id().with(hint), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, hint));
    let hovered = response.hovered() || response.has_focus();
    ui.painter().circle_filled(rect.center(), 22.0, Color32::from_black_alpha(if hovered { 200 } else { 110 }));
    let color = if hovered { Color32::WHITE } else { Color32::from_white_alpha(200) };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, bitmap, style::icon_font(16.0), color);
    response.on_hover_text(hint).clicked()
}

/// The key was just pressed: holding it down does not count, so that deleting or closing does not
/// repeat on its own.
pub fn fresh_press(input: &egui::InputState, pressed_key: Key) -> bool {
    input.events.iter().any(|e| {
        matches!(e, Event::Key { key, pressed: true, repeat: false, modifiers, .. }
            if *key == pressed_key && *modifiers == Modifiers::NONE)
    })
}

pub fn is_fullscreen(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().fullscreen.unwrap_or(false))
}

pub fn toggle_fullscreen(ctx: &egui::Context) {
    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!is_fullscreen(ctx)));
}
