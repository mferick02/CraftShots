//! The CraftShots window.
//!
//! It is a separate process that the background one launches with `--window`. It receives the state
//! through its standard input and sends requests back through its standard output. When it is
//! closed this process ends and the background one stays in the tray.
//!
//! It reads the images from the library folder by itself, and it also sends to the recycle bin the
//! ones the user deletes; afterwards it tells the background process to count again.

mod analyzer;
mod gallery;
mod images;
mod instances;
mod pages;
mod players;
mod style;
mod tasks;
#[cfg(test)]
mod tests;
mod viewer;

use std::collections::HashSet;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use craftshots_core::{Environment, ImportPhase, Provenance, Screenshot, UiImport, UiState};
use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, Key, Layout, Modifiers, Rect, RichText, Role, Sense, Ui, WidgetInfo, vec2,
};

use crate::common::{lock, number, open_folder, screenshots, show_in_folder};
use crate::protocol::{Message, Request, write_to};
use gallery::Gallery;
use images::{Images, State};
use instances::Instances;
use pages::Choice;
use players::{Players, TabRequest};
use style::{bold, dim, icon, icon_button};
use tasks::{Done, FileTask};
use viewer::{Order, Viewer};

const BAR_HEIGHT: f32 = 56.0;
/// Shortest time between two readings of the library folder.
const LIST_INTERVAL: Duration = Duration::from_millis(800);
/// How long a note stays on screen, in seconds.
const NOTE_SECONDS: f64 = 7.0;

/// What the reader thread leaves for the window to pick up.
#[derive(Default)]
struct Shared {
    state: Option<UiState>,
    provenance: Option<Provenance>,
    notice: Option<String>,
    focus: bool,
    close: bool,
}

/// Window options for testing: show a state saved in a file instead of talking to the background
/// process, and save a picture.
#[derive(Default)]
pub struct TestOptions {
    pub state: Option<String>,
    pub screenshot: Option<String>,
    pub theme: Option<String>,
    /// Tab that is open at the start.
    pub tab: Option<String>,
    /// Screenshot that opens in the viewer at the start (0 is the newest).
    pub viewer: Option<String>,
    /// Folder of the players album, instead of the usual one.
    pub album: Option<String>,
    /// Player whose page is open at the start.
    pub player: Option<String>,
    /// File that says which instance each screenshot came from.
    pub provenance: Option<String>,
    /// Instance whose screenshots the gallery shows at the start.
    pub instance: Option<String>,
}

pub fn run(test: TestOptions) {
    let shared = Arc::new(Mutex::new(Shared::default()));
    let is_test = test.state.is_some();
    if let Some(file) = &test.state {
        match std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str::<UiState>(&t).ok()) {
            Some(state) => lock(&shared).state = Some(state),
            None => {
                eprintln!("Could not read the state in {file}");
                return;
            }
        }
    }
    let read = |file: &String| serde_json::from_str::<Provenance>(&std::fs::read_to_string(file).ok()?).ok();
    lock(&shared).provenance = test.provenance.as_ref().and_then(read);

    let icon = egui::IconData {
        rgba: include_bytes!("../../icons/icon_128.rgba").to_vec(),
        width: 128,
        height: 128,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CraftShots")
            .with_inner_size([1280.0, 760.0])
            .with_min_inner_size([760.0, 520.0])
            .with_maximized(true)
            .with_icon(icon),
        ..Default::default()
    };
    let outcome = eframe::run_native(
        "craftshots",
        options,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            match test.theme.as_deref() {
                Some("dark") => ctx.set_theme(egui::Theme::Dark),
                Some("light") => ctx.set_theme(egui::Theme::Light),
                _ => {}
            }
            if !is_test {
                read_messages(shared.clone(), ctx.clone());
            }
            let (tasks, done_tasks) = tasks::start(ctx.clone());
            let env = Environment::from_system();
            let album_dir = test.album.map_or_else(|| env.config_dir(), PathBuf::from);
            let players = Players::new(ctx, env, album_dir);
            let mut app = App::new(ctx, shared, tasks, done_tasks, players);
            if let Some(tab) = test.tab.as_deref().and_then(Tab::by_name) {
                app.tab = tab;
            }
            if test.player.is_some() {
                app.tab = Tab::Players;
                app.players.open(test.player);
            }
            app.open_at_start = test.viewer.and_then(|n| n.parse().ok());
            app.instance_at_start = test.instance;
            // Hooks for the end-to-end tests; without those variables they do nothing.
            app.picture.file =
                test.screenshot.or_else(|| std::env::var("CRAFTSHOTS_SCREENSHOT").ok()).map(PathBuf::from);
            app.picture.requests = std::env::var("CRAFTSHOTS_TEST_REQUESTS")
                .ok()
                .and_then(|file| std::fs::read_to_string(file).ok())
                .map(|text| text.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect())
                .unwrap_or_default();
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = outcome {
        eprintln!("Could not open the window: {e}");
    }
}

/// Reads the messages of the background process in a thread. If the pipe closes, the background
/// process has ended and the window closes with it.
fn read_messages(shared: Arc<Mutex<Shared>>, ctx: egui::Context) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            match serde_json::from_str::<Message>(&line) {
                Ok(Message::State(state)) => lock(&shared).state = Some(*state),
                Ok(Message::Provenance(provenance)) => lock(&shared).provenance = Some(*provenance),
                Ok(Message::Notice(text)) => lock(&shared).notice = Some(text),
                Ok(Message::Focus) => lock(&shared).focus = true,
                Err(_) => continue,
            }
            ctx.request_repaint();
        }
        lock(&shared).close = true;
        ctx.request_repaint();
    });
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tab {
    Gallery,
    Players,
    Instances,
    Import,
    Settings,
}

impl Tab {
    const ALL: [(Tab, &str); 5] = [
        (Tab::Gallery, "Gallery"),
        (Tab::Players, "Players"),
        (Tab::Instances, "Instances"),
        (Tab::Import, "Import"),
        (Tab::Settings, "Settings"),
    ];

    fn by_name(name: &str) -> Option<Tab> {
        Tab::ALL.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)).map(|(p, _)| *p)
    }
}

/// What the screens ask for that needs something from outside: the background process, the explorer
/// or the folder picker.
#[derive(Debug, PartialEq)]
enum Action {
    Request(Request),
    OpenDestination,
    ShowInFolder(PathBuf),
    ChooseFirstDestination,
    ChooseDestination,
    ChooseInstance,
    ChooseImport,
}

/// Short message at the bottom.
struct Note {
    text: String,
    error: bool,
    /// Offers to restore the last deleted screenshot.
    undo: bool,
    /// Window time at which it goes away.
    to: f64,
}

struct App {
    shared: Arc<Mutex<Shared>>,
    state: UiState,
    has_state: bool,
    choice: Choice,
    tab: Tab,
    actions: Vec<Action>,
    note: Option<Note>,

    /// What is in the library folder, newest first.
    screenshots: Vec<Screenshot>,
    /// The folder has been read at least once.
    has_listing: bool,
    /// The folder has to be read again.
    list_all: bool,
    listing: bool,
    last_listing: Option<Instant>,
    gallery: Gallery,
    /// Which instance each screenshot came from, and the one the gallery is showing.
    instances: Instances,
    players: Players,
    viewer: Option<Viewer>,
    images: Images,
    tasks: Sender<FileTask>,
    done_tasks: Receiver<Done>,
    /// On their way to the recycle bin: no longer shown even if an earlier reading brings them.
    deleting: HashSet<PathBuf>,
    /// Deleted since the window opened; the last one is the first to be restored.
    deleted: Vec<PathBuf>,
    /// Screenshot just restored, to show it again in the viewer.
    back_to: Option<PathBuf>,

    open_at_start: Option<usize>,
    instance_at_start: Option<String>,
    picture: TestShot,
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive(ctx);
        self.shoot_if_due(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.draw(ui);
        for action in std::mem::take(&mut self.actions) {
            self.run(action, frame);
        }
    }
}

impl App {
    fn new(
        ctx: &egui::Context,
        shared: Arc<Mutex<Shared>>,
        tasks: Sender<FileTask>,
        done_tasks: Receiver<Done>,
        players: Players,
    ) -> App {
        style::prepare(ctx);
        App {
            shared,
            state: UiState::default(),
            has_state: false,
            choice: Choice { destination: String::new(), autostart: true, find_players: false },
            tab: Tab::Gallery,
            actions: Vec::new(),
            note: None,
            screenshots: Vec::new(),
            has_listing: false,
            list_all: false,
            listing: false,
            last_listing: None,
            gallery: Gallery::default(),
            instances: Instances::default(),
            players,
            viewer: None,
            images: Images::new(ctx),
            tasks,
            done_tasks,
            deleting: HashSet::new(),
            deleted: Vec::new(),
            back_to: None,
            open_at_start: None,
            instance_at_start: None,
            picture: TestShot::default(),
        }
    }

    // ───────────────────────── what arrives ─────────────────────────

    fn receive(&mut self, ctx: &egui::Context) {
        let (state, provenance, notice, focus, close) = {
            let mut c = lock(&self.shared);
            (c.state.take(), c.provenance.take(), c.notice.take(), std::mem::take(&mut c.focus), c.close)
        };
        if let Some(state) = state {
            self.receive_state(state);
        }
        if let Some(provenance) = provenance {
            self.receive_provenance(provenance);
        }
        if let Some(text) = notice {
            self.announce(ctx, text, true, false);
        }
        if focus {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        while let Ok(done_task) = self.done_tasks.try_recv() {
            self.receive_done(ctx, done_task);
        }
        // When coming back to the window, in case something was deleted or added from the explorer.
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)))) {
            self.list_all = true;
        }
        self.list_if_due(ctx);
    }

    fn receive_state(&mut self, state: UiState) {
        if !self.has_state {
            self.choice.destination = state.suggested_destination.clone();
            self.has_state = true;
        }
        if state.destination != self.state.destination {
            self.screenshots.clear();
            self.instances.refresh(&self.screenshots);
            self.gallery.go_to_top();
            self.has_listing = false;
            self.viewer = None;
            self.deleted.clear();
            self.last_listing = None;
            self.list_all = true;
        }
        self.list_all |= state.in_destination != self.state.in_destination;
        self.state = state;
        match (self.state.find_players, self.players.on) {
            (true, false) => {
                self.players.on = true;
                self.look_for_players();
            }
            (false, true) => {
                self.players.turn_off();
                if self.viewer.as_ref().is_some_and(|v| v.player.is_some()) {
                    self.viewer = None;
                }
            }
            _ => {}
        }
        if !self.players.on && self.tab == Tab::Players {
            self.tab = Tab::Gallery;
        }
    }

    /// Puts the analysis to work on the screenshots, if the user wants it.
    fn look_for_players(&mut self) {
        if !self.players.on || !self.has_listing {
            return;
        }
        self.players.set_screenshots(&self.screenshots);
        if !cfg!(test) {
            self.players.analysis.start();
        }
        self.players.refresh(&self.screenshots);
    }

    fn receive_provenance(&mut self, provenance: Provenance) {
        let ran_out = self.instances.set_provenance(provenance, &self.screenshots);
        self.instances_changed(ran_out);
    }

    /// What the gallery shows may be different now. `ran_out` says that the instance it was showing
    /// has nothing left: the viewer was going through those and has nowhere to go.
    fn instances_changed(&mut self, ran_out: bool) {
        if ran_out {
            self.gallery.go_to_top();
            if self.viewer.as_ref().is_some_and(|v| v.player.is_none()) {
                self.viewer = None;
            }
        }
        self.readjust_viewer();
    }

    fn list_if_due(&mut self, ctx: &egui::Context) {
        if !self.list_all || self.listing || !self.state.configured {
            return;
        }
        // While many are being collected, the count changes several times a second.
        if let Some(missing) = self.last_listing.and_then(|t| LIST_INTERVAL.checked_sub(t.elapsed())) {
            ctx.request_repaint_after(missing);
            return;
        }
        self.list_all = false;
        self.listing = true;
        let _ = self.tasks.send(FileTask::List(PathBuf::from(&self.state.destination)));
    }

    fn receive_done(&mut self, ctx: &egui::Context, done_task: Done) {
        match done_task {
            Done::Ready(folder, list) => {
                self.listing = false;
                self.last_listing = Some(Instant::now());
                if folder != Path::new(&self.state.destination) {
                    self.list_all = true; // the folder was changed while it was being read
                    return;
                }
                self.has_listing = true;
                self.screenshots = list;
                self.screenshots.retain(|c| !self.deleting.contains(&c.path));
                let ran_out = self.instances.refresh(&self.screenshots);
                self.look_for_players();
                self.instances_changed(ran_out);
                if let Some(path) = self.back_to.take() {
                    let list = self.viewer_list().to_vec();
                    let index = list.iter().position(|c| c.path == path);
                    if let (Some(viewer), Some(i)) = (self.viewer.as_mut(), index) {
                        viewer.go_to(i, &list);
                    }
                }
                if let Some(name) = self.instance_at_start.take() {
                    self.instances.choose(&name, &self.screenshots);
                }
                if let Some(i) = self.open_at_start.take() {
                    self.open_viewer(i);
                }
            }
            Done::Deleted(path, outcome) => {
                self.deleting.remove(&path);
                match outcome {
                    Ok(()) => {
                        self.deleted.push(path);
                        self.announce(ctx, "Screenshot moved to the recycle bin".into(), false, true);
                    }
                    Err(e) => self.announce(ctx, format!("Could not delete the screenshot: {e}"), true, false),
                }
                self.folder_changed();
            }
            Done::Restored(path, outcome) => {
                match outcome {
                    Ok(()) => {
                        self.announce(ctx, "Screenshot restored".into(), false, false);
                        self.back_to = Some(path);
                    }
                    Err(e) => self.announce(ctx, format!("Could not restore the screenshot: {e}"), true, false),
                }
                self.folder_changed();
            }
        }
    }

    /// The window changed something in the library folder.
    fn folder_changed(&mut self) {
        self.list_all = true;
        self.last_listing = None;
        self.actions.push(Action::Request(Request::Recount));
    }

    fn announce(&mut self, ctx: &egui::Context, text: String, error: bool, undo: bool) {
        let to = ctx.input(|i| i.time) + NOTE_SECONDS;
        self.note = Some(Note { text, error, undo, to });
        ctx.request_repaint();
    }

    // ───────────────────────── what is asked for ─────────────────────────

    fn run(&mut self, action: Action, frame: &eframe::Frame) {
        let destination = self.state.destination.clone();
        let request = match action {
            Action::Request(request) => Some(request),
            Action::OpenDestination => {
                open_folder(Path::new(&destination));
                None
            }
            Action::ShowInFolder(path) => {
                show_in_folder(&path);
                None
            }
            Action::ChooseFirstDestination => {
                let title = "Choose where to gather your screenshots";
                if let Some(folder) = choose_folder(frame, title, &self.choice.destination) {
                    self.choice.destination = folder;
                }
                None
            }
            Action::ChooseDestination => choose_folder(frame, "Choose where to gather your screenshots", &destination)
                .map(|destination| Request::Destination { destination }),
            Action::ChooseInstance => {
                choose_folder(frame, "Choose the instance folder", "").map(|path| Request::Add { path })
            }
            Action::ChooseImport => {
                choose_folder(frame, "Choose the folder with your screenshots", "").map(|path| Request::Check { path })
            }
        };
        if let Some(request) = request {
            let _ = write_to(&mut std::io::stdout().lock(), &request);
        }
    }

    /// Opens in the viewer one of the screenshots the gallery is showing.
    fn open_viewer(&mut self, index: usize) {
        let shown = self.instances.shown(&self.screenshots);
        self.viewer = shown.get(index).map(|c| Viewer::new(index, c, None));
    }

    /// Opens in the viewer one of the screenshots of the player whose page is open.
    fn open_player_viewer(&mut self, index: usize) {
        let player = self.players.opened.clone();
        self.viewer = self.players.screenshots.get(index).map(|c| Viewer::new(index, c, player));
    }

    /// The screenshots the viewer goes through: those the gallery is showing or those of one
    /// player.
    fn viewer_list(&self) -> &[Screenshot] {
        match &self.viewer {
            Some(v) if v.player.is_some() => &self.players.screenshots,
            _ => self.instances.shown(&self.screenshots),
        }
    }

    fn close_viewer(&mut self) {
        let Some(viewer) = self.viewer.take() else { return };
        let gallery = if viewer.player.is_some() { &mut self.players.gallery } else { &mut self.gallery };
        gallery.show = Some(viewer.index);
    }

    fn readjust_viewer(&mut self) {
        let Some(mut viewer) = self.viewer.take() else { return };
        let shown = self.instances.shown(&self.screenshots);
        let list = if viewer.player.is_some() { &self.players.screenshots } else { shown };
        self.viewer = viewer.readjust(list).then_some(viewer);
    }

    /// Sends the screenshot in the viewer to the recycle bin and moves on to the next.
    fn delete(&mut self, index: usize) {
        let Some(path) = self.viewer_list().get(index).map(|c| c.path.clone()) else { return };
        self.screenshots.retain(|c| c.path != path);
        let ran_out = self.instances.refresh(&self.screenshots);
        self.players.screenshots.retain(|c| c.path != path);
        self.deleting.insert(path.clone());
        let _ = self.tasks.send(FileTask::Delete(path));
        self.instances_changed(ran_out);
    }

    /// Restores the last deleted screenshot.
    fn undo(&mut self) {
        if let Some(path) = self.deleted.pop() {
            self.note = None;
            let _ = self.tasks.send(FileTask::Restore(path));
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // The welcome screen has a text field, which has its own shortcuts.
        if !self.state.configured {
            return;
        }
        let (f11, f5, undo, escape) = ctx.input_mut(|i| {
            (
                viewer::fresh_press(i, Key::F11),
                viewer::fresh_press(i, Key::F5),
                i.consume_key(Modifiers::CTRL, Key::Z),
                viewer::fresh_press(i, Key::Escape),
            )
        });
        if f11 || (escape && self.viewer.is_none() && viewer::is_fullscreen(ctx)) {
            viewer::toggle_fullscreen(ctx);
        }
        if f5 {
            self.list_all = true;
            self.last_listing = None;
            self.actions.push(Action::Request(Request::SyncNow));
        }
        if undo {
            self.undo();
        }
    }

    // ───────────────────────── drawing ─────────────────────────

    fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.images.begin_frame(&ctx);
        self.shortcuts(&ctx);
        if self.viewer.is_some() {
            self.draw_viewer(ui);
        } else {
            let background = egui::Frame::new().fill(ui.visuals().panel_fill);
            if !self.has_state {
                egui::CentralPanel::default().frame(background).show(ui, |ui| {
                    ui.centered_and_justified(|ui| ui.label(dim(ui, "Loading…")));
                });
            } else if !self.state.configured {
                egui::CentralPanel::default().frame(background).show(ui, |ui| {
                    pages::welcome(ui, &mut self.state, &mut self.choice, &mut self.actions);
                });
            } else {
                self.bar(ui);
                self.persistent_error(ui);
                egui::CentralPanel::default().frame(background).show(ui, |ui| self.page(ui));
            }
        }
        self.images.end_frame();
        self.show_note(&ctx);
    }

    fn page(&mut self, ui: &mut Ui) {
        match self.tab {
            Tab::Gallery if !self.has_listing => {}
            Tab::Gallery if self.screenshots.is_empty() => gallery::empty(ui, self.state.screenshots_found),
            Tab::Gallery => {
                if self.instances.bar(ui, &self.screenshots) {
                    self.gallery.go_to_top();
                }
                let shown = self.instances.shown(&self.screenshots);
                if let Some(i) = self.gallery.show(ui, shown, &self.instances, &mut self.images) {
                    self.open_viewer(i);
                }
            }
            Tab::Players => {
                match self.players.show(ui, &self.screenshots, &self.instances, &mut self.images) {
                    Some(TabRequest::View(i)) => self.open_player_viewer(i),
                    Some(TabRequest::Announce(text)) => self.announce(ui.ctx(), text, false, false),
                    None => {}
                }
            }
            Tab::Instances => pages::instances(ui, &mut self.state, &mut self.actions),
            Tab::Import => pages::import(ui, &self.state, &mut self.actions),
            Tab::Settings => pages::settings(ui, &mut self.state, &mut self.actions),
        }
    }

    fn draw_viewer(&mut self, ui: &mut Ui) {
        if self.players.refresh(&self.screenshots) {
            self.readjust_viewer();
        }
        let Some(viewer) = self.viewer.as_mut() else { return };
        let of_instance = self.instances.shown(&self.screenshots);
        let list = if viewer.player.is_some() { &self.players.screenshots } else { of_instance };
        let shown = list.get(viewer.index).map(|c| c.name.as_str()).unwrap_or_default();
        let (players, marks) = (self.players.present_in(shown), self.players.marks_in(shown));
        let order = viewer.show(ui, list, &players, marks, &mut self.images);
        let index = viewer.index;
        let screenshot = list[index].clone();
        match order {
            Some(Order::Close) => self.close_viewer(),
            Some(Order::Delete) => self.delete(index),
            Some(Order::Copy) => {
                if let State::Ready(image) = self.images.full(&screenshot) {
                    ui.ctx().copy_image((*image.pixels).clone());
                    self.announce(ui.ctx(), "Image copied".into(), false, false);
                }
            }
            Some(Order::CopyPath) => {
                ui.ctx().copy_text(screenshot.path.display().to_string());
                self.announce(ui.ctx(), "Path copied".into(), false, false);
            }
            Some(Order::ShowInFolder) => {
                self.actions.push(Action::ShowInFolder(screenshot.path));
            }
            Some(Order::OpenPlayer(name)) => {
                self.viewer = None;
                self.tab = Tab::Players;
                self.players.open(Some(name));
            }
            Some(Order::NotPresent) => {
                self.players.remove_screenshot(&screenshot.name);
                self.players.refresh(&self.screenshots);
                self.readjust_viewer();
            }
            None => {}
        }
    }

    /// Top bar: tabs and, on the right, how everything is going.
    fn bar(&mut self, ui: &mut Ui) {
        // With the space each tab has at its sides, the first name lines up with the content below.
        let panel_frame = egui::Frame::new()
            .fill(ui.visuals().faint_bg_color)
            .inner_margin(egui::Margin { left: 10, right: 14, top: 0, bottom: 0 });
        let panel = egui::Panel::top("bar").exact_size(BAR_HEIGHT).resizable(false).frame(panel_frame);
        panel.show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                // Lets the other tabs know that there is something to answer.
                let is_waiting = |t: &UiImport| matches!(t.phase, ImportPhase::Ready | ImportPhase::Finished);
                for (tab, name) in Tab::ALL {
                    if tab == Tab::Players && !self.players.on {
                        continue;
                    }
                    let active = self.tab == tab;
                    let badge = !active
                        && match tab {
                            Tab::Import => self.state.import.as_ref().is_some_and(is_waiting),
                            _ => false,
                        };
                    if tab_button(ui, name, active, badge) {
                        self.tab = tab;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, icon::FOLDER, "Open the screenshots folder").clicked() {
                        self.actions.push(Action::OpenDestination);
                    }
                    ui.add_space(10.0);
                    self.summary(ui);
                });
            });
        });
    }

    fn summary(&self, ui: &mut Ui) {
        if let Some(p) = self.state.collecting {
            ui.add(style::progress(p.done, p.total).desired_width(120.0));
            ui.add_space(10.0);
            ui.label(dim(ui, format!("Collecting {} of {}", number(p.done), number(p.total))).small());
            return;
        }
        let active_text = match self.state.sources.iter().filter(|f| f.active).count() {
            1 => "1 active instance".to_string(),
            n => format!("{n} active instances"),
        };
        let text = format!("{}  ·  {active_text}", screenshots(self.state.in_destination));
        ui.label(dim(ui, text).small());
    }

    /// A problem that is still there, such as not being able to write to the folder.
    fn persistent_error(&self, ui: &mut Ui) {
        let Some(error) = &self.state.error else { return };
        let red = ui.visuals().error_fg_color;
        let panel_frame = egui::Frame::new()
            .fill(ui.visuals().panel_fill.lerp_to_gamma(red, 0.12))
            .inner_margin(egui::Margin::symmetric(20, 10));
        egui::Panel::top("error").resizable(false).show_separator_line(false).frame(panel_frame).show(ui, |ui| {
            ui.label(RichText::new(error).color(red));
        });
    }

    fn show_note(&mut self, ctx: &egui::Context) {
        let Some(note) = &self.note else { return };
        let left = note.to - ctx.input(|i| i.time);
        if left <= 0.0 {
            self.note = None;
            return;
        }
        ctx.request_repaint_after_secs(left as f32);
        let (mut undo, mut close) = (false, false);
        let dark = ctx.style_of(egui::Theme::Dark);
        egui::Area::new(egui::Id::unique("note"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -28.0))
            .show(ctx, |ui| {
                ui.set_style(dark);
                egui::Frame::new()
                    .fill(Color32::from_rgb(44, 46, 50))
                    .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin { left: 18, right: 8, top: 6, bottom: 6 })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let text = RichText::new(&note.text);
                            let red = ui.visuals().error_fg_color;
                            let text = if note.error { text.color(red) } else { text };
                            ui.add(egui::Label::new(text).extend());
                            ui.add_space(6.0);
                            if note.undo {
                                let green = style::text_green(ui);
                                let button = egui::Button::new(bold("Undo", 14.0).color(green)).frame(false);
                                undo = ui.add(button).on_hover_text("Ctrl+Z").clicked();
                            }
                            close = icon_button(ui, icon::CLOSE, "Close").clicked();
                        });
                    });
            });
        if undo {
            self.undo();
        } else if close {
            self.note = None;
        }
    }

    // ───────────────────────── tests ─────────────────────────

    /// In test mode, saves a picture of the window and closes it.
    fn shoot_if_due(&mut self, ctx: &egui::Context) {
        if self.has_state && !self.picture.requests.is_empty() {
            use std::io::Write;
            let mut output = std::io::stdout().lock();
            for line in self.picture.requests.drain(..) {
                let _ = writeln!(output, "{line}");
            }
            let _ = output.flush();
            self.picture.since = Some(Instant::now());
        }
        let Some(path) = self.picture.file.clone() else { return };
        ctx.request_repaint();
        if self.picture.done.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if !self.has_state || self.picture.requested {
            return;
        }
        self.picture.frames += 1;
        // Looking at every screenshot takes a good while: the picture shows whatever there is.
        let started = *self.picture.started.get_or_insert_with(Instant::now);
        let scanned = self.tab != Tab::Players
            || self.players.analysis.up_to_date()
            || started.elapsed() > Duration::from_secs(15);
        let loaded = !self.state.configured || (self.has_listing && self.images.up_to_date() && scanned);
        let due = match self.picture.since {
            Some(since) => since.elapsed() >= Duration::from_secs(3),
            None => self.picture.frames >= 20 && loaded,
        };
        if !due {
            return;
        }
        self.picture.requested = true;
        let (done, notifier) = (self.picture.done.clone(), ctx.clone());
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
            let _ = image::save_buffer(
                &path,
                image.as_raw(),
                image.width() as u32,
                image.height() as u32,
                image::ColorType::Rgba8,
            );
            done.store(true, Ordering::SeqCst);
            notifier.request_repaint();
        })));
    }
}

/// Only for tests: a picture of the window and the requests that send themselves.
#[derive(Default)]
struct TestShot {
    file: Option<PathBuf>,
    requests: Vec<String>,
    /// When the requests were sent; we wait a little to see their effect.
    since: Option<Instant>,
    frames: u32,
    started: Option<Instant>,
    requested: bool,
    done: Arc<AtomicBool>,
}

/// A tab in the bar. Returns whether it was clicked.
fn tab_button(ui: &mut Ui, name: &str, active: bool, badge: bool) -> bool {
    let (text, dim) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
    // Always measured in bold, so that the tabs do not move when switching between them.
    let width = ui.painter().layout_no_wrap(name.into(), style::bold_font(14.5), text).size().x;
    let (rect, response) = ui.allocate_exact_size(vec2(width + 28.0, BAR_HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, active, name));
    let hovered = response.hovered() || response.has_focus();
    let (source, color) = match (active, hovered) {
        (true, _) => (style::bold_font(14.5), text),
        (false, true) => (egui::FontId::proportional(14.5), text),
        (false, false) => (egui::FontId::proportional(14.5), dim),
    };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, name, source, color);
    let green = style::text_green(ui);
    if active {
        let line = Rect::from_min_max(rect.left_bottom() + vec2(14.0, -3.0), rect.right_bottom() - vec2(14.0, 0.0));
        ui.painter().rect_filled(line, CornerRadius::same(1), green);
    }
    if badge {
        ui.painter().circle_filled(rect.center() + vec2(width / 2.0 + 7.0, -6.0), 3.5, green);
    }
    response.clicked()
}

/// Opens the system folder picker, starting near `initial`.
fn choose_folder(frame: &eframe::Frame, title: &str, initial: &str) -> Option<String> {
    let mut dialog = rfd::FileDialog::new().set_title(title).set_parent(frame);
    let mut dir = Some(Path::new(initial)).filter(|p| !p.as_os_str().is_empty());
    while let Some(d) = dir {
        if d.is_dir() {
            dialog = dialog.set_directory(d);
            break;
        }
        dir = d.parent();
    }
    dialog.pick_folder().map(|p| p.display().to_string())
}
