//! Tests of the window without opening it: it is drawn in memory and sent clicks and keys. The
//! recycle bin is not involved: we look at which tasks are requested.

use std::sync::mpsc::channel;

use egui::{Event, PointerButton, Pos2, RawInput, pos2};

use craftshots_core::Instance;
use craftshots_players::album::{Area, NameTag};
use craftshots_players::reader::Certainty;

use super::*;

const WINDOW: egui::Vec2 = vec2(1280.0, 720.0);

struct Bench {
    ctx: egui::Context,
    app: App,
    requested: Receiver<FileTask>,
    count: Sender<Done>,
    time: f64,
    /// What the last frame asked the system for (copy, open links…).
    requests: Vec<egui::OutputCommand>,
    /// Every text sent to the clipboard so far.
    copied: Vec<String>,
    /// Name and place of every control in the last frame, if they were requested.
    nodes: Vec<(String, Rect)>,
    tmp: tempfile::TempDir,
}

impl Bench {
    /// A window already set up with those screenshots in the library folder.
    fn new(names: &[&str]) -> Bench {
        let tmp = tempfile::tempdir().unwrap();
        for name in names {
            image::RgbaImage::from_pixel(64, 36, image::Rgba([60, 120, 60, 255])).save(tmp.path().join(name)).unwrap();
        }
        let ctx = egui::Context::default();
        let (tasks, requested) = channel();
        let (count, done_tasks) = channel();
        let players = Players::new(&ctx, Environment::default(), tmp.path().join("album"));
        let mut app = App::new(&ctx, Arc::default(), tasks, done_tasks, players);
        app.receive_state(UiState {
            configured: true,
            destination: tmp.path().display().to_string(),
            in_destination: names.len(),
            find_players: true,
            ..UiState::default()
        });
        let (requests, copied, nodes) = (vec![], vec![], vec![]);
        let mut bench = Bench { ctx, app, requested, count, time: 0.0, requests, copied, nodes, tmp };
        bench.frame(vec![]);
        bench.serve_listing();
        bench
    }

    /// Draws a frame with those events.
    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WINDOW)),
            time: Some(self.time),
            focused: true,
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        app.receive(&self.ctx);
        // There is no graphics card to upload the textures to.
        let mut output = self.ctx.run_ui(input, |ui| app.draw(ui));
        output.textures_delta.clear();
        self.requests = output.platform_output.commands;
        self.copied.extend(self.requests.iter().filter_map(|o| match o {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        }));
        let tree = output.platform_output.accesskit_update.map(|a| a.nodes).unwrap_or_default();
        let ppp = self.ctx.pixels_per_point();
        self.nodes = tree
            .iter()
            .filter_map(|(_, node)| {
                let b = node.bounds()?;
                let point = |x: f64, y: f64| pos2(x as f32 / ppp, y as f32 / ppp);
                let name = node.label().or(node.placeholder())?;
                Some((name.to_string(), Rect::from_min_max(point(b.x0, b.y0), point(b.x1, b.y1))))
            })
            .collect();
    }

    /// Answers the pending reading of the folder with what is really in it.
    fn serve_listing(&mut self) {
        match self.requested.try_recv() {
            Ok(FileTask::List(folder)) => {
                let list = craftshots_core::library::list_all(&folder);
                self.count.send(Done::Ready(folder, list)).unwrap();
            }
            other => panic!("expected a reading of the folder, not {other:?}"),
        }
        self.frame(vec![]);
        self.frame(vec![]);
    }

    fn pressed_key(&mut self, key: Key) {
        self.frame(vec![pressed_key(key, true)]);
        self.frame(vec![pressed_key(key, false)]);
    }

    fn click(&mut self, pos: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![]);
    }

    fn in_viewer(&self) -> Option<&str> {
        self.app.viewer.as_ref().map(|v| self.app.viewer_list()[v.index].name.as_str())
    }

    fn tasks(&self) -> Vec<FileTask> {
        self.requested.try_iter().collect()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }
}

fn pressed_key(key: Key, pressed: bool) -> Event {
    Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }
}

const C: &str = "2026-12-03_10.00.00.png";
const B: &str = "2026-12-02_10.00.00.png";
const A: &str = "2026-12-01_10.00.00.png";

/// Centre of the first thumbnail: below the bar and the month title.
const FIRST: Pos2 = pos2(120.0, 180.0);

#[test]
fn a_click_in_the_gallery_opens_the_viewer_and_arrows_move_it() {
    let mut b = Bench::new(&[A, B, C]);
    assert_eq!(b.in_viewer(), None);
    b.click(FIRST);
    assert_eq!(b.in_viewer(), Some(C), "the newest goes first");
    b.pressed_key(Key::ArrowRight);
    assert_eq!(b.in_viewer(), Some(B));
    b.pressed_key(Key::ArrowRight);
    b.pressed_key(Key::ArrowRight);
    assert_eq!(b.in_viewer(), Some(A), "it does not run past the end");
    b.pressed_key(Key::ArrowLeft);
    assert_eq!(b.in_viewer(), Some(B));
    b.pressed_key(Key::Escape);
    assert_eq!(b.in_viewer(), None);
}

#[test]
fn delete_key_removes_the_shot_and_moves_to_the_next() {
    let mut b = Bench::new(&[A, B, C]);
    b.app.open_viewer(1);
    b.frame(vec![pressed_key(Key::Delete, true)]);
    assert_eq!(b.in_viewer(), Some(A), "it takes the place of the deleted one");
    assert_eq!(b.tasks(), [FileTask::Delete(b.path(B))]);

    // While the key is held down, Windows sends it again without a release.
    b.frame(vec![pressed_key(Key::Delete, true)]);
    b.frame(vec![pressed_key(Key::Delete, true)]);
    assert_eq!(b.tasks(), [], "holding the key down deletes no more");
    b.frame(vec![pressed_key(Key::Delete, false)]);
    b.pressed_key(Key::Delete);
    assert_eq!(b.tasks(), [FileTask::Delete(b.path(A))], "pressing it again does");
}

#[test]
fn deleting_the_last_one_closes_the_viewer() {
    let mut b = Bench::new(&[A]);
    b.app.open_viewer(0);
    b.pressed_key(Key::Delete);
    assert!(b.app.viewer.is_none());
    assert!(b.app.screenshots.is_empty());
}

#[test]
fn the_viewers_delete_button_works() {
    let mut b = Bench::new(&[A, B]);
    b.app.open_viewer(0);
    b.frame(vec![]);
    b.click(pos2(WINDOW.x - 50.0, 28.0));
    assert_eq!(b.tasks(), [FileTask::Delete(b.path(B))]);
    assert_eq!(b.in_viewer(), Some(A));
}

#[test]
fn an_old_listing_does_not_bring_back_the_deleted_one() {
    let mut b = Bench::new(&[A, B, C]);
    b.app.open_viewer(0);
    b.pressed_key(Key::Delete);
    b.tasks();
    // This reading was made before the file reached the recycle bin.
    let list = craftshots_core::library::list_all(b.tmp.path());
    assert_eq!(list.len(), 3);
    b.count.send(Done::Ready(b.tmp.path().to_path_buf(), list)).unwrap();
    b.frame(vec![]);
    assert_eq!(b.app.screenshots.len(), 2);
    assert_eq!(b.in_viewer(), Some(B));
}

#[test]
fn undo_restores_the_last_deleted_and_returns_to_it() {
    let mut b = Bench::new(&[A, B, C]);
    b.app.open_viewer(1);
    b.pressed_key(Key::Delete);
    assert_eq!(b.tasks(), [FileTask::Delete(b.path(B))]);
    std::fs::rename(b.path(B), b.path("recycle bin")).unwrap();
    b.count.send(Done::Deleted(b.path(B), Ok(()))).unwrap();
    b.frame(vec![]);
    assert!(b.app.actions.contains(&Action::Request(Request::Recount)), "it tells the background process");
    assert!(b.app.note.as_ref().is_some_and(|n| n.undo));
    b.serve_listing();
    assert_eq!(b.in_viewer(), Some(A));

    let ctrl_z = Event::Key {
        key: Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::CTRL | Modifiers::COMMAND,
    };
    b.frame(vec![ctrl_z]);
    assert_eq!(b.tasks(), [FileTask::Restore(b.path(B))]);
    std::fs::rename(b.path("recycle bin"), b.path(B)).unwrap();
    b.count.send(Done::Restored(b.path(B), Ok(()))).unwrap();
    b.frame(vec![]);
    b.serve_listing();
    assert_eq!(b.in_viewer(), Some(B));
}

#[test]
fn if_it_cannot_be_deleted_it_comes_back_with_a_notice() {
    let mut b = Bench::new(&[A, B]);
    b.app.open_viewer(0);
    b.pressed_key(Key::Delete);
    b.tasks();
    b.count.send(Done::Deleted(b.path(B), Err("in use".into()))).unwrap();
    b.frame(vec![]);
    b.serve_listing();
    assert_eq!(b.app.screenshots.len(), 2);
    assert!(b.app.note.as_ref().is_some_and(|n| n.error && n.text.contains("in use")));
}

#[test]
fn copy_delivers_the_full_image() {
    let mut bench = Bench::new(&["2026-12-03_10.00.00.png"]);
    bench.app.open_viewer(0);
    // It is read on another thread; until it is ready there is nothing to copy.
    let copied = (0..200).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        bench.frame(vec![Event::Copy]);
        bench.requests.iter().find_map(|o| match o {
            egui::OutputCommand::CopyImage(image) => Some(image.clone()),
            _ => None,
        })
    });
    let copied = copied.expect("no image was copied");
    assert_eq!(copied.resolution(), [64, 36]);
    assert_eq!(copied.pixels()[0], Color32::from_rgb(60, 120, 60));
}

#[test]
fn the_viewer_copies_where_the_file_is() {
    let mut b = Bench::new(&[A, B]);
    b.app.open_viewer(0);
    b.press("Copy the path of this file");
    assert_eq!(b.copied, [b.path(B).display().to_string()], "the one in view, which is the newest");
    assert!(b.app.note.as_ref().is_some_and(|n| n.text == "Path copied" && !n.error));
    b.pressed_key(Key::ArrowRight);
    b.press("Copy the path of this file");
    assert_eq!(b.copied[1..], [b.path(A).display().to_string()]);
}

#[test]
fn every_screen_is_drawn() {
    let mut b = Bench::new(&[A]);
    for (tab, _) in Tab::ALL {
        b.app.tab = tab;
        b.frame(vec![]);
    }
    b.app.state.configured = false;
    b.frame(vec![]);
    b.app.has_state = false;
    b.frame(vec![]);
}

// ───────────────────────── players ─────────────────────────

impl Bench {
    /// Clicks the button with that text or label.
    fn press(&mut self, text: &str) {
        self.ctx.enable_accesskit();
        self.frame(vec![]);
        let nodes = std::mem::take(&mut self.nodes);
        let place = nodes.iter().find(|(name, _)| name == text).map(|(_, place)| *place);
        let names: Vec<&String> = nodes.iter().map(|(n, _)| n).collect();
        self.click(place.unwrap_or_else(|| panic!("there is no “{text}” among {names:?}")).center());
    }

    fn typed(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.into())]);
    }

    fn players(&mut self) -> &mut Players {
        &mut self.app.players
    }

    /// Notes down those names in a screenshot, as the analysis would do.
    fn read_names(&mut self, screenshot: &str, names: &[&str]) {
        let tag = |(i, text): (usize, &&str)| NameTag {
            text: text.to_string(),
            certainty: Certainty::Alone,
            similarity: 0.98,
            area: Area { x: 10.0, y: 5.0 + 24.0 * i as f32, width: 12.0 * text.len() as f32, height: 16.0 },
        };
        let names = names.iter().enumerate().map(tag).collect();
        self.players().change(|album| album.record(screenshot, names));
    }

    /// The names on the screen, in the order in which they are drawn.
    fn visible(&mut self, among: &[&str]) -> Vec<String> {
        self.ctx.enable_accesskit();
        self.frame(vec![]);
        let names = self.nodes.iter().map(|(name, _)| name.clone());
        names.filter(|n| among.contains(&n.as_str())).collect()
    }
}

#[test]
fn everyone_found_is_listed_and_their_screenshots_open_in_the_viewer() {
    let mut b = Bench::new(&[A, B, C]);
    b.read_names(A, &["Anna_1"]);
    b.read_names(B, &["Bruno", "Anna_1"]);
    b.read_names(C, &[]);
    b.app.tab = Tab::Players;
    assert_eq!(b.visible(&["Anna_1", "Bruno"]), ["Anna_1", "Bruno"], "the most frequent first");
    b.press("Anna_1");
    assert_eq!(b.app.players.opened.as_deref(), Some("Anna_1"));
    b.frame(vec![]);
    assert_eq!(b.app.players.screenshots.len(), 2, "only theirs");

    b.app.open_player_viewer(0);
    b.frame(vec![]);
    assert_eq!(b.app.viewer_list()[0].name, B);
    b.pressed_key(Key::ArrowRight);
    b.pressed_key(Key::ArrowRight);
    assert_eq!(b.app.viewer.as_ref().unwrap().index, 1, "the arrows do not leave their screenshots");
    b.press("Anna_1 isn't here");
    assert_eq!(b.app.players.screenshots.len(), 1);
    b.pressed_key(Key::Delete);
    assert_eq!(b.tasks(), [FileTask::Delete(b.path(B))]);
    assert_eq!(b.app.screenshots.len(), 2, "it disappears from the gallery too");
    assert!(b.app.viewer.is_none());
}

#[test]
fn the_search_box_finds_a_player_and_enter_opens_them() {
    let mut b = Bench::new(&[A]);
    b.read_names(A, &["Anna", "Joanna", "Bruno"]);
    b.app.tab = Tab::Players;
    b.press("Search players");
    b.typed("ANN");
    assert_eq!(b.visible(&["Anna", "Joanna", "Bruno"]), ["Anna", "Joanna"]);
    b.typed("x");
    assert!(b.visible(&["Anna", "Joanna", "Bruno"]).is_empty());
    b.pressed_key(Key::Backspace);
    b.pressed_key(Key::Enter);
    assert_eq!(b.app.players.opened.as_deref(), Some("Anna"), "whoever starts like that goes first");
}

#[test]
fn the_viewer_says_who_is_there_and_takes_to_their_page() {
    let mut b = Bench::new(&[A, B]);
    b.read_names(B, &["Anna", "Bruno"]);
    b.app.open_viewer(0);
    assert_eq!(b.visible(&["Anna", "Bruno"]), ["Anna", "Bruno"]);
    b.press("Bruno");
    assert!(b.app.viewer.is_none() && b.app.tab == Tab::Players);
    assert_eq!(b.app.players.opened.as_deref(), Some("Bruno"));
}

#[test]
fn the_viewer_frames_the_names_that_were_read() {
    let mut b = Bench::new(&[A, B]);
    b.read_names(B, &["Anna", "Bruno"]);
    b.app.open_viewer(0);
    let frames = ["Anna was read here", "Bruno was read here"];
    // The image is opened by another thread: the frames come with it.
    for _ in 0..300 {
        if !b.visible(&frames).is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(b.visible(&frames), frames);
    b.press("Hide the frames around the names that were read");
    assert!(b.visible(&frames).is_empty());
    b.press("Frame the names that were read");
    assert_eq!(b.visible(&frames), frames, "and they are back");
    b.pressed_key(Key::ArrowRight);
    assert!(b.visible(&frames).is_empty(), "nobody was read in the other screenshot");
    // A click on one of them is like a click on the name below: it opens the page of the player.
    b.pressed_key(Key::ArrowLeft);
    b.press("Bruno was read here");
    assert!(b.app.viewer.is_none() && b.app.tab == Tab::Players);
    assert_eq!(b.app.players.opened.as_deref(), Some("Bruno"));
}

/// Says that each of those screenshots came from the instance with that name.
fn provenance(collected: &[(&str, &str)]) -> Provenance {
    let mut provenance = Provenance::default();
    for (screenshot, name) in collected {
        let instance = Instance { name: name.to_string(), launcher: "Prism Launcher".into() };
        let place = provenance.instances.iter().position(|i| *i == instance).unwrap_or_else(|| {
            provenance.instances.push(instance);
            provenance.instances.len() - 1
        });
        provenance.screenshots.insert(screenshot.to_string(), place);
    }
    provenance
}

#[test]
fn the_gallery_shows_the_screenshots_of_one_instance() {
    // The row to choose the instance pushes the grid down.
    let first = FIRST + vec2(0.0, 46.0);
    let mut b = Bench::new(&[A, B, C]);
    b.app.receive_provenance(provenance(&[(A, "Farm"), (B, "Creative"), (C, "Farm")]));
    let shown = |b: &Bench| -> Vec<String> { b.app.viewer_list().iter().map(|s| s.name.clone()).collect() };
    assert_eq!(shown(&b), [C, B, A], "all of them until one is chosen");
    assert_eq!(b.app.instances.of(&b.app.screenshots[1]).map(|i| i.name.as_str()), Some("Creative"));

    b.press("Choose the instance");
    b.press("Farm");
    assert_eq!(shown(&b), [C, A]);
    // The viewer goes through those and no other.
    b.click(first);
    assert_eq!(b.in_viewer(), Some(C));
    b.pressed_key(Key::ArrowRight);
    assert_eq!(b.in_viewer(), Some(A));
    b.pressed_key(Key::ArrowRight);
    assert_eq!(b.in_viewer(), Some(A), "the one of the other instance is not there");
    // Deleting the last of an instance leaves nothing to show of it: back to all of them.
    b.pressed_key(Key::Delete);
    b.pressed_key(Key::Delete);
    assert_eq!(b.in_viewer(), None);
    assert_eq!(shown(&b), [B]);
    assert_eq!(b.app.instances.choice, instances::Choice::All);
}

#[test]
fn screenshots_of_no_known_instance_can_be_chosen_too() {
    let mut b = Bench::new(&[A, B, C]);
    b.frame(vec![]);
    b.ctx.enable_accesskit();
    b.frame(vec![]);
    assert!(!b.nodes.iter().any(|(name, _)| name == "Choose the instance"), "nothing to choose from yet");

    b.app.receive_provenance(provenance(&[(B, "Creative")]));
    b.press("Choose the instance");
    b.press("Unknown instance");
    let shown: Vec<&str> = b.app.viewer_list().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(shown, [C, A]);
    b.press("Show all");
    assert_eq!(b.app.viewer_list().len(), 3);
}

#[test]
fn a_hidden_player_comes_back_from_the_end_of_the_list() {
    let mut b = Bench::new(&[A]);
    b.read_names(A, &["Anna", "Shop"]);
    b.app.tab = Tab::Players;
    b.press("Shop");
    b.press("Hide player");
    assert_eq!(b.visible(&["Anna", "Shop"]), ["Anna"]);
    b.press("1 hidden player");
    b.press("Shop");
    assert_eq!(b.app.players.opened, None, "it only goes back to the list");
    assert_eq!(b.visible(&["Anna", "Shop"]), ["Anna", "Shop"]);
}

#[test]
fn players_are_only_looked_for_if_the_user_wants() {
    let mut b = Bench::new(&[A, B]);
    b.read_names(B, &["Anna"]);
    b.app.tab = Tab::Players;
    assert!(!b.visible(&["Players"]).is_empty() && !b.visible(&["Anna"]).is_empty());
    let turn = |b: &mut Bench, on| {
        let state = UiState { find_players: on, ..b.app.state.clone() };
        b.app.receive_state(state);
        b.frame(vec![]);
    };

    turn(&mut b, false);
    assert!(b.app.tab == Tab::Gallery && b.visible(&["Players"]).is_empty(), "there is no tab for them");
    b.app.list_all = true;
    b.app.last_listing = None;
    b.frame(vec![]);
    b.serve_listing();
    assert_eq!(b.players().analysis.unread(), 0, "the analysis is not even told about the screenshots");
    b.app.open_viewer(0);
    assert!(b.visible(&["Anna"]).is_empty());
    b.pressed_key(Key::Escape);

    turn(&mut b, true);
    assert_eq!(b.players().analysis.unread(), 1, "only what was not read before");
    b.app.tab = Tab::Players;
    assert_eq!(b.visible(&["Anna"]), ["Anna"], "what was read is still there");
}

#[test]
fn what_was_read_survives_closing_the_window() {
    let mut b = Bench::new(&[A]);
    b.read_names(A, &["Anna", "Shop"]);
    b.players().change(|album| album.set_hidden("Shop", true));
    let mut fresh = Players::new(&b.ctx, Environment::default(), b.tmp.path().join("album"));
    fresh.set_screenshots(&b.app.screenshots);
    let registry = fresh.analysis.registry();
    assert_eq!(registry.players.len(), 1);
    assert_eq!((registry.players[0].name.as_str(), &registry.hidden[..]), ("Anna", &["Shop".to_string()][..]));
}
