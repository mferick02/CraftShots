//! The viewer: one screenshot filling the window, with zoom, copy, show in folder and delete.
//! Always dark, so that the image stands out.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use craftshots_core::Screenshot;
use craftshots_players::album::Area;
use craftshots_players::registry::Mark;
use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Event, FontId, Key, Layout, Mesh, Modifiers, Pos2, Rect,
    RichText, Role, Sense, Shape, Stroke, TextWrapMode, Theme, Ui, UiBuilder, Vec2, ViewportCommand, WidgetInfo,
    pos2, vec2,
};

use crate::common::{file_size, number};
use super::images::{FullImage, Images, State};
use super::style::{self, icon};

const BAR_HEIGHT: f32 = 56.0;
/// Zoom limit: 8 screen pixels per image pixel.
const MAX_SCALE: f32 = 8.0;
/// In fullscreen, the controls hide after this long without moving the mouse.
const HIDE_AFTER: f32 = 2.5;
/// Seconds from one glint over the names that were read to the next.
const GLINT_EVERY: f64 = 3.6;
/// Seconds a glint takes to cross a name.
const GLINT_CROSSING: f64 = 0.9;
/// The names at the right edge get theirs this much later than those at the left one, as if a
/// single light swept the screenshot.
const GLINT_LAG: f64 = 0.5;
/// Whether the names that were read are framed. It is kept from one screenshot to the next.
static MARKS_SHOWN: AtomicBool = AtomicBool::new(true);

pub struct Viewer {
    pub index: usize,
    /// If the screenshots of a player are being viewed, their name.
    pub player: Option<String>,
    path: PathBuf,
    /// 1 = the whole image fits in the window.
    zoom: f32,
    /// Centre of the image relative to the centre of the window.
    offset: Vec2,
    /// The player whose name is pointed at below: their frame stands out.
    pointed: Option<String>,
}

/// What the user asks for from the viewer.
#[derive(Debug, PartialEq)]
pub enum Order {
    Close,
    Delete,
    Copy,
    /// Copy where the file is, as text.
    CopyPath,
    ShowInFolder,
    /// The player whose screenshots are being viewed is not in this one.
    NotPresent,
    /// Open the page of a player who is in the screenshot.
    OpenPlayer(String),
}

impl Viewer {
    pub fn new(index: usize, screenshot: &Screenshot, player: Option<String>) -> Viewer {
        Viewer { index, player, path: screenshot.path.clone(), zoom: 1.0, offset: Vec2::ZERO, pointed: None }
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

    /// `players` are the ones in the visible screenshot, and `marks` where their names were read.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        screenshots: &[Screenshot],
        players: &[String],
        marks: &[Mark],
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
        let settled = ui.input(|i| i.pointer.time_since_last_movement());
        let hidden = is_complete && !ui.rect_contains_pointer(bar) && settled > HIDE_AFTER;
        let mut list = None;
        match full {
            State::Ready(image) => {
                let rect = self.canvas(ui, area, &image);
                if !hidden && MARKS_SHOWN.load(Ordering::Relaxed) {
                    order = self.marks(ui, area, rect, &image, marks).map(Order::OpenPlayer).or(order);
                }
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

        if hidden {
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
        if screenshots[self.index].path == screenshot.path {
            let (clicked, pointed) = player_chips(ui, area, players);
            self.pointed = pointed;
            order = clicked.map(Order::OpenPlayer).or(order);
        }
        let marked = list.as_ref().filter(|_| !marks.is_empty());
        order = self.bar(ui, bar, area, screenshot, screenshots.len(), list.as_ref(), marked.is_some()).or(order);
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

    /// The image, with the wheel to zoom and the mouse to move it. Returns where it is drawn.
    fn canvas(&mut self, ui: &mut Ui, area: Rect, image: &FullImage) -> Rect {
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
        rect
    }

    /// A faint white box over every name that was read, to show why the screenshot counts as
    /// someone's. Now and then a glint crosses them from left to right; the one under the pointer,
    /// or whose player is pointed at below, stands out. Returns the player whose box was clicked.
    fn marks(
        &self,
        ui: &mut Ui,
        area: Rect,
        image_at: Rect,
        image: &FullImage,
        marks: &[Mark],
    ) -> Option<String> {
        let mut clicked = None;
        // Nothing moves while the window is not the one in use: it costs nothing in the background.
        let (time, in_use) = ui.input(|i| (i.time, i.focused));
        let painter = ui.painter_at(area);
        let mut next_glint = f64::INFINITY;
        for (i, mark) in marks.iter().enumerate() {
            let rect = framed(image_at, image.original, &mark.area);
            if !rect.is_positive() || !rect.intersects(area) {
                continue;
            }
            // A click opens the page of the player; dragging from it still moves the image.
            let response = ui.interact(rect, ui.scope_id().with(("mark", i)), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{} was read here", mark.player)));
            let stands_out = response.hovered() || self.pointed.as_deref() == Some(mark.player.as_str());
            // No line around it: only a veil of white, thicker for the one that stands out.
            let veil = Color32::from_white_alpha(if stands_out { 96 } else { 44 });
            painter.rect_filled(rect, CornerRadius::same(MARK_RADIUS), veil);
            if in_use {
                let along = (mark.area.x / image.original[0].max(1) as f32).clamp(0.0, 1.0);
                match glint_at(time, along) {
                    Ok(across) => {
                        painter.add(Shape::mesh(glint(rect, across)));
                        next_glint = 0.0;
                    }
                    Err(wait) => next_glint = next_glint.min(wait),
                }
            }
            let hint = format!("The name of {} was read here. Click for all the screenshots with them.", mark.player);
            if response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked() {
                clicked = Some(mark.player.clone());
            }
        }
        // It is only drawn again while a glint is crossing, and then when the next one is due.
        if next_glint.is_finite() {
            ui.ctx().request_repaint_after_secs(next_glint.max(1.0 / 60.0) as f32);
        }
        clicked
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
        marked: bool,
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
            if marked {
                let shown = MARKS_SHOWN.load(Ordering::Relaxed);
                let (bitmap, hint) = if shown {
                    (icon::MARKS, "Hide the frames around the names that were read")
                } else {
                    (icon::NO_MARKS, "Frame the names that were read")
                };
                if style::icon_button(ui, bitmap, hint).clicked() {
                    MARKS_SHOWN.store(!shown, Ordering::Relaxed);
                }
            }
            if style::icon_button(ui, icon::LINK, "Copy the path of this file").clicked() {
                order = Some(Order::CopyPath);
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

/// How round the corners of the box over a name are.
const MARK_RADIUS: u8 = 4;

/// How far across the box of a name its glint is, from 0 to 1, or the seconds left until the next
/// one starts. `along` is how far right the name is in the screenshot, from 0 to 1.
fn glint_at(time: f64, along: f32) -> Result<f32, f64> {
    let since = (time - GLINT_LAG * along as f64).rem_euclid(GLINT_EVERY);
    if since < GLINT_CROSSING { Ok((since / GLINT_CROSSING) as f32) } else { Err(GLINT_EVERY - since) }
}

/// A band of light leaning to the right, `across` of its way over the box of a name: it comes in
/// from the left and leaves on the right, fading towards both of its sides. It is cut to the box,
/// round corners included.
fn glint(rect: Rect, across: f32) -> Mesh {
    /// How white its middle is, out of 255.
    const BRIGHTEST: f32 = 96.0;
    // It gathers speed and slows down again, so that it neither bursts in nor stops dead.
    let eased = across * across * (3.0 - 2.0 * across);
    let (half, lean) = ((rect.height() * 0.8).max(10.0), rect.height() * 0.45);
    let x = egui::lerp((rect.left() - half - lean)..=(rect.right() + half), eased);
    // Where the middle of the band is at each height: further right the higher up.
    let middle = |y: f32| x + lean * (rect.bottom() - y) / rect.height().max(1.0);
    // Half a pixel in, where the soft edge of the box is already solid.
    let outline = rounded(rect.shrink(0.5), MARK_RADIUS as f32 - 0.5);
    let mut mesh = Mesh::default();
    // Each half of the band on its own: within one, the light changes evenly from side to side.
    for (from, to) in [(-half, 0.0), (0.0, half)] {
        let (top, bottom) = (middle(rect.top()), middle(rect.bottom()));
        let side = vec![
            pos2(top + from, rect.top()),
            pos2(top + to, rect.top()),
            pos2(bottom + to, rect.bottom()),
            pos2(bottom + from, rect.bottom()),
        ];
        let inside = clipped(side, &outline);
        let first = mesh.vertices.len() as u32;
        for point in &inside {
            let light = BRIGHTEST * (1.0 - (point.x - middle(point.y)).abs() / half).clamp(0.0, 1.0);
            mesh.colored_vertex(*point, Color32::from_white_alpha(light as u8));
        }
        for k in 2..inside.len() as u32 {
            mesh.add_triangle(first, first + k - 1, first + k);
        }
    }
    mesh
}

/// The outline of a box with round corners, clockwise from its left side.
fn rounded(rect: Rect, radius: f32) -> Vec<Pos2> {
    /// Straight stretches each corner is made of: at this size no more are told apart.
    const STRETCHES: usize = 6;
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    // The centre of each corner and the quarter turn it starts at: left, top, right and bottom.
    let corners = [
        (pos2(rect.left() + r, rect.top() + r), 2.0),
        (pos2(rect.right() - r, rect.top() + r), 3.0),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 1.0),
    ];
    let mut outline = Vec::with_capacity(4 * (STRETCHES + 1));
    for (centre, quarter) in corners {
        for k in 0..=STRETCHES {
            let angle = (quarter + k as f32 / STRETCHES as f32) * std::f32::consts::FRAC_PI_2;
            outline.push(centre + r * vec2(angle.cos(), angle.sin()));
        }
    }
    outline
}

/// What is left of a shape inside another one that has no dents and whose corners go clockwise.
fn clipped(mut shape: Vec<Pos2>, inside: &[Pos2]) -> Vec<Pos2> {
    for (i, &from) in inside.iter().enumerate() {
        let to = inside[(i + 1) % inside.len()];
        // Positive on the inner side of that stretch of the outline.
        let depth = |p: Pos2| (to.x - from.x) * (p.y - from.y) - (to.y - from.y) * (p.x - from.x);
        let mut kept = Vec::with_capacity(shape.len() + 1);
        for (j, &point) in shape.iter().enumerate() {
            let next = shape[(j + 1) % shape.len()];
            let (here, there) = (depth(point), depth(next));
            if here >= 0.0 {
                kept.push(point);
            }
            if (here >= 0.0) != (there >= 0.0) {
                kept.push(point + (next - point) * (here / (here - there)));
            }
        }
        shape = kept;
    }
    shape
}

/// Where on the screen the box over a text of the image goes: a little apart from the letters,
/// more so the larger they are, and never past the edges of the image.
fn framed(image_at: Rect, original: [u32; 2], area: &Area) -> Rect {
    let scale = image_at.width() / original[0].max(1) as f32;
    let text = Rect::from_min_size(image_at.min + vec2(area.x, area.y) * scale, vec2(area.width, area.height) * scale);
    // A text is eight rows of the font tall, and letters stand on the seventh: only a few reach
    // the last one. A row and a bit apart to the sides and above, and just the bit below, leaves
    // the name in the middle.
    let (row, bit) = (text.height() / 8.0, 3.0);
    let apart = Rect::from_min_max(text.min - Vec2::splat(row + bit), text.max + vec2(row + bit, bit));
    apart.intersect(image_at)
}

/// Keeps the image from leaving the edges: it only moves along the side on which it does not fit.
fn limit_offset(offset: Vec2, image: Vec2, area: Vec2) -> Vec2 {
    let excess = ((image - area) / 2.0).max(Vec2::ZERO);
    offset.clamp(-excess, excess)
}

/// The names of whoever is in the screenshot, over its bottom edge. Returns the one clicked and the
/// one pointed at.
fn player_chips(ui: &mut Ui, area: Rect, players: &[String]) -> (Option<String>, Option<String>) {
    /// In a crowd, the most frequent ones: they come first.
    const MOST: usize = 12;
    const HEIGHT: f32 = 28.0;
    let (mut clicked, mut pointed) = (None, None);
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
        if hovered {
            pointed = Some(name.clone());
        }
        let fill = Color32::from_black_alpha(if hovered { 220 } else { 150 });
        ui.painter().rect_filled(rect, CornerRadius::same(14), fill);
        ui.painter().galley(rect.center() - text.size() / 2.0, text, Color32::WHITE);
        let hint = format!("All the screenshots with {name}");
        if response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked() {
            clicked = Some(name.clone());
        }
        corner.x += size.x + 6.0;
    }
    (clicked, pointed)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_of_a_name_follows_the_image() {
        // A 1920 × 1080 screenshot drawn at half its size, starting at (100, 50).
        let image_at = Rect::from_min_size(pos2(100.0, 50.0), vec2(960.0, 540.0));
        let area = Area { x: 200.0, y: 400.0, width: 120.0, height: 32.0 };
        let frame = framed(image_at, [1920, 1080], &area);
        assert_eq!(frame, Rect::from_min_max(pos2(195.0, 245.0), pos2(265.0, 269.0)));
        // Zoomed in four times and moved: it grows and moves with it.
        let closer = Rect::from_min_size(pos2(-500.0, -300.0), vec2(3840.0, 2160.0));
        let frame = framed(closer, [1920, 1080], &area);
        assert_eq!((frame.min, frame.size()), (pos2(-111.0, 489.0), vec2(262.0, 78.0)));
        // A name that goes past the edge of the screenshot: its box ends with the image.
        let leaving = Area { x: -40.0, ..area };
        let frame = framed(image_at, [1920, 1080], &leaving);
        assert_eq!((frame.left(), frame.right()), (100.0, 145.0));
    }

    #[test]
    fn a_glint_crosses_each_name_now_and_then() {
        let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let across = |time: f64, along: f32| glint_at(time, along).map(f64::from);
        assert!(matches!(across(0.0, 0.0), Ok(a) if close(a, 0.0)));
        assert!(matches!(across(0.45, 0.0), Ok(a) if close(a, 0.5)), "half way across");
        assert!(matches!(across(1.0, 0.0), Err(wait) if close(wait, 2.6)), "then it rests until the next");
        assert!(matches!(across(GLINT_EVERY + 0.45, 0.0), Ok(a) if close(a, 0.5)), "and it comes again");
        // Further right it comes later.
        assert!(matches!(across(0.25, 1.0), Err(wait) if close(wait, 0.25)));
        assert!(matches!(across(0.95, 1.0), Ok(a) if close(a, 0.5)));
    }

    #[test]
    fn the_glint_keeps_to_the_round_corners_of_the_box() {
        let rect = Rect::from_min_size(pos2(100.0, 50.0), vec2(120.0, 30.0));
        let radius = MARK_RADIUS as f32;
        // How far a point is outside the box, round corners and all.
        let outside = |p: Pos2| {
            let centre = rect.shrink(radius);
            let beyond = (p - centre.clamp(p)).length() - radius;
            beyond.max(rect.left() - p.x).max(p.x - rect.right()).max(rect.top() - p.y).max(p.y - rect.bottom())
        };
        let mut lit = 0;
        for step in 0..=40 {
            let mesh = glint(rect, step as f32 / 40.0);
            assert!(mesh.vertices.iter().all(|v| outside(v.pos) < 0.01), "at {step} of 40");
            assert!(mesh.indices.iter().all(|i| (*i as usize) < mesh.vertices.len()));
            lit += mesh.vertices.iter().filter(|v| v.color.a() > 60).count();
        }
        assert!(lit > 40, "and it is there: {lit}");
        // A corner of the box itself is outside: the band cannot be seen there.
        assert!(outside(rect.left_top() + vec2(0.5, 0.5)) > 0.0);
        let at_the_corner = glint(rect, 0.2);
        let near = |p: Pos2| (p - rect.left_top()).length() < 1.2;
        assert!(!at_the_corner.vertices.is_empty() && !at_the_corner.vertices.iter().any(|v| near(v.pos)));
    }

    #[test]
    fn a_shape_is_cut_to_the_inside_of_another() {
        let square = rounded(Rect::from_min_size(pos2(0.0, 0.0), vec2(10.0, 10.0)), 0.0);
        let band = vec![pos2(-5.0, 2.0), pos2(4.0, 2.0), pos2(4.0, 20.0), pos2(-5.0, 20.0)];
        let cut = clipped(band, &square);
        let (mut xs, mut ys): (Vec<f32>, Vec<f32>) = cut.iter().map(|p| (p.x, p.y)).unzip();
        xs.sort_by(f32::total_cmp);
        ys.sort_by(f32::total_cmp);
        assert_eq!((xs[0], xs[xs.len() - 1], ys[0], ys[ys.len() - 1]), (0.0, 4.0, 2.0, 10.0));
        let away = vec![pos2(20.0, 0.0), pos2(30.0, 0.0), pos2(30.0, 5.0)];
        assert!(clipped(away, &square).is_empty());
    }
}
