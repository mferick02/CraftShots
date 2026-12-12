//! The “Players” tab: the screenshots grouped by who is in them.
//!
//! It has two screens: the list of players and the page of one of them, with their skins and their
//! screenshots. Pending questions show up on both.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use craftshots_core::{Environment, Screenshot};
use craftshots_players::album::{Doubt, Person, Question};
use craftshots_players::analysis::store_skin;
use craftshots_players::logs::valid_name;
use craftshots_players::nametag::Hit;
use eframe::egui;
use egui::epaint::RectShape;
use egui::{
    Align, Align2, Color32, ColorImage, CornerRadius, CursorIcon, Key, Layout, Rect, RichText, Role, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use image::RgbaImage;

use crate::common::{number, screenshots as count_text};
use super::Action;
use super::analyzer::{Analysis, Phase};
use super::gallery::Gallery;
use super::images::{Images, State};
use super::style::{self, MARGIN, bold, card_box, column, dim, icon};

const RADIUS: CornerRadius = CornerRadius::same(8);
/// Side of the crops that go with a question.
const CROP: f32 = 116.0;
/// How many names from the logs are suggested.
const SUGGESTIONS: usize = 10;

/// The face and the body of a skin, ready to be drawn.
#[derive(Clone)]
struct Portrait {
    face: TextureHandle,
    body: TextureHandle,
}

/// What is shown, worked out once every time the album changes.
#[derive(Default)]
struct Summary {
    version: u64,
    people: Vec<PlayerCard>,
    questions: Vec<Question>,
    /// Screenshots that have not been fully looked at yet.
    pending: usize,
    suggestions: Vec<String>,
    /// The account of whoever plays here, if it is not in the album yet.
    is_self: Option<String>,
}

struct PlayerCard {
    person: Person,
    screenshots: usize,
    /// Screenshots per skin, in the same order as their skins.
    per_skin: Vec<usize>,
}

pub struct Players {
    pub analysis: Analysis,
    summary: Summary,
    /// The player whose page is open.
    pub opened: Option<String>,
    /// Their screenshots.
    pub screenshots: Vec<Screenshot>,
    pub gallery: Gallery,
    name: String,
    /// In the visible question, the crops the user marked as “not them”.
    except: HashSet<String>,
    portraits: HashMap<String, Option<Portrait>>,
    confirm_removal: bool,
}

/// What this tab asks the window for.
pub enum TabRequest {
    /// Open in the viewer the screenshot with that number, out of those of the open player.
    View(usize),
    Announce(String, bool),
}

impl Players {
    pub fn new(ctx: &egui::Context, env: Environment, dir: PathBuf) -> Players {
        Players {
            analysis: Analysis::new(ctx, env, dir),
            summary: Summary::default(),
            opened: None,
            screenshots: Vec::new(),
            gallery: Gallery::default(),
            name: String::new(),
            except: HashSet::new(),
            portraits: HashMap::new(),
            confirm_removal: false,
        }
    }

    /// The screenshots folder changed.
    pub fn set_screenshots(&mut self, screenshots: &[Screenshot]) {
        self.analysis.set_screenshots(screenshots);
    }

    /// If there is someone to look for, the search goes on even if this tab is not opened.
    pub fn start_if_needed(&self) {
        if self.analysis.read(|album, _| !album.people.is_empty()) {
            self.analysis.start();
        }
    }

    pub fn start(&self) {
        self.analysis.start();
    }

    pub fn questions(&self) -> usize {
        self.summary.questions.len()
    }

    /// Nothing left to look at or to prepare.
    pub fn up_to_date(&self) -> bool {
        self.analysis.phase() != Phase::Preparing && self.summary.pending == 0
    }

    /// Works out again what is shown if something changed.
    pub fn refresh(&mut self, all: &[Screenshot]) {
        let version = self.analysis.version();
        if version == self.summary.version {
            return;
        }
        let names: HashSet<&str> = all.iter().map(|c| c.name.as_str()).collect();
        let earlier = std::mem::take(&mut self.summary.questions);
        self.summary = self.analysis.read(|album, known_players| {
            let people = album.people.iter().map(|p| PlayerCard {
                person: p.clone(),
                screenshots: album.screenshots_of(&p.name).intersection(&names).count(),
                per_skin: p.skins.iter().map(|s| album.screenshots_with_skin(&p.name, &s.id)).collect(),
            });
            let mut questions = album.questions();
            for p in &mut questions {
                p.cases.retain(|(screenshot, _)| names.contains(screenshot.as_str()));
            }
            questions.retain(|p| !p.cases.is_empty());
            keep_order(&mut questions, &earlier);
            let already_added = |n: &&String| album.people.iter().any(|p| p.name == **n);
            Summary {
                version,
                people: people.collect(),
                questions,
                pending: all.iter().filter(|c| album.pending(&c.name).is_some()).count(),
                suggestions: {
                    let others = known_players.players.iter().filter(|n| !already_added(n));
                    others.take(SUGGESTIONS).cloned().collect()
                },
                is_self: known_players.account.as_ref().filter(|n| !already_added(n)).cloned(),
            }
        });
        if let Some(person) = &self.opened {
            self.screenshots = self.analysis.read(|album, _| {
                let theirs = album.screenshots_of(person);
                all.iter().filter(|c| theirs.contains(c.name.as_str())).cloned().collect()
            });
        }
    }

    pub fn open(&mut self, person: Option<String>) {
        self.opened = person;
        self.gallery = Gallery::default();
        self.screenshots.clear();
        self.except.clear();
        self.confirm_removal = false;
        self.summary.version = 0; // so that it is worked out again
    }

    pub fn add_player(&mut self, name: &str) -> Result<(), String> {
        let name = valid_name(name.trim())
            .ok_or("Minecraft names have 3 to 16 letters, digits or underscores.")?;
        let (name, is_self) = self.analysis.read(|_, known_players| {
            let written = known_players.spelling(&name).unwrap_or(&name).to_string();
            let is_self = known_players.account.as_ref() == Some(&written);
            (written, is_self)
        });
        if !self.analysis.change(|album| album.add_person(&name, is_self)) {
            return Err(format!("{name} is already on the list."));
        }
        self.analysis.start();
        Ok(())
    }

    /// Adds to that person the skin in a file.
    pub fn add_skin(&mut self, person: &str, file: &Path) -> Result<(), String> {
        let id = store_skin(file, &self.analysis.skins_folder())
            .map_err(|e| format!("That is not a Minecraft skin: {e}."))?;
        if !self.analysis.change(|album| album.add_skin(person, &id, true)) {
            return Err(format!("{person} already had that skin."));
        }
        Ok(())
    }

    /// That person is not in that screenshot.
    pub fn remove_screenshot(&mut self, screenshot: &str) {
        if let Some(person) = &self.opened {
            self.analysis.change(|album| album.remove_screenshot(person, screenshot));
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
            Some(person) => self.page(ui, &person, all, images, actions),
            None => self.list(ui, all, images),
        }
    }

    fn list(&mut self, ui: &mut Ui, all: &[Screenshot], images: &mut Images) -> Option<TabRequest> {
        let mut tab_request = None;
        egui::ScrollArea::vertical().id_salt("players").auto_shrink([false, false]).show(ui, |ui| {
            column(ui, 1180.0, |ui| {
                ui.add_space(28.0);
                ui.horizontal(|ui| {
                    ui.label(bold("Players", 22.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.progress(ui, all.len()));
                });
                let explanation = "Finds which screenshots each person is in, by the name above their head and by their \
                                   skins. Everything happens on your computer.";
                ui.label(dim(ui, explanation));
                ui.add_space(10.0);
                tab_request = self.form(ui);
                if let Some(i) = (!self.summary.questions.is_empty()).then_some(0) {
                    ui.add_space(8.0);
                    self.question(ui, i, all, images);
                }
                ui.add_space(14.0);
                self.cards(ui);
                ui.add_space(MARGIN);
            });
        });
        tab_request
    }

    /// How much is left to look at.
    fn progress(&self, ui: &mut Ui, total: usize) {
        let pending = self.summary.pending;
        let text = match self.analysis.phase() {
            _ if self.summary.people.is_empty() => return,
            Phase::Preparing => "Reading the skins Minecraft has stored…".to_string(),
            Phase::NoFont => "No Minecraft installation found: it can only search by skin".to_string(),
            _ if pending == 0 => "Every screenshot has been checked".to_string(),
            _ => {
                ui.add(style::progress(total - pending.min(total), total).desired_width(140.0));
                ui.add_space(6.0);
                format!("{} left", count_text(pending))
            }
        };
        ui.label(dim(ui, text).small());
    }

    fn form(&mut self, ui: &mut Ui) -> Option<TabRequest> {
        let mut chosen = None;
        card_box(ui, |ui| {
            ui.horizontal(|ui| {
                let field = egui::TextEdit::singleline(&mut self.name)
                    .hint_text("Minecraft name")
                    .desired_width(260.0)
                    .margin(vec2(10.0, 7.0));
                let response = ui.add(field);
                let intro = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if (ui.add(style::primary_button("Add player")).clicked() || intro) && !self.name.is_empty() {
                    chosen = Some(std::mem::take(&mut self.name));
                }
            });
            if self.summary.suggestions.is_empty() && self.summary.is_self.is_none() {
                return;
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.label(dim(ui, "Who you play with most:").small());
                let is_self = self.summary.is_self.iter().map(|n| (n, format!("{n} (you)")));
                let others = self.summary.suggestions.iter().map(|n| (n, n.clone()));
                for (name, text) in is_self.chain(others) {
                    let button = egui::Button::new(RichText::new(text).size(13.0)).corner_radius(14);
                    if ui.add(button).on_hover_text("Add").clicked() {
                        chosen = Some(name.clone());
                    }
                }
            });
        });
        let error = self.add_player(&chosen?).err()?;
        Some(TabRequest::Announce(error, true))
    }

    /// One card per player, in several columns.
    fn cards(&mut self, ui: &mut Ui) {
        const GAP: f32 = 12.0;
        const HEIGHT: f32 = 92.0;
        let width = ui.available_width();
        let columns = ((width + GAP) / (280.0 + GAP)).floor().max(1.0);
        let size = vec2((width - GAP * (columns - 1.0)) / columns, HEIGHT);
        let rows = (self.summary.people.len() as f32 / columns).ceil();
        let (area, _) = ui.allocate_exact_size(vec2(width, rows * (HEIGHT + GAP)), Sense::hover());
        let mut open = None;
        for i in 0..self.summary.people.len() {
            let (row, column) = ((i as f32 / columns).floor(), i as f32 % columns);
            let corner = area.min + vec2(column * (size.x + GAP), row * (HEIGHT + GAP));
            let rect = Rect::from_min_size(corner, size);
            let card = &self.summary.people[i];
            let (name, total) = (card.person.name.clone(), card.screenshots);
            let skins: Vec<String> = card.person.skins.iter().map(|s| s.id.clone()).collect();
            let questions = self.summary.questions.iter().filter(|p| p.person == name).count();

            let response = ui.interact(rect, ui.scope_id().with(&name), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
            let v = ui.visuals().clone();
            let hovered = response.hovered() || response.has_focus();
            let quiet = v.widgets.noninteractive.bg_stroke;
            let border = if hovered { Stroke::new(1.5, style::text_green(ui)) } else { quiet };
            ui.painter().rect(rect, CornerRadius::same(12), v.faint_bg_color, border, StrokeKind::Inside);

            let face = Rect::from_min_size(rect.min + vec2(16.0, 16.0), Vec2::splat(60.0));
            let main_skin = card.main_skin();
            self.face(ui, face, main_skin.as_deref(), &name);
            let x = face.right() + 14.0;
            let painter = ui.painter();
            let clipped = painter.with_clip_rect(rect.shrink(12.0));
            clipped.text(pos2(x, rect.top() + 17.0), Align2::LEFT_TOP, &name, style::bold_font(15.5), v.text_color());
            let detail = egui::FontId::proportional(13.0);
            let below = pos2(x, rect.top() + 39.0);
            clipped.text(below, Align2::LEFT_TOP, count_text(total), detail.clone(), v.weak_text_color());
            if skins.is_empty() {
                let text = "No skins yet";
                clipped.text(pos2(x, rect.top() + 58.0), Align2::LEFT_TOP, text, detail, v.weak_text_color());
            }
            for (n, id) in skins.iter().take(8).enumerate() {
                let mini = Rect::from_min_size(pos2(x + n as f32 * 23.0, rect.top() + 59.0), Vec2::splat(19.0));
                self.face(ui, mini, Some(id), "");
            }
            if questions > 0 {
                ui.painter().circle_filled(rect.right_top() + vec2(-16.0, 16.0), 4.0, style::text_green(ui));
            }
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                open = Some(name);
            }
        }
        if open.is_some() {
            self.open(open);
        }
    }

    fn page(
        &mut self,
        ui: &mut Ui,
        person: &str,
        all: &[Screenshot],
        images: &mut Images,
        actions: &mut Vec<Action>,
    ) -> Option<TabRequest> {
        let Some(card) = self.summary.people.iter().find(|f| f.person.name == person) else {
            self.open(None);
            return None;
        };
        let (skins, per_skin, main_skin) = (card.person.skins.clone(), card.per_skin.clone(), card.main_skin());
        let (mut close, mut remove_skin, mut remove) = (false, None, false);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(MARGIN as i8, 14)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(44.0); // so that everything is centred with the face
                close = style::icon_button(ui, icon::BACK, "Back to players").clicked();
                let (face, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                self.face(ui, face, main_skin.as_deref(), person);
                ui.add_space(4.0);
                ui.label(bold(person, 22.0));
                ui.label(dim(ui, count_text(self.screenshots.len())));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.confirm_removal {
                        let red = ui.visuals().error_fg_color;
                        remove = ui.button(RichText::new("Remove").color(red)).clicked();
                        if ui.button("Cancel").clicked() {
                            self.confirm_removal = false;
                        }
                        ui.label(dim(ui, "Their skins are forgotten; no screenshot is deleted.").small());
                    } else {
                        if ui.button("Remove player").clicked() {
                            self.confirm_removal = true;
                        }
                        self.progress(ui, all.len());
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(10.0);
                for (skin, times) in skins.iter().zip(&per_skin) {
                    let hint = match (skin.by_hand, times) {
                        (true, 0) => "Added from its file".to_string(),
                        (true, n) => format!("Added from its file. Recognized in {}.", count_text(*n)),
                        (false, n) => format!("Found in your screenshots. Recognized in {}.", count_text(*n)),
                    };
                    if self.skin(ui, &skin.id, *times, &hint) {
                        remove_skin = Some(skin.id.clone());
                    }
                }
                if add_skin(ui) {
                    actions.push(Action::ChooseSkin(person.to_string()));
                }
                if skins.is_empty() {
                    let text = "Add the PNG of their skin to find it even where their name cannot be read.";
                    ui.label(dim(ui, text).small());
                }
            });
            if let Some(i) = self.summary.questions.iter().position(|p| p.person == person) {
                ui.add_space(6.0);
                self.question(ui, i, all, images);
            }
        });
        if let Some(id) = remove_skin {
            self.analysis.change(|album| album.remove_skin(person, &id));
        }
        if remove {
            self.analysis.change(|album| album.remove_person(person));
        }
        if close || remove {
            self.open(None);
            return None;
        }
        if self.screenshots.is_empty() {
            let text = if self.summary.pending > 0 { "Searching your screenshots…" } else { "Not in any screenshot" };
            ui.centered_and_justified(|ui| ui.label(dim(ui, text)));
            return None;
        }
        self.gallery.show(ui, &self.screenshots, images).map(TabRequest::View)
    }

    /// A question with its skin, the crops where it happens and the buttons to answer.
    fn question(&mut self, ui: &mut Ui, i: usize, all: &[Screenshot], images: &mut Images) {
        let mut question = self.summary.questions[i].clone();
        let (total, nameless) = (question.cases.len(), question.doubt == Doubt::Nameless);
        let mut response = None;
        card_box(ui, |ui| {
            ui.horizontal(|ui| {
                let (body, _) = ui.allocate_exact_size(vec2(84.0, 168.0), Sense::hover());
                if let Some(r) = self.portrait(ui.ctx(), &question.skin) {
                    ui.painter().image(r.body.id(), body, FULL_UV, Color32::WHITE);
                }
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    let that_fit = ((ui.available_width() + 8.0) / (CROP + 8.0)).floor().max(1.0) as usize;
                    let person = &question.person;
                    // If there is something to choose, only the visible crops are answered.
                    let shown = total.min(that_fit);
                    let (title, detail) = if !nameless {
                        let place = if total == 1 { "one screenshot".into() } else { count_text(total) };
                        let detail = format!("Someone wears it with their name above in {place}.");
                        (format!("Is this skin also {person}'s?"), detail)
                    } else if shown == 1 {
                        let detail = "They wear one of their skins, but the name could not be read.";
                        (format!("Is this {person}?"), detail.into())
                    } else {
                        question.cases.truncate(shown);
                        let detail = "They wear one of their skins, but the name could not be read. \
                                      Click the ones that are not them.";
                        (format!("Is this {person} in these {shown} screenshots?"), detail.into())
                    };
                    ui.horizontal(|ui| {
                        ui.label(bold(title, 16.5));
                        let remaining_questions = self.summary.questions.len();
                        if remaining_questions > 1 && self.opened.is_none() {
                            ui.label(dim(ui, format!("1 of {} questions", number(remaining_questions))).small());
                        }
                    });
                    ui.label(dim(ui, detail));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for (screenshot, place) in question.cases.iter().take(shown) {
                            let Some(c) = all.iter().find(|c| c.name == *screenshot) else { continue };
                            let outside = self.except.contains(screenshot);
                            let clicked = crop(ui, c, place, images, nameless && shown > 1, outside);
                            if clicked && !self.except.remove(screenshot) {
                                self.except.insert(screenshot.clone());
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        let (yes, no) = match (nameless, shown > 1) {
                            (false, _) => ("Yes, it's theirs", "No"),
                            (true, false) => ("Yes", "No"),
                            (true, true) if self.except.is_empty() => ("Yes, in all of them", "In none of them"),
                            (true, true) => ("Yes, except the marked ones", "In none of them"),
                        };
                        if ui.add(style::primary_button(yes)).clicked() {
                            response = Some(true);
                        }
                        if ui.button(no).clicked() {
                            response = Some(false);
                        }
                    });
                });
            });
        });
        if let Some(yes) = response {
            let except = std::mem::take(&mut self.except);
            let except = if yes { except } else { HashSet::new() };
            self.analysis.change(|album| album.answer(&question, yes, &except));
        }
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
        let initial: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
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

impl PlayerCard {
    /// The skin they have been seen with the most.
    fn main_skin(&self) -> Option<String> {
        let best = self.person.skins.iter().zip(&self.per_skin).max_by_key(|(_, times)| **times)?;
        Some(best.0.id.clone())
    }
}

/// The piece of the screenshot where the head is. Returns whether it was clicked.
fn crop(ui: &mut Ui, screenshot: &Screenshot, place: &Hit, images: &mut Images, markable: bool, outside: bool) -> bool {
    let sense = if markable { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(CROP), sense);
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, !outside, &screenshot.name));
    match images.crop(screenshot, around(place)) {
        State::Ready(texture) => {
            let tint = if outside { Color32::from_gray(70) } else { Color32::WHITE };
            ui.painter().add(RectShape::filled(rect, RADIUS, tint).with_texture(texture.id(), FULL_UV));
        }
        _ => {
            ui.painter().rect_filled(rect, RADIUS, ui.visuals().widgets.inactive.bg_fill);
        }
    }
    if outside {
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Not them", style::bold_font(14.0), Color32::WHITE);
    }
    if markable && response.hovered() {
        ui.painter().rect_stroke(rect, RADIUS, Stroke::new(2.0, style::text_green(ui)), StrokeKind::Inside);
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response.on_hover_text(screenshot.long_date()).clicked()
}

/// Keeps first, and in the same order, what was already being asked: results arrive all the time
/// and nothing should move under the mouse.
fn keep_order(questions: &mut [Question], earlier: &[Question]) {
    let before = |p: &Question| {
        earlier.iter().position(|a| (a.doubt, &a.person, &a.skin) == (p.doubt, &p.person, &p.skin))
    };
    for p in questions.iter_mut() {
        let Some(previous) = before(p).map(|i| &earlier[i]) else { continue };
        let places = previous.cases.iter().enumerate();
        let order: HashMap<&str, usize> = places.map(|(i, (c, _))| (c.as_str(), i)).collect();
        p.cases.sort_by_key(|(screenshot, _)| order.get(screenshot.as_str()).copied().unwrap_or(usize::MAX));
    }
    questions.sort_by_key(|p| before(p).unwrap_or(usize::MAX));
}

/// The square that covers the name, the head and the shoulders: left, top and side, in pixels.
fn around(place: &Hit) -> [i32; 3] {
    let center = place.x + place.width * place.scale / 2.0;
    // Up close the whole square would not fit in the screenshot; from afar it would be a stamp.
    let side = (place.scale * 56.0).clamp(64.0, 900.0);
    [center - side / 2.0, place.y - side * 0.06, side].map(|v| v.round() as i32)
}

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

    #[test]
    fn what_is_being_asked_stays_in_place() {
        let place = Hit { similarity: 0.9, x: 0.0, y: 0.0, scale: 2.0, width: 10.0 };
        let question = |skin: &str, cases: &[&str]| Question {
            doubt: Doubt::Nameless,
            person: "Anna".into(),
            skin: skin.into(),
            cases: cases.iter().map(|c| (c.to_string(), place)).collect(),
        };
        let before = [question("a", &["1", "2"])];
        let mut now = [question("b", &["7", "8", "9"]), question("a", &["3", "2", "1"])];
        keep_order(&mut now, &before);
        assert_eq!(now, [question("a", &["1", "2", "3"]), question("b", &["7", "8", "9"])]);
    }

    #[test]
    fn the_crop_covers_the_name_and_the_head() {
        let place = Hit { similarity: 1.0, x: 500.0, y: 300.0, scale: 4.0, width: 50.0 };
        let [x, y, side] = around(&place);
        assert!(x <= 500 && x + side >= 700, "the name fits");
        assert!(y < 300 && y + side > 300 + 36 * 4, "the head fits");
    }
}
