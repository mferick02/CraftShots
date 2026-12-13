//! The screens that are not the gallery: the welcome screen and the “Instances”, “Import” and
//! “Settings” tabs.

use std::path::Path;

use craftshots_core::{ImportPhase, Origin, UiImport, UiSource, UiState};
use eframe::egui;
use egui::{Align, Layout, RichText, TextWrapMode, Ui, vec2};

use crate::common::{number, screenshots};
use crate::protocol::Request;
use super::Action;
use super::style::{self, bold, card_box, column, dim};

// ───────────────────────── welcome ─────────────────────────

/// What the user chooses the first time.
pub struct Choice {
    pub destination: String,
    pub autostart: bool,
    pub find_players: bool,
}

/// First run: choose where to gather the screenshots.
pub fn welcome(ui: &mut Ui, state: &mut UiState, choice: &mut Choice, actions: &mut Vec<Action>) {
    with_offset(ui, "welcome", |ui| {
        column(ui, 600.0, |ui| {
            ui.add_space((ui.ctx().content_rect().height() * 0.09).max(24.0));
            ui.label(bold("Gather your Minecraft screenshots", 28.0));
            let text = match state.sources.len() {
                0 => "No instances found yet. They will be detected when you open the game; you can also add \
                      a folder by hand."
                    .to_string(),
                n => {
                    let instances = if n == 1 { "1 instance".to_string() } else { format!("{n} instances") };
                    let total = screenshots(state.screenshots_found);
                    format!("Found {instances} with {total}. Choose where you want to see them all together.")
                }
            };
            ui.label(dim(ui, text).size(15.5));
            ui.add_space(16.0);

            card_box(ui, |ui| {
                ui.label(bold("Folder to gather them in", 14.5));
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Change…").clicked() {
                            actions.push(Action::ChooseFirstDestination);
                        }
                        let field = egui::TextEdit::singleline(&mut choice.destination)
                            .desired_width(f32::INFINITY)
                            .margin(vec2(10.0, 7.0));
                        ui.add(field);
                    });
                });
                onedrive_notice(ui, &choice.destination);
                ui.add_space(6.0);
                style::separator(ui);
                let detail = "To collect new screenshots even if you don't open the app.";
                style::row(ui, "Start with Windows", detail, |ui| {
                    style::toggle(ui, &mut choice.autostart, "Start with Windows");
                });
                style::separator(ui);
                let detail = "Lists who is in your screenshots. It is extra work for your computer.";
                style::row(ui, "Find players", detail, |ui| {
                    style::toggle(ui, &mut choice.find_players, "Find players");
                });
            });
            ui.add_space(6.0);
            let size = vec2(ui.available_width(), 44.0);
            if ui.add_sized(size, style::primary_button("Gather screenshots")).clicked() {
                actions.push(Action::Request(Request::SetUp {
                    destination: choice.destination.trim().to_string(),
                    autostart: choice.autostart,
                    find_players: choice.find_players,
                }));
            }

            ui.add_space(26.0);
            instances_title(ui, "Instances found", 17.0, actions);
            ui.add_space(4.0);
            source_list(ui, &mut state.sources, 1, actions);
            ui.add_space(style::MARGIN);
        });
    });
}

// ───────────────────────── instances ─────────────────────────

pub fn instances(ui: &mut Ui, state: &mut UiState, actions: &mut Vec<Action>) {
    with_offset(ui, "instances", |ui| {
        column(ui, 1180.0, |ui| {
            ui.add_space(28.0);
            instances_title(ui, "Instances", 22.0, actions);
            ui.label(dim(ui, "New screenshots from the active instances arrive in your gallery on their own."));
            ui.add_space(10.0);
            let columns = if ui.available_width() >= 900.0 { 2 } else { 1 };
            source_list(ui, &mut state.sources, columns, actions);
            ui.add_space(style::MARGIN);
        });
    });
}

fn instances_title(ui: &mut Ui, title: &str, size: f32, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.label(bold(title, size));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let hint = "For an instance that is not on the list: choose its folder or the one with its screenshots.";
            if ui.button("Add by hand…").on_hover_text(hint).clicked() {
                actions.push(Action::ChooseInstance);
            }
        });
    });
}

/// One card per launcher with its instances, laid out in columns.
fn source_list(ui: &mut Ui, sources: &mut [UiSource], columns: usize, actions: &mut Vec<Action>) {
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, f) in sources.iter().enumerate() {
        match groups.iter_mut().find(|(launcher, _)| *launcher == f.launcher) {
            Some((_, indices)) => indices.push(i),
            None => groups.push((f.launcher.clone(), vec![i])),
        }
    }
    let shares = distribute(&groups.iter().map(|(_, indices)| indices.len()).collect::<Vec<_>>(), columns);
    ui.spacing_mut().item_spacing.x = 20.0;
    ui.columns(columns, |columns| {
        for (ui, column_groups) in columns.iter_mut().zip(shares) {
            for g in column_groups {
                let (launcher, indices) = &groups[g];
                ui.add_space(8.0);
                ui.label(dim(ui, launcher.as_str()).small());
                style::list(ui, |ui| {
                    for (n, i) in indices.iter().enumerate() {
                        if n > 0 {
                            style::separator(ui);
                        }
                        source_row(ui, &mut sources[*i], actions);
                    }
                });
            }
        }
    });
}

fn source_row(ui: &mut Ui, f: &mut UiSource, actions: &mut Vec<Action>) {
    let name = RichText::new(&f.name);
    let name = if f.active { name } else { name.color(ui.visuals().weak_text_color()) };
    let (id, folder, count_text, manual) = (f.id.clone(), f.folder.clone(), f.screenshots, f.origin == Origin::Manual);
    style::row(ui, name, folder, |ui| {
        if style::toggle(ui, &mut f.active, &f.name).changed() {
            actions.push(Action::Request(Request::Source { id: id.clone(), active: f.active }));
        }
        let text = if count_text == 0 { "no screenshots".to_string() } else { number(count_text) };
        ui.label(dim(ui, text));
        if manual && ui.button("Remove").clicked() {
            actions.push(Action::Request(Request::Remove { id }));
        }
    });
}

/// Splits groups of different sizes into columns of similar height, without changing their order.
fn distribute(sizes: &[usize], columns: usize) -> Vec<Vec<usize>> {
    let mut shares = vec![Vec::new(); columns];
    let mut heights = vec![0; columns];
    for (i, size) in sizes.iter().enumerate() {
        let smallest = (0..columns).min_by_key(|c| heights[*c]).unwrap_or(0);
        shares[smallest].push(i);
        heights[smallest] += size + 1; // the header takes up as much as a row
    }
    shares
}

// ───────────────────────── import ─────────────────────────

/// Bring in at once the screenshots the user kept by hand in another folder.
pub fn import(ui: &mut Ui, state: &UiState, actions: &mut Vec<Action>) {
    with_offset(ui, "import", |ui| {
        column(ui, 640.0, |ui| {
            ui.add_space(28.0);
            ui.heading("Import");
            ui.label(dim(ui, "For screenshots you kept by hand in another folder."));
            ui.add_space(14.0);
            card_box(ui, |ui| match &state.import {
                None => {
                    ui.add_space(4.0);
                    ui.label(
                        "Choose the folder and you'll see how many screenshots are new before anything is copied.",
                    );
                    let detail = "Images are compared, not names: the ones you already have are not repeated. \
                                   Your original folder is left alone.";
                    ui.add(egui::Label::new(dim(ui, detail)).wrap_mode(TextWrapMode::Wrap));
                    ui.add_space(8.0);
                    if ui.add(style::primary_button("Choose folder…")).clicked() {
                        actions.push(Action::ChooseImport);
                    }
                    ui.add_space(4.0);
                }
                Some(t) => import_job(ui, t, actions),
            });
        });
    });
}

fn import_job(ui: &mut Ui, t: &UiImport, actions: &mut Vec<Action>) {
    let folder = format!("“{}”", t.name);
    let title = |ui: &mut Ui, text: String| {
        ui.add(egui::Label::new(bold(text, 16.0)).wrap_mode(TextWrapMode::Wrap)).on_hover_text(&t.folder);
    };
    match t.phase {
        ImportPhase::Checking => {
            title(ui, format!("Checking {folder}…"));
            ui.add(style::progress(t.done, t.total));
            let detail = format!("{} of {}. Nothing is being copied yet.", number(t.done), number(t.total));
            ui.label(dim(ui, detail));
            ui.add_space(6.0);
            if ui.button("Cancel").clicked() {
                actions.push(Action::Request(Request::CloseImport));
            }
        }
        ImportPhase::Ready => {
            let new_count = match t.new_count {
                1 => "1 new screenshot".to_string(),
                n => format!("{} new screenshots", number(n)),
            };
            title(ui, format!("{new_count} in {folder}"));
            let detail = match t.repeated {
                0 => "None of them is in your gallery yet.".to_string(),
                1 => "You already have the other one: it won't be copied.".to_string(),
                n => format!("You already have the other {}: they won't be copied.", number(n)),
            };
            ui.label(dim(ui, detail));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add(style::primary_button(format!("Import {}", screenshots(t.new_count)))).clicked() {
                    actions.push(Action::Request(Request::ConfirmImport));
                }
                if ui.button("Cancel").clicked() {
                    actions.push(Action::Request(Request::CloseImport));
                }
            });
        }
        ImportPhase::Copying => {
            title(ui, format!("Importing screenshots from {folder}…"));
            ui.add(style::progress(t.done, t.new_count));
            ui.label(dim(ui, format!("{} of {}", number(t.done), number(t.new_count))));
        }
        ImportPhase::Finished => {
            title(
                ui,
                match (t.new_count, t.copied) {
                    (0, _) => format!("You already had every screenshot in {folder}"),
                    (_, n) => format!("Imported {} from {folder}", screenshots(n)),
                },
            );
            let detail = match (t.new_count, t.repeated) {
                (0, 1) => "Its only screenshot was here already, so nothing was copied.".to_string(),
                (0, n) => format!("Its {} screenshots were here already, so nothing was copied.", number(n)),
                (_, 0) => String::new(),
                (_, 1) => "You already had the other one.".to_string(),
                (_, n) => format!("You already had the other {}.", number(n)),
            };
            if !detail.is_empty() {
                ui.label(dim(ui, detail));
            }
            if t.failed > 0 {
                let failure =
                    format!("Could not copy {}. Try importing the folder again.", screenshots(t.failed));
                ui.label(RichText::new(failure).color(ui.visuals().error_fg_color));
            } else {
                let detail = "Everything in that folder is now in your gallery: you can delete it if you like.";
                ui.add(egui::Label::new(dim(ui, detail)).wrap_mode(TextWrapMode::Wrap));
            }
            ui.add_space(6.0);
            if ui.button("Got it").clicked() {
                actions.push(Action::Request(Request::CloseImport));
            }
        }
    }
}

// ───────────────────────── settings ─────────────────────────

pub fn settings(ui: &mut Ui, state: &mut UiState, actions: &mut Vec<Action>) {
    with_offset(ui, "settings", |ui| {
        column(ui, 760.0, |ui| {
            ui.add_space(28.0);
            ui.heading("Settings");
            ui.add_space(10.0);

            style::list(ui, |ui| {
                style::row(ui, "Screenshots folder", &state.destination, |ui| {
                    if ui.button("Change…").clicked() {
                        actions.push(Action::ChooseDestination);
                    }
                    if ui.button("Open").clicked() {
                        actions.push(Action::OpenDestination);
                    }
                });
                if onedrive_notice(ui, &state.destination) {
                    ui.add_space(10.0);
                }
            });
            ui.add_space(6.0);

            style::list(ui, |ui| {
                let options = [
                    (
                        "autostart",
                        &mut state.autostart,
                        "Start with Windows",
                        "Starts hidden in the tray and collects new screenshots.",
                    ),
                    (
                        "move_files",
                        &mut state.move_files,
                        "Move instead of copy",
                        "New screenshots no longer stay in their instance folder.",
                    ),
                    (
                        "instance_suffix",
                        &mut state.instance_suffix,
                        "Add the instance to the name",
                        "For example: 2026-12-09_14.32.05 (Fabric 26.2).png. Applies to new ones.",
                    ),
                    (
                        "find_players",
                        &mut state.find_players,
                        "Find players",
                        "Reads the names in your screenshots while the window is open. Extra work for your computer.",
                    ),
                ];
                for (n, (name, value, title, detail)) in options.into_iter().enumerate() {
                    if n > 0 {
                        style::separator(ui);
                    }
                    style::row(ui, title, detail, |ui| {
                        if style::toggle(ui, value, title).changed() {
                            actions.push(Action::Request(Request::SetOption { name: name.into(), value: *value }));
                        }
                    });
                }
            });
            ui.add_space(12.0);
            let note = format!(
                "You can close the window: CraftShots stays in the tray, next to the clock.  ·  Version {}",
                env!("CARGO_PKG_VERSION")
            );
            ui.label(dim(ui, note).small());
            ui.add_space(style::MARGIN);
        });
    });
}

// ───────────────────────── pieces ─────────────────────────

fn with_offset(ui: &mut Ui, name: &str, content: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical().id_salt(name).auto_shrink([false, false]).show(ui, content);
}

/// Warns that a folder inside OneDrive is uploaded to the cloud as well. Returns whether it was
/// needed.
fn onedrive_notice(ui: &mut Ui, folder: &str) -> bool {
    let folder = folder.trim();
    let notifier = !folder.is_empty() && craftshots_core::paths::in_cloud(Path::new(folder));
    if notifier {
        ui.label(dim(ui, "It is inside OneDrive: your screenshots will be uploaded to your cloud too.").small());
    }
    notifier
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_end_up_similar() {
        assert_eq!(distribute(&[5, 1, 1, 2], 2), vec![vec![0], vec![1, 2, 3]]);
        assert_eq!(distribute(&[1, 1, 1], 1), vec![vec![0, 1, 2]]);
        assert_eq!(distribute(&[], 2), vec![Vec::<usize>::new(); 2]);
    }
}
