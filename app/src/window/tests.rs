//! Tests of the window without opening it: it is drawn in memory and sent clicks and keys. The
//! recycle bin is not involved: we look at which tasks are requested.

use std::sync::mpsc::channel;

use egui::{Event, PointerButton, Pos2, RawInput, pos2};

use craftshots_players::album::{Album, Job, Outcome, Sighting, Via};
use craftshots_players::nametag::Hit;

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
            ..UiState::default()
        });
        let mut bench = Bench { ctx, app, requested, count, time: 0.0, requests: vec![], nodes: vec![], tmp };
        bench.frame_no(vec![]);
        bench.serve_listing();
        bench
    }

    /// Draws a frame with those events.
    fn frame_no(&mut self, events: Vec<Event>) {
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
        self.frame_no(vec![]);
        self.frame_no(vec![]);
    }

    fn pressed_key(&mut self, key: Key) {
        self.frame_no(vec![pressed_key(key, true)]);
        self.frame_no(vec![pressed_key(key, false)]);
    }

    fn click(&mut self, pos: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame_no(vec![Event::PointerMoved(pos)]);
        self.frame_no(vec![button(true)]);
        self.frame_no(vec![button(false)]);
        self.frame_no(vec![]);
    }

    fn in_viewer(&self) -> Option<&str> {
        self.app.viewer.as_ref().map(|v| self.app.screenshots[v.index].name.as_str())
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
    b.frame_no(vec![pressed_key(Key::Delete, true)]);
    assert_eq!(b.in_viewer(), Some(A), "it takes the place of the deleted one");
    assert_eq!(b.tasks(), [FileTask::Delete(b.path(B))]);

    // While the key is held down, Windows sends it again without a release.
    b.frame_no(vec![pressed_key(Key::Delete, true)]);
    b.frame_no(vec![pressed_key(Key::Delete, true)]);
    assert_eq!(b.tasks(), [], "holding the key down deletes no more");
    b.frame_no(vec![pressed_key(Key::Delete, false)]);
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
    b.frame_no(vec![]);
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
    b.frame_no(vec![]);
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
    b.frame_no(vec![]);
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
    b.frame_no(vec![ctrl_z]);
    assert_eq!(b.tasks(), [FileTask::Restore(b.path(B))]);
    std::fs::rename(b.path("recycle bin"), b.path(B)).unwrap();
    b.count.send(Done::Restored(b.path(B), Ok(()))).unwrap();
    b.frame_no(vec![]);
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
    b.frame_no(vec![]);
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
        bench.frame_no(vec![Event::Copy]);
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
fn every_screen_is_drawn() {
    let mut b = Bench::new(&[A]);
    for (tab, _) in Tab::ALL {
        b.app.tab = tab;
        b.frame_no(vec![]);
    }
    b.app.state.configured = false;
    b.frame_no(vec![]);
    b.app.has_state = false;
    b.frame_no(vec![]);
}

// ───────────────────────── players ─────────────────────────

/// A valid skin of a single colour, with some pattern on the face.
fn test_skin(folder: &Path, name: &str, hue: u8) -> PathBuf {
    let path = folder.join(name);
    let skin = image::RgbaImage::from_fn(64, 64, |x, y| image::Rgba([hue, (x * 4) as u8, (y * 4) as u8, 255]));
    skin.save(&path).unwrap();
    path
}

impl Bench {
    /// Clicks the button with that text or label.
    fn press(&mut self, text: &str) {
        self.ctx.enable_accesskit();
        self.frame_no(vec![]);
        let nodes = std::mem::take(&mut self.nodes);
        let box_sum = nodes.iter().find(|(name, _)| name == text).map(|(_, box_sum)| *box_sum);
        let names: Vec<&String> = nodes.iter().map(|(n, _)| n).collect();
        self.click(box_sum.unwrap_or_else(|| panic!("there is no “{text}” among {names:?}")).center());
    }

    fn typed(&mut self, text: &str) {
        self.frame_no(vec![Event::Text(text.into())]);
    }

    fn players(&mut self) -> &mut Players {
        &mut self.app.players
    }

    /// What the analysis would have found in a screenshot.
    fn find_player(&mut self, screenshot: &str, person: &str, via: Via, skin: Option<&str>) {
        let place = Hit { similarity: 0.9, x: 10.0, y: 5.0, scale: 1.5, width: 10.0 };
        let sighting = Sighting {
            person: person.into(),
            via,
            place,
            skin: skin.map(str::to_string),
            similarity: 0.95,
            compared: 0,
            answer: None,
        };
        let job = Job { screenshot: screenshot.into(), ..Job::default() };
        self.players().analysis.change(|album| album.record(Outcome { job, sightings: vec![sighting] }));
    }

    /// The skins a person has in the album.
    fn skins_of(&mut self, person: &str) -> Vec<String> {
        let read = |album: &Album| album.person(person).map(|p| p.skins.iter().map(|s| s.id.clone()).collect());
        self.players().analysis.read(|album, _| read(album)).unwrap_or_default()
    }
}

#[test]
fn a_player_is_added_and_their_screenshots_open_in_the_viewer() {
    let mut b = Bench::new(&[A, B, C]);
    b.app.tab = Tab::Players;
    b.press("Minecraft name");
    b.typed("Anna_1");
    b.press("Add player");
    b.find_player(B, "Anna_1", Via::Name, None);
    b.find_player(A, "Anna_1", Via::Name, None);
    b.press("Anna_1");
    assert_eq!(b.app.players.opened.as_deref(), Some("Anna_1"));
    b.frame_no(vec![]);
    assert_eq!(b.app.players.screenshots.len(), 2, "only theirs");

    b.app.open_player_viewer(0);
    b.frame_no(vec![]);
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
fn a_name_with_an_unknown_skin_asks_and_yes_joins_it() {
    let mut b = Bench::new(&[A, B]);
    b.players().add_player("Anna").unwrap();
    let file = test_skin(b.tmp.path(), "one.png", 40);
    b.players().add_skin("Anna", &file).unwrap();
    assert!(b.players().add_skin("Anna", &file).unwrap_err().contains("already had"));
    let folder = b.players().analysis.skins_folder();
    let other = test_skin(b.tmp.path(), "other.png", 200);
    let other = craftshots_players::analysis::store_skin(&other, &folder).unwrap();
    b.find_player(A, "Anna", Via::Name, Some(&other));
    b.frame_no(vec![]);
    b.app.tab = Tab::Players;
    b.press("Yes, it's theirs");
    assert_eq!(b.skins_of("Anna").len(), 2, "one person with two skins");
    assert!(b.skins_of("Anna").contains(&other));
    b.frame_no(vec![]);
    assert_eq!(b.app.players.questions(), 0);

    // The answers survive closing the window.
    let dir = b.tmp.path().join("album");
    let fresh = Players::new(&b.ctx, Environment::default(), dir);
    assert_eq!(fresh.analysis.read(|album, _| album.people[0].skins.len()), 2);
}

#[test]
fn a_nameless_face_is_confirmed_leaving_out_the_marked_ones() {
    let mut b = Bench::new(&[A, B, C]);
    b.players().add_player("Anna").unwrap();
    let file = test_skin(b.tmp.path(), "one.png", 40);
    b.players().add_skin("Anna", &file).unwrap();
    let skin = b.skins_of("Anna").remove(0);
    for screenshot in [A, B, C] {
        b.find_player(screenshot, "Anna", Via::Face, Some(&skin));
    }
    b.app.tab = Tab::Players;
    b.frame_no(vec![]);
    b.press(B);
    b.press("Yes, except the marked ones");
    b.players().open(Some("Anna".into()));
    b.frame_no(vec![]);
    let theirs: Vec<&str> = b.app.players.screenshots.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(theirs, [C, A]);
    assert_eq!(b.app.players.questions(), 0);
}

#[test]
fn a_file_that_is_not_a_skin_is_explained() {
    let mut b = Bench::new(&[A]);
    b.players().add_player("Anna").unwrap();
    let screenshot = b.path(A);
    let error = b.players().add_skin("Anna", &screenshot).unwrap_err();
    assert!(error.contains("64×36") && error.contains("64×64"), "{error}");
    assert!(b.players().add_player("with spaces").is_err());
    assert!(b.players().add_player("ANNA").unwrap_err().contains("already on"));
}
