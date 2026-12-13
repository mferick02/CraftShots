//! The “Players” tab: everyone found in the screenshots, from the most to the least frequent.
//!
//! It has two screens: the list, with a search box, and the page of one player, with their
//! screenshots. Nothing is asked: everything comes from what was read. What is wrong can be
//! removed.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use craftshots_core::{Environment, Screenshot};
use craftshots_players::album::Album;
use craftshots_players::registry::{Mark, Player, Registry};
use eframe::egui;
use egui::{
    Align, Align2, CornerRadius, CursorIcon, FontId, Key, Layout, Rect, RichText, Role, Sense, Stroke, StrokeKind, Ui,
    Vec2, WidgetInfo, pos2, vec2,
};

use crate::common::{number, screenshots as count_text};
use super::analyzer::{Analysis, Phase};
use super::gallery::Gallery;
use super::images::Images;
use super::instances::Instances;
use super::style::{self, MARGIN, bold, column, dim, icon};

/// While screenshots are being looked at, the list changes at most this often.
const REFRESH_INTERVAL: Duration = Duration::from_secs(1);
const CARD_HEIGHT: f32 = 92.0;
const CARD_GAP: f32 = 12.0;

pub struct Players {
    /// Whether the user wants players to be found. If not, nothing here does any work.
    pub on: bool,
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
            on: false,
            analysis: Analysis::new(ctx, env, dir),
            registry: Registry::default(),
            version: 0,
            refreshed_at: None,
            search: String::new(),
            opened: None,
            screenshots: Vec::new(),
            gallery: Gallery::default(),
            show_hidden: false,
        }
    }

    /// Stops looking for players. What was read stays in the album.
    pub fn turn_off(&mut self) {
        self.on = false;
        self.analysis.stop();
        self.registry = Registry::default();
        self.search.clear();
        self.open(None);
    }

    /// The screenshots folder changed.
    pub fn set_screenshots(&mut self, screenshots: &[Screenshot]) {
        self.analysis.set_screenshots(screenshots);
        self.refreshed_at = None;
    }

    /// Works out again what is shown if something changed. Returns whether it did.
    pub fn refresh(&mut self, all: &[Screenshot]) -> bool {
        if !self.on {
            return false;
        }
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

    /// The names read in that screenshot that say who is in it, each with its place.
    pub fn marks_in(&self, screenshot: &str) -> &[Mark] {
        self.registry.marks(screenshot)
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
        instances: &Instances,
        images: &mut Images,
    ) -> Option<TabRequest> {
        self.refresh(all);
        match self.opened.clone() {
            Some(player) => self.page(ui, &player, instances, images),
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
        let text = match (self.analysis.phase(), self.analysis.unread()) {
            (Phase::Preparing, _) => "Getting ready to read the names…".to_string(),
            (Phase::NoFont, _) => return,
            (_, 0) => "Every screenshot has been checked".to_string(),
            (_, unread) => {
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
        let Player { name, screenshots } = &self.registry.players[i];
        let (name, total) = (name.clone(), screenshots.len());

        let response = ui.interact(rect, ui.scope_id().with(&name), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
        let v = ui.visuals().clone();
        let hovered = response.hovered() || response.has_focus();
        let quiet = v.widgets.noninteractive.bg_stroke;
        let border = if hovered { Stroke::new(1.5, style::text_green(ui)) } else { quiet };
        ui.painter().rect(rect, CornerRadius::same(12), v.faint_bg_color, border, StrokeKind::Inside);

        let face = Rect::from_min_size(rect.min + vec2(16.0, 16.0), Vec2::splat(60.0));
        initial(ui, face, &name);
        let (x, top) = (face.right() + 14.0, rect.top() + 27.0);
        let clipped = ui.painter().with_clip_rect(rect.shrink(12.0));
        clipped.text(pos2(x, top), Align2::LEFT_TOP, &name, style::bold_font(15.5), v.text_color());
        let detail = count_text(total);
        clipped.text(pos2(x, top + 22.0), Align2::LEFT_TOP, detail, FontId::proportional(13.0), v.weak_text_color());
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
        instances: &Instances,
        images: &mut Images,
    ) -> Option<TabRequest> {
        if self.registry.player(player).is_none() && self.analysis.up_to_date() {
            self.open(None);
            return None;
        }
        let (mut close, mut hide) = (false, false);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(MARGIN as i8, 14)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(44.0); // so that everything is centred with the face
                close = style::icon_button(ui, icon::BACK, "Back to players").clicked();
                let (face, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                initial(ui, face, player);
                ui.add_space(4.0);
                ui.label(bold(player, 22.0));
                ui.label(dim(ui, count_text(self.screenshots.len())));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let hint = "Takes them off the list, for example if it is not a player. No screenshot is deleted.";
                    hide = ui.button("Hide player").on_hover_text(hint).clicked();
                });
            });
        });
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
        self.gallery.show(ui, &self.screenshots, instances, images).map(TabRequest::View)
    }

}

/// The initial of a name, where a portrait would go.
fn initial(ui: &Ui, rect: Rect, name: &str) {
    let v = ui.visuals();
    ui.painter().rect_filled(rect, CornerRadius::same((rect.width() / 8.0) as u8), v.widgets.inactive.bg_fill);
    let first = name.chars().find(|c| c.is_alphanumeric()).or(name.chars().next());
    let initial: String = first.into_iter().flat_map(char::to_uppercase).collect();
    let font = style::bold_font(rect.height() * 0.45);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, initial, font, v.weak_text_color());
}
