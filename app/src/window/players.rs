//! The “Players” tab: everyone found in the screenshots, from the most to the least frequent.
//!
//! It has two screens: the list, with a search box, and the page of one player, with their skins
//! and their screenshots. Nothing is asked: everything comes from what was read. What is wrong can
//! be removed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use craftshots_core::{Environment, Screenshot};
use craftshots_players::album::Album;
use craftshots_players::analysis::store_skin;
use craftshots_players::registry::{Player, Registry};
use eframe::egui;
use egui::epaint::RectShape;
use egui::{
    Align, Align2, Color32, ColorImage, CornerRadius, CursorIcon, FontId, Key, Layout, Rect, RichText, Role, Sense,
    Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use image::RgbaImage;

use crate::common::{number, screenshots as count_text};
use super::Action;
use super::analyzer::{Analysis, Phase, Progress};
use super::gallery::Gallery;
use super::images::Images;
use super::style::{self, MARGIN, bold, column, dim, icon};

const RADIUS: CornerRadius = CornerRadius::same(8);
/// While screenshots are being looked at, the list changes at most this often.
const REFRESH_INTERVAL: Duration = Duration::from_secs(1);
const CARD_HEIGHT: f32 = 92.0;
const CARD_GAP: f32 = 12.0;

/// The face and the body of a skin, ready to be drawn.
#[derive(Clone)]
struct Portrait {
    face: TextureHandle,
    body: TextureHandle,
}

pub struct Players {
    pub analysis: Analysis,
    registry: Registry,
    /// The version of the album `registry` comes from, and when it was worked out.
    version: u64,
    refreshed_at: Option<Instant>,
    /// What is written in the search box.
    search: String,
    /// The player whose page is open.
    pub opened: Option<String>,
    /// Their screenshots.
    pub screenshots: Vec<Screenshot>,
    pub gallery: Gallery,
    portraits: HashMap<String, Option<Portrait>>,
    show_hidden: bool,
}

/// What this tab asks the window for.
pub enum TabRequest {
    /// Open in the viewer the screenshot with that number, out of those of the open player.
    View(usize),
    Announce(String),
}

impl Players {
    pub fn new(ctx: &egui::Context, env: Environment, dir: PathBuf) -> Players {
        Players {
            analysis: Analysis::new(ctx, env, dir),
            registry: Registry::default(),
            version: 0,
            refreshed_at: None,
            search: String::new(),
            opened: None,
            screenshots: Vec::new(),
            gallery: Gallery::default(),
            portraits: HashMap::new(),
            show_hidden: false,
        }
    }

    /// The screenshots folder changed.
    pub fn set_screenshots(&mut self, screenshots: &[Screenshot]) {
        self.analysis.set_screenshots(screenshots);
        self.refreshed_at = None;
    }

    /// Works out again what is shown if something changed. Returns whether it did.
    pub fn refresh(&mut self, all: &[Screenshot]) -> bool {
        let version = self.analysis.version();
        if version == self.version {
            return false;
        }
        let left = self.refreshed_at.and_then(|t| REFRESH_INTERVAL.checked_sub(t.elapsed()));
        if let Some(left) = left {
            self.analysis.look_again_in(left);
            return false;
        }
        self.registry = self.analysis.registry();
        self.version = version;
        self.refreshed_at = Some(Instant::now());
        if let Some(player) = &self.opened {
            let theirs = self.registry.player(player).map(|p| &p.screenshots);
            let is_theirs = |c: &&Screenshot| theirs.is_some_and(|t| t.contains(&c.name));
            self.screenshots = all.iter().filter(is_theirs).cloned().collect();
        }
        true
    }

    /// Changes something the user decided; the result shows right away.
    pub fn change(&mut self, f: impl FnOnce(&mut Album)) {
        self.analysis.change(f);
        self.refreshed_at = None;
    }

    pub fn open(&mut self, player: Option<String>) {
        self.opened = player;
        self.gallery = Gallery::default();
        self.screenshots.clear();
        // So that their screenshots are gathered.
        self.version = 0;
        self.refreshed_at = None;
    }

    /// Who is in that screenshot.
    pub fn present_in(&self, screenshot: &str) -> Vec<String> {
        let present = self.registry.players.iter().filter(|p| p.screenshots.contains(screenshot));
        present.map(|p| p.name.clone()).collect()
    }

    /// Adds to that player the skin in a file.
    pub fn add_skin(&mut self, player: &str, file: &Path) -> Result<(), String> {
        let id = store_skin(file, &self.analysis.skins_folder())
            .map_err(|e| format!("That is not a Minecraft skin: {e}."))?;
        let mut is_new = false;
        self.change(|album| is_new = album.add_skin(player, &id));
        if is_new { Ok(()) } else { Err(format!("{player} already had that skin.")) }
    }

    /// That player is not in that screenshot.
    pub fn remove_screenshot(&mut self, screenshot: &str) {
        if let Some(player) = self.opened.clone() {
            self.change(|album| album.remove_screenshot(&player, screenshot));
        }
    }

    // ───────────────────────── drawing ─────────────────────────

    pub fn show(
        &mut self,
        ui: &mut Ui,
        all: &[Screenshot],
        images: &mut Images,
        actions: &mut Vec<Action>,
    ) -> Option<TabRequest> {
        self.refresh(all);
        match self.opened.clone() {
            Some(player) => self.page(ui, &player, images, actions),
            None => {
                self.list(ui, all.len());
                None
            }
        }
    }

    fn list(&mut self, ui: &mut Ui, total: usize) {
        egui::ScrollArea::vertical().id_salt("players").auto_shrink([false, false]).show(ui, |ui| {
            column(ui, 1180.0, |ui| {
                ui.add_space(28.0);
                ui.horizontal(|ui| {
                    ui.label(bold("Players", 22.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.progress(ui, total));
                });
                let found = match self.registry.players.len() {
                    0 => "Everyone whose name can be read in your screenshots".to_string(),
                    1 => "1 player found in your screenshots".to_string(),
                    n => format!("{} players found in your screenshots, the most frequent first", number(n)),
                };
                ui.label(dim(ui, format!("{found}. Everything happens on your computer.")));
                ui.add_space(12.0);
                let shown = self.search_box(ui);
                ui.add_space(14.0);
                if shown.is_empty() {
                    self.nobody(ui);
                }
                self.cards(ui, &shown);
                self.hidden(ui);
                ui.add_space(MARGIN);
            });
        });
    }

    /// Returns the players to show, by their position in the list.
    fn search_box(&mut self, ui: &mut Ui) -> Vec<usize> {
        if self.registry.players.is_empty() && self.search.is_empty() {
            return Vec::new();
        }
        let field = egui::TextEdit::singleline(&mut self.search)
            .hint_text("Search players")
            .desired_width(320.0)
            .margin(vec2(12.0, 8.0));
        let response = ui.add(field);
        let wanted = self.search.trim().to_lowercase();
        let players = self.registry.players.iter().enumerate();
        let mut shown: Vec<usize> =
            players.filter(|(_, p)| p.name.to_lowercase().contains(&wanted)).map(|(i, _)| i).collect();
        if !wanted.is_empty() {
            // Those that start like that go first.
            shown.sort_by_key(|i| !self.registry.players[*i].name.to_lowercase().starts_with(&wanted));
            if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                if let Some(i) = shown.first() {
                    self.open(Some(self.registry.players[*i].name.clone()));
                }
            }
        }
        shown
    }

    /// Why there are no players to show.
    fn nobody(&self, ui: &mut Ui) {
        let text = if !self.search.trim().is_empty() {
            format!("Nobody called “{}” has been found.", self.search.trim())
        } else {
            match self.analysis.phase() {
                Phase::NoFont => "No Minecraft installation was found on this computer. Its font is needed to read \
                                  the names above the players' heads."
                    .into(),
                _ if self.analysis.up_to_date() => "No names could be read in your screenshots.".into(),
                _ => "Players will show up here as your screenshots are checked.".into(),
            }
        };
        ui.add_space(40.0);
        ui.vertical_centered(|ui| ui.label(dim(ui, text)));
    }

    /// How much is left to look at.
    fn progress(&self, ui: &mut Ui, total: usize) {
        let text = match (self.analysis.phase(), self.analysis.progress()) {
            (Phase::Preparing, _) => "Reading the skins Minecraft has stored…".to_string(),
            (Phase::NoFont, _) => return,
            (_, Progress { unread: 0, searching: 0 }) => "Every screenshot has been checked".to_string(),
            (_, Progress { unread: 0, searching }) => {
                ui.add(egui::Spinner::new().size(14.0));
                ui.add_space(4.0);
                format!("Looking closer at {}", count_text(searching))
            }
            (_, Progress { unread, .. }) => {
                ui.add(style::progress(total - unread.min(total), total).desired_width(140.0));
                ui.add_space(6.0);
                format!("{} left", count_text(unread))
            }
        };
        ui.label(dim(ui, text).small());
    }

    /// One card per player, in several columns. Only the visible ones are drawn: there can be
    /// hundreds.
    fn cards(&mut self, ui: &mut Ui, shown: &[usize]) {
        let width = ui.available_width();
        let columns = ((width + CARD_GAP) / (280.0 + CARD_GAP)).floor().max(1.0) as usize;
        let size = vec2((width - CARD_GAP * (columns - 1) as f32) / columns as f32, CARD_HEIGHT);
        let pitch = CARD_HEIGHT + CARD_GAP;
        let rows = shown.len().div_ceil(columns);
        let (area, _) = ui.allocate_exact_size(vec2(width, rows as f32 * pitch), Sense::hover());
        let seen = ui.clip_rect();
        let first = ((seen.top() - area.top()) / pitch).floor().max(0.0) as usize;
        let last = ((seen.bottom() - area.top()) / pitch).ceil().max(0.0) as usize;
        let mut open = None;
        for (n, i) in shown.iter().enumerate().take(last * columns).skip(first * columns) {
            let corner = area.min + vec2((n % columns) as f32 * (size.x + CARD_GAP), (n / columns) as f32 * pitch);
            if self.card(ui, Rect::from_min_size(corner, size), *i) {
                open = Some(self.registry.players[*i].name.clone());
            }
        }
        if open.is_some() {
            self.open(open);
        }
    }

    /// Returns whether it was clicked.
    fn card(&mut self, ui: &mut Ui, rect: Rect, i: usize) -> bool {
        let Player { name, is_self, screenshots, skins } = &self.registry.players[i];
        let (name, total, is_self) = (name.clone(), screenshots.len(), *is_self);
        let skins: Vec<String> = skins.iter().map(|s| s.id.clone()).collect();

        let response = ui.interact(rect, ui.scope_id().with(&name), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
        let v = ui.visuals().clone();
        let hovered = response.hovered() || response.has_focus();
        let quiet = v.widgets.noninteractive.bg_stroke;
        let border = if hovered { Stroke::new(1.5, style::text_green(ui)) } else { quiet };
        ui.painter().rect(rect, CornerRadius::same(12), v.faint_bg_color, border, StrokeKind::Inside);

        let face = Rect::from_min_size(rect.min + vec2(16.0, 16.0), Vec2::splat(60.0));
        self.face(ui, face, skins.first().map(String::as_str), &name);
        let x = face.right() + 14.0;
        // With a single skin, the large face says it all.
        let minis = if skins.len() > 1 { &skins[..skins.len().min(8)] } else { &[] };
        let top = rect.top() + if minis.is_empty() { 27.0 } else { 17.0 };
        let clipped = ui.painter().with_clip_rect(rect.shrink(12.0));
        clipped.text(pos2(x, top), Align2::LEFT_TOP, &name, style::bold_font(15.5), v.text_color());
        let mut detail = count_text(total);
        if is_self {
            detail += "  ·  You";
        }
        clipped.text(pos2(x, top + 22.0), Align2::LEFT_TOP, detail, FontId::proportional(13.0), v.weak_text_color());
        for (n, id) in minis.iter().enumerate() {
            let mini = Rect::from_min_size(pos2(x + n as f32 * 23.0, rect.top() + 59.0), Vec2::splat(19.0));
            self.face(ui, mini, Some(id), "");
        }
        response.on_hover_cursor(CursorIcon::PointingHand).clicked()
    }

    /// The names the user hid, in case they change their mind.
    fn hidden(&mut self, ui: &mut Ui) {
        let hidden = self.registry.hidden.clone();
        if hidden.is_empty() || !self.search.is_empty() {
            return;
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let count = match hidden.len() {
                1 => "1 hidden player".to_string(),
                n => format!("{n} hidden players"),
            };
            if ui.button(count).clicked() {
                self.show_hidden = !self.show_hidden;
            }
            let names = if self.show_hidden { &hidden[..] } else { &[] };
            for name in names {
                let button = egui::Button::new(RichText::new(name).size(13.0)).corner_radius(14);
                if ui.add(button).on_hover_text("Show again in the list").clicked() {
                    self.change(|album| album.set_hidden(name, false));
                }
            }
        });
    }

    fn page(
        &mut self,
        ui: &mut Ui,
        player: &str,
        images: &mut Images,
        actions: &mut Vec<Action>,
    ) -> Option<TabRequest> {
        let found = self.registry.player(player).cloned();
        if found.is_none() && self.analysis.up_to_date() {
            self.open(None);
            return None;
        }
        let Player { skins, is_self, .. } = found.unwrap_or_default();
        let (mut close, mut hide, mut remove_skin) = (false, false, None);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(MARGIN as i8, 14)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(44.0); // so that everything is centred with the face
                close = style::icon_button(ui, icon::BACK, "Back to players").clicked();
                let (face, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                self.face(ui, face, skins.first().map(|s| s.id.as_str()), player);
                ui.add_space(4.0);
                ui.label(bold(player, 22.0));
                let you = if is_self { "  ·  You" } else { "" };
                ui.label(dim(ui, format!("{}{you}", count_text(self.screenshots.len()))));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let hint = "Takes them off the list, for example if it is not a player. No screenshot is deleted.";
                    hide = ui.button("Hide player").on_hover_text(hint).clicked();
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(10.0);
                for skin in &skins {
                    let hint = match (skin.by_hand, skin.screenshots) {
                        (true, 0) => "Added from its file".to_string(),
                        (true, n) => format!("Added from its file. Recognized in {}.", count_text(n)),
                        (false, n) => format!("Found in your screenshots. Recognized in {}.", count_text(n)),
                    };
                    if self.skin(ui, &skin.id, skin.screenshots, &hint) {
                        remove_skin = Some(skin.id.clone());
                    }
                }
                if add_skin(ui) {
                    actions.push(Action::ChooseSkin(player.to_string()));
                }
                if skins.is_empty() {
                    let text = "Their skin could not be recognized. With its PNG file they can be found even where \
                                their name cannot be read.";
                    ui.label(dim(ui, text).small());
                }
            });
        });
        if let Some(id) = remove_skin {
            self.change(|album| album.remove_skin(player, &id));
        }
        if hide {
            self.change(|album| album.set_hidden(player, true));
            self.open(None);
            return Some(TabRequest::Announce(format!("{player} is hidden. You can undo it at the end of the list.")));
        }
        if close {
            self.open(None);
            return None;
        }
        if self.screenshots.is_empty() {
            let text = if self.analysis.up_to_date() { "Not in any screenshot" } else { "Searching your screenshots…" };
            ui.centered_and_justified(|ui| ui.label(dim(ui, text)));
            return None;
        }
        self.gallery.show(ui, &self.screenshots, images).map(TabRequest::View)
    }

    /// A full-body skin with a button to remove it. Returns whether it was clicked.
    fn skin(&mut self, ui: &mut Ui, id: &str, times: usize, hint: &str) -> bool {
        let (rect, response) = ui.allocate_exact_size(vec2(72.0, 116.0), Sense::hover());
        let v = ui.visuals();
        ui.painter().rect(rect, RADIUS, v.faint_bg_color, v.widgets.noninteractive.bg_stroke, StrokeKind::Inside);
        let (color, hovered) = (v.weak_text_color(), response.contains_pointer());
        if let Some(r) = self.portrait(ui.ctx(), id) {
            let body = Rect::from_min_size(pos2(rect.center().x - 22.0, rect.top() + 7.0), vec2(44.0, 88.0));
            ui.painter().image(r.body.id(), body, FULL_UV, Color32::WHITE);
        }
        let foot = pos2(rect.center().x, rect.bottom() - 4.0);
        ui.painter().text(foot, Align2::CENTER_BOTTOM, number(times), egui::FontId::proportional(11.5), color);
        response.on_hover_text(hint);
        if !hovered {
            return false;
        }
        let button = Rect::from_min_size(rect.right_top() + vec2(-24.0, 4.0), Vec2::splat(20.0));
        let remove = ui.interact(button, ui.scope_id().with(("remove", id)), Sense::click());
        remove.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Remove this skin"));
        ui.painter().circle_filled(button.center(), 10.0, Color32::from_black_alpha(190));
        ui.painter().text(button.center(), Align2::CENTER_CENTER, icon::CLOSE, style::icon_font(9.0), Color32::WHITE);
        remove.on_hover_text("Not theirs").clicked()
    }

    /// The face of a skin or, if there is none, the initial of the name.
    fn face(&mut self, ui: &Ui, rect: Rect, id: Option<&str>, name: &str) {
        let radio = CornerRadius::same((rect.width() / 8.0) as u8);
        if let Some(r) = id.and_then(|id| self.portrait(ui.ctx(), id)) {
            ui.painter().add(RectShape::filled(rect, radio, Color32::WHITE).with_texture(r.face.id(), FULL_UV));
            return;
        }
        let v = ui.visuals();
        ui.painter().rect_filled(rect, radio, v.widgets.inactive.bg_fill);
        let first = name.chars().find(|c| c.is_alphanumeric()).or(name.chars().next());
        let initial: String = first.into_iter().flat_map(char::to_uppercase).collect();
        let font = style::bold_font(rect.height() * 0.45);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, initial, font, v.weak_text_color());
    }

    /// They are tiny files: they are read on the spot and kept.
    fn portrait(&mut self, ctx: &egui::Context, id: &str) -> Option<Portrait> {
        if let Some(r) = self.portraits.get(id) {
            return r.clone();
        }
        let file = self.analysis.skins_folder().join(format!("{id}.png"));
        let portrait = image::open(file).ok().map(|image| {
            let (face, body) = draw_skin(&image.into_rgba8());
            let texture = |name: &str, image| ctx.load_texture(format!("{name}-{id}"), image, TextureOptions::NEAREST);
            Portrait { face: texture("face", face), body: texture("body", body) }
        });
        self.portraits.insert(id.into(), portrait.clone());
        portrait
    }
}

const FULL_UV: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

/// Button shaped like a skin to add another one.
fn add_skin(ui: &mut Ui) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(72.0, 116.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Add skin"));
    let v = ui.visuals();
    let hovered = response.hovered() || response.has_focus();
    let color = if hovered { v.text_color() } else { v.weak_text_color() };
    let border = if hovered { Stroke::new(1.5, style::text_green(ui)) } else { v.widgets.noninteractive.bg_stroke };
    ui.painter().rect_stroke(rect, RADIUS, border, StrokeKind::Inside);
    ui.painter().text(rect.center() - vec2(0.0, 12.0), Align2::CENTER_CENTER, icon::ADD, style::icon_font(18.0), color);
    let text = rect.center() + vec2(0.0, 14.0);
    ui.painter().text(text, Align2::CENTER_CENTER, "Add", egui::FontId::proportional(12.5), color);
    let below = text + vec2(0.0, 15.0);
    ui.painter().text(below, Align2::CENTER_CENTER, "skin…", egui::FontId::proportional(12.5), color);
    let hint = "Choose the PNG file of the skin, the same one you upload to Minecraft.";
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked()
}

/// The face (8×8) and the front of the body (16×32) of a skin.
fn draw_skin(skin: &RgbaImage) -> (ColorImage, ColorImage) {
    let mut body = ColorImage::filled([16, 32], Color32::TRANSPARENT);
    let modern = skin.height() >= 64;
    // Slim arms are 3 pixels wide: in the file, the spare column is empty.
    let arm = if modern && skin.width() >= 64 && skin.get_pixel(54, 20)[3] == 0 { 3 } else { 4 };
    let mut put = |(x0, y0): (u32, u32), (dx, dy): (u32, u32), width: u32, height: u32, mirrored: bool| {
        for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
            let origin = if mirrored { width - 1 - x } else { x };
            if x0 + origin < skin.width() && y0 + y < skin.height() {
                let [r, g, b, a] = skin.get_pixel(x0 + origin, y0 + y).0;
                if a > 127 {
                    body[((dx + x) as usize, (dy + y) as usize)] = Color32::from_rgb(r, g, b);
                }
            }
        }
    };
    put((20, 20), (4, 8), 8, 12, false);
    put((44, 20), (4 - arm, 8), arm, 12, false);
    put((4, 20), (4, 20), 4, 12, false);
    if modern {
        put((36, 52), (12, 8), arm, 12, false);
        put((20, 52), (8, 20), 4, 12, false);
        // The outer layer: jacket, sleeves and trousers.
        put((20, 36), (4, 8), 8, 12, false);
        put((44, 36), (4 - arm, 8), arm, 12, false);
        put((52, 52), (12, 8), arm, 12, false);
        put((4, 36), (4, 20), 4, 12, false);
        put((4, 52), (8, 20), 4, 12, false);
    } else {
        // Old skins only have one arm and one leg.
        put((44, 20), (12, 8), arm, 12, true);
        put((4, 20), (8, 20), 4, 12, true);
    }
    put((8, 8), (4, 0), 8, 8, false);
    put((40, 8), (4, 0), 8, 8, false);
    let face = body.region_by_pixels([4, 0], [8, 8]);
    (face, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_portrait_wears_the_outer_layer() {
        let mut skin = RgbaImage::from_pixel(64, 64, image::Rgba([10, 20, 30, 255]));
        for (x, y) in (0..32).flat_map(|x| (0..16).map(move |y| (32 + x, y))) {
            skin.put_pixel(x, y, image::Rgba([0; 4]));
        }
        skin.put_pixel(41, 9, image::Rgba([200, 100, 50, 255]));
        let (face, body) = draw_skin(&skin);
        assert_eq!((face.resolution(), body.resolution()), ([8, 8], [16, 32]));
        assert_eq!(face[(0, 0)], Color32::from_rgb(10, 20, 30));
        assert_eq!(face[(1, 1)], Color32::from_rgb(200, 100, 50));
        assert_eq!(body[(0, 0)], Color32::TRANSPARENT, "there is nothing next to the head");
        assert_eq!(body[(0, 10)], Color32::from_rgb(10, 20, 30), "4-pixel arm");
    }
}
