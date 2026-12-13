//! Which instance each screenshot came from: the one the gallery is showing and the name that
//! goes over a thumbnail.

use craftshots_core::{Instance, Provenance, Screenshot};
use eframe::egui;
use egui::text::LayoutJob;
use egui::{Align, FontId, Layout, Role, TextFormat, Ui, WidgetInfo};

use crate::common::{number, screenshots as count_text};
use super::style::{MARGIN, dim};

/// What the gallery shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Choice {
    #[default]
    All,
    Of(Instance),
    /// Those nobody knows where they came from: imported by hand or put there by the user.
    Unknown,
}

#[derive(Default)]
pub struct Instances {
    provenance: Provenance,
    pub choice: Choice,
    /// The screenshots of the choice, the newest first. Not used while all of them are shown.
    chosen: Vec<Screenshot>,
    /// How many screenshots of the library folder each instance has, in the order of the list.
    counts: Vec<usize>,
    unknown: usize,
}

impl Instances {
    /// Returns the same as [`Instances::refresh`].
    pub fn set_provenance(&mut self, provenance: Provenance, all: &[Screenshot]) -> bool {
        self.provenance = provenance;
        self.refresh(all)
    }

    /// The library folder was read again, or the choice is another one. Returns `true` if the
    /// chosen instance has nothing left to show, so all of them are shown again.
    pub fn refresh(&mut self, all: &[Screenshot]) -> bool {
        self.counts = vec![0; self.provenance.instances.len()];
        self.unknown = 0;
        for screenshot in all {
            match self.provenance.screenshots.get(&screenshot.name) {
                Some(place) if *place < self.counts.len() => self.counts[*place] += 1,
                _ => self.unknown += 1,
            }
        }
        let chosen: Vec<Screenshot> = match &self.choice {
            Choice::All => Vec::new(),
            Choice::Of(instance) => all.iter().filter(|s| self.of(s) == Some(instance)).cloned().collect(),
            Choice::Unknown => all.iter().filter(|s| self.of(s).is_none()).cloned().collect(),
        };
        // An instance with nothing left to show would only be an empty page.
        let ran_out = self.choice != Choice::All && chosen.is_empty();
        if ran_out {
            self.choice = Choice::All;
        }
        self.chosen = chosen;
        ran_out
    }

    /// The instance a screenshot came from, if it can be told.
    pub fn of(&self, screenshot: &Screenshot) -> Option<&Instance> {
        self.provenance.of(&screenshot.name)
    }

    /// The screenshots the gallery shows: all of them or those of the chosen instance.
    pub fn shown<'a>(&'a self, all: &'a [Screenshot]) -> &'a [Screenshot] {
        if self.choice == Choice::All { all } else { &self.chosen }
    }

    /// Shows only the screenshots of the instance with that name, if there is one.
    pub fn choose(&mut self, name: &str, all: &[Screenshot]) {
        let named = self.provenance.instances.iter().find(|i| i.name.eq_ignore_ascii_case(name));
        self.choice = named.map_or(Choice::All, |instance| Choice::Of(instance.clone()));
        self.refresh(all);
    }

    /// The instances there is something to show of, with how many screenshots each one has.
    fn present(&self) -> impl Iterator<Item = (&Instance, usize)> {
        self.provenance.instances.iter().zip(self.counts.iter().copied()).filter(|(_, count)| *count > 0)
    }

    /// The row over the gallery where the instance is chosen. Returns whether it was changed.
    pub fn bar(&mut self, ui: &mut Ui, all: &[Screenshot]) -> bool {
        // With everything from the same place there is nothing to choose.
        if self.present().count() + usize::from(self.unknown > 0) < 2 {
            return false;
        }
        let mut choice = self.choice.clone();
        let margin = egui::Margin { left: MARGIN as i8, right: MARGIN as i8, top: 14, bottom: 0 };
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(dim(ui, "Instance"));
                ui.add_space(2.0);
                let combo = egui::ComboBox::from_id_salt("instance")
                    .selected_text(title(&self.choice))
                    .width(260.0)
                    .height(420.0)
                    .truncate();
                let shown = combo.show_ui(ui, |ui| {
                    ui.set_min_width(300.0);
                    option(ui, &mut choice, Choice::All, all.len());
                    for (instance, count) in self.present() {
                        option(ui, &mut choice, Choice::Of(instance.clone()), count);
                    }
                    if self.unknown > 0 {
                        let hint = "Imported by hand, put in the folder by you or collected from a place that is gone";
                        option(ui, &mut choice, Choice::Unknown, self.unknown).on_hover_text(hint);
                    }
                });
                shown.response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Choose the instance"));
                if self.choice != Choice::All {
                    ui.add_space(4.0);
                    ui.label(dim(ui, count_text(self.chosen.len())));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Show all").clicked() {
                            choice = Choice::All;
                        }
                    });
                }
            });
        });
        if choice == self.choice {
            return false;
        }
        self.choice = choice;
        self.refresh(all);
        true
    }
}

/// One line of the list of instances: what it is and, dimmer, how many screenshots it has.
fn option(ui: &mut Ui, choice: &mut Choice, this: Choice, count: usize) -> egui::Response {
    let (strong, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
    let font = FontId::proportional(14.0);
    let mut text = LayoutJob::default();
    let (name, launcher) = match &this {
        Choice::Of(instance) => (instance.name.as_str(), instance.launcher.as_str()),
        other => (title(other), ""),
    };
    text.append(name, 0.0, TextFormat::simple(font.clone(), strong));
    if !launcher.is_empty() {
        text.append(launcher, 8.0, TextFormat::simple(font.clone(), weak));
    }
    text.append(&number(count), 12.0, TextFormat::simple(font, weak));
    let selected = *choice == this;
    let response = ui.selectable_label(selected, text);
    // Its name alone, so that it reads the same whatever it has.
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, title(&this)));
    if response.clicked() {
        *choice = this;
    }
    response
}

fn title(choice: &Choice) -> &str {
    match choice {
        Choice::All => "All instances",
        Choice::Of(instance) => &instance.name,
        Choice::Unknown => "Unknown instance",
    }
}
