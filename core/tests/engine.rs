//! Tests of the whole engine on temporary folders that imitate the real launchers.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use craftshots_core::image::minimal_png;
use craftshots_core::{Engine, Environment, ImportPhase, Origin};

struct World {
    _tmp: tempfile::TempDir,
    base: PathBuf,
    env: Environment,
    destination: PathBuf,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().to_path_buf();
        let env = Environment {
            appdata: Some(base.join("Roaming")),
            localappdata: Some(base.join("Local")),
            home: Some(base.join("home")),
        };
        let destination = base.join("Pictures").join("Minecraft");
        World { _tmp: tmp, base, env, destination }
    }

    /// Creates a Prism instance with the given screenshots.
    fn prism(&self, name: &str, screenshots: &[&str]) -> PathBuf {
        let inst = self.base.join("Roaming/PrismLauncher/instances").join(name);
        let shots = inst.join("minecraft/screenshots");
        fs::create_dir_all(&shots).unwrap();
        fs::write(inst.join("instance.cfg"), format!("name={name}\n")).unwrap();
        fs::write(inst.join("minecraft/options.txt"), "version:4671\nfov:0.0\n").unwrap();
        for (i, c) in screenshots.iter().enumerate() {
            screenshot(&shots.join(c), i as u8);
        }
        shots
    }

    fn engine(&self) -> Engine {
        Engine::with_options(self.env.clone(), false)
    }

    fn in_destination(&self) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(&self.destination)
            .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        v.sort();
        v
    }
}

/// Writes a PNG that depends on `stamp`, with an old date so that the engine does not think it is
/// still being written.
fn screenshot(path: &Path, stamp: u8) {
    let mut bytes = minimal_png();
    let n = bytes.len();
    bytes.splice(n - 12..n - 12, [0, 0, 0, 1, b't', b'E', b'X', b't', stamp, 0, 0, 0, 0]);
    fs::write(path, bytes).unwrap();
    let before = std::time::SystemTime::now() - Duration::from_secs(600);
    fs::File::options().write(true).open(path).unwrap().set_modified(before).unwrap();
}

/// Steps the engine until the condition is met or the deadline passes.
fn run_until(engine: &mut Engine, deadline: Duration, mut ready: impl FnMut(&Engine) -> bool) -> bool {
    let end = Instant::now() + deadline;
    loop {
        let step = engine.step();
        if ready(engine) {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        if !step.busy {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn idle(engine: &Engine) -> bool {
    engine.state().collecting.is_none()
}

#[test]
fn collects_everything_already_there() {
    let world = World::new();
    world.prism("Fabric 26.2", &["2026-01-01_10.00.00.png", "2026-01-02_10.00.00.png"]);
    world.prism("Vanilla", &["2026-01-03_10.00.00.png"]);
    let mut engine = world.engine();

    // Before choosing a folder it already knows what there is, but copies nothing.
    let state = engine.state();
    assert!(!state.configured);
    assert_eq!(state.sources.len(), 2);
    assert_eq!(state.screenshots_found, 3);
    engine.step();
    assert!(world.in_destination().is_empty());

    engine.set_destination(&world.destination).unwrap();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 3 && idle(m)));
    assert_eq!(
        world.in_destination(),
        vec!["2026-01-01_10.00.00.png", "2026-01-02_10.00.00.png", "2026-01-03_10.00.00.png"]
    );
}

#[test]
fn collects_a_screenshot_just_taken() {
    let world = World::new();
    let shots = world.prism("Fabric 26.2", &[]);
    let mut engine = world.engine();
    engine.set_destination(&world.destination).unwrap();
    assert!(run_until(&mut engine, Duration::from_secs(5), idle));

    // The game writes the file in two steps; half written it is not copied.
    let fresh = shots.join("2026-12-09_14.32.05.png");
    let bytes = minimal_png();
    fs::write(&fresh, &bytes[..20]).unwrap();
    assert!(!run_until(&mut engine, Duration::from_millis(1500), |m| m.state().in_destination > 0));
    fs::write(&fresh, &bytes).unwrap();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 1));
    assert_eq!(fs::read(world.destination.join("2026-12-09_14.32.05.png")).unwrap(), bytes);
}

#[test]
fn a_screenshot_deleted_from_the_destination_does_not_return() {
    let world = World::new();
    world.prism("Fabric 26.2", &["a.png", "b.png"]);
    {
        let mut engine = world.engine();
        engine.set_destination(&world.destination).unwrap();
        assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 2 && idle(m)));
        engine.save_all();
    }
    fs::remove_file(world.destination.join("a.png")).unwrap();

    // When the app opens again it goes through everything, but remembers what it already collected.
    let mut engine = world.engine();
    assert!(engine.state().configured);
    assert!(run_until(&mut engine, Duration::from_secs(2), |m| m.state().sources[0].screenshots == 2));
    assert!(!run_until(&mut engine, Duration::from_secs(2), |m| m.state().in_destination != 1));
    assert_eq!(world.in_destination(), vec!["b.png"]);
}

#[test]
fn collects_what_was_taken_while_the_app_was_closed() {
    let world = World::new();
    let shots = world.prism("Fabric 26.2", &["a.png"]);
    {
        let mut engine = world.engine();
        engine.set_destination(&world.destination).unwrap();
        assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 1 && idle(m)));
        engine.save_all();
    }
    screenshot(&shots.join("b.png"), 7);
    world.prism("New instance", &["c.png"]);

    let mut engine = world.engine();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 3 && idle(m)));
    assert_eq!(world.in_destination(), vec!["a.png", "b.png", "c.png"]);
}

#[test]
fn a_disabled_folder_is_not_collected() {
    let world = World::new();
    world.prism("Si", &["yes.png"]);
    world.prism("No", &["no.png"]);
    let mut engine = world.engine();
    let off_id = engine.state().sources.iter().find(|f| f.name == "No").unwrap().id.clone();
    engine.set_source_active(&off_id, false);
    engine.set_destination(&world.destination).unwrap();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 1 && idle(m)));
    assert_eq!(world.in_destination(), vec!["yes.png"]);

    // When it is turned on later, it catches up.
    engine.set_source_active(&off_id, true);
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 2 && idle(m)));
    assert_eq!(world.in_destination(), vec!["no.png", "yes.png"]);
}

#[test]
fn detects_an_instance_created_later() {
    let world = World::new();
    world.prism("First", &["a.png"]);
    let mut engine = world.engine();
    engine.set_destination(&world.destination).unwrap();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 1 && idle(m)));

    world.prism("Second", &["b.png"]);
    engine.sync_now();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 2 && idle(m)));
    assert_eq!(engine.state().sources.len(), 2);
}

#[test]
fn folder_added_by_hand() {
    let world = World::new();
    let portable = world.base.join("D/Portable/my-pack");
    fs::create_dir_all(portable.join(".minecraft/screenshots")).unwrap();
    fs::write(portable.join(".minecraft/options.txt"), "fov:0.0\n").unwrap();
    screenshot(&portable.join(".minecraft/screenshots/p.png"), 1);

    let mut engine = world.engine();
    engine.set_destination(&world.destination).unwrap();
    // The instance folder will do, it does not have to be the screenshots one.
    assert_eq!(engine.add_manual(&portable).unwrap(), "my-pack");
    assert!(engine.add_manual(&portable).is_err(), "it is not added twice");
    assert!(engine.add_manual(&world.base.join("missing")).is_err());
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 1 && idle(m)));

    // It is remembered after a restart and can be removed.
    engine.save_all();
    drop(engine);
    let mut engine = world.engine();
    let sources = engine.state().sources;
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].origin, Origin::Manual);
    engine.remove_source(&sources[0].id);
    assert!(engine.state().sources.is_empty());
}

#[test]
fn the_destination_cannot_be_a_screenshots_folder() {
    let world = World::new();
    let shots = world.prism("Fabric 26.2", &["a.png"]);
    let mut engine = world.engine();
    assert!(engine.set_destination(&shots).is_err());
    assert!(engine.set_destination(Path::new("relative")).is_err());
    assert!(!engine.state().configured);
}

#[test]
fn changing_the_destination_collects_everything_there() {
    let world = World::new();
    world.prism("Fabric 26.2", &["a.png", "b.png"]);
    let mut engine = world.engine();
    engine.set_destination(&world.destination).unwrap();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 2 && idle(m)));

    let other = world.base.join("Elsewhere");
    engine.set_destination(&other).unwrap();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 2 && idle(m)));
    let mut names: Vec<String> =
        fs::read_dir(&other).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, vec!["a.png", "b.png"]);
}

#[test]
fn moving_empties_the_instance_folder() {
    let world = World::new();
    let shots = world.prism("Fabric 26.2", &["a.png"]);
    let mut engine = world.engine();
    assert!(engine.set_option("move_files", true));
    assert!(!engine.set_option("made_up", true));
    assert!(!engine.state().find_players, "only if the user asks for it");
    assert!(engine.set_option("find_players", true) && engine.state().find_players);
    engine.set_destination(&world.destination).unwrap();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 1 && idle(m)));
    assert!(!shots.join("a.png").exists());
    assert!(world.destination.join("a.png").exists());
}

#[test]
fn bedrock_is_collected_from_subfolders() {
    let world = World::new();
    let shots = world.base.join("Roaming/Minecraft Bedrock/Users/123/games/com.mojang/Screenshots/456");
    fs::create_dir_all(&shots).unwrap();
    let jpeg = shots.join("5ea5248e-c9e9-41a9-bd91-cb62ab0c7deb.jpeg");
    fs::write(&jpeg, [0xFF, 0xD8, 1, 2, 3, 0xFF, 0xD9]).unwrap();
    fs::write(shots.join("5ea5248e-c9e9-41a9-bd91-cb62ab0c7deb.json"), "{}").unwrap();
    let before = std::time::SystemTime::now() - Duration::from_secs(600);
    fs::File::options().write(true).open(&jpeg).unwrap().set_modified(before).unwrap();

    let mut engine = world.engine();
    engine.set_destination(&world.destination).unwrap();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 1 && idle(m)));
    let names = world.in_destination();
    assert_eq!(names.len(), 1);
    assert!(names[0].ends_with(".jpeg") && names[0].starts_with("20"), "{names:?}");
}

#[test]
fn imports_hand_saved_screenshots_without_duplicates() {
    let world = World::new();
    let shots = world.prism("Fabric 26.2", &["2026-01-01_10.00.00.png", "2026-01-02_10.00.00.png"]);
    let mut engine = world.engine();
    let in_phase = |m: &Engine, phase: ImportPhase| m.state().import.is_some_and(|t| t.phase == phase);

    // Folder where the user copied screenshots by hand: two that are still in the instance (one
    // under another name) and two from an instance that is gone.
    let folder = world.base.join("Desktop").join("minecraft_screenshots");
    fs::create_dir_all(&folder).unwrap();
    fs::copy(shots.join("2026-01-01_10.00.00.png"), folder.join("2026-01-01_10.00.00.png")).unwrap();
    fs::copy(shots.join("2026-01-02_10.00.00.png"), folder.join("my house.png")).unwrap();
    screenshot(&folder.join("2025-06-01_09.00.00.png"), 50);
    screenshot(&folder.join("2025-06-02_09.00.00.png"), 51);

    assert!(engine.check_folder(&folder).is_err(), "without a library folder there is nothing to compare with");
    engine.set_destination(&world.destination).unwrap();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 2 && idle(m)));
    assert!(engine.check_folder(&shots).is_err(), "the folder of an instance is already collected on its own");

    // The check counts, but does not copy.
    engine.check_folder(&folder).unwrap();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| in_phase(m, ImportPhase::Ready)));
    let revision = engine.state().import.unwrap();
    assert_eq!((revision.total, revision.new_count, revision.repeated), (4, 2, 2));
    assert_eq!(revision.name, "minecraft_screenshots");
    assert_eq!(world.in_destination().len(), 2);

    assert!(engine.confirm_import());
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| in_phase(m, ImportPhase::Finished)));
    let state = engine.state();
    assert_eq!(state.import.as_ref().map(|t| (t.copied, t.failed)), Some((2, 0)));
    assert_eq!(state.in_destination, 4);
    assert_eq!(
        world.in_destination(),
        vec![
            "2025-06-01_09.00.00.png",
            "2025-06-02_09.00.00.png",
            "2026-01-01_10.00.00.png",
            "2026-01-02_10.00.00.png",
        ]
    );
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 4, "the source folder is not touched");

    // Importing it again adds nothing.
    engine.close_import();
    assert!(engine.state().import.is_none());
    engine.check_folder(&folder).unwrap();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| in_phase(m, ImportPhase::Finished)));
    let rescan = engine.state().import.unwrap();
    assert_eq!((rescan.new_count, rescan.repeated, rescan.copied), (0, 4, 0));
    assert_eq!(world.in_destination().len(), 4);

    // Cancelling a check leaves no trace.
    let other = world.base.join("other");
    fs::create_dir_all(&other).unwrap();
    screenshot(&other.join("x.png"), 90);
    engine.check_folder(&other).unwrap();
    assert!(run_until(&mut engine, Duration::from_secs(10), |m| in_phase(m, ImportPhase::Ready)));
    engine.close_import();
    assert!(!engine.confirm_import());
    engine.step();
    assert_eq!(world.in_destination().len(), 4);
}

#[test]
fn tells_which_instance_each_screenshot_came_from() {
    let world = World::new();
    world.prism("Fabric 26.2", &["a.png", "b.png"]);
    let gone = world.prism("Old World", &["c.png"]);
    // One the user put in the library folder: nobody collected it.
    fs::create_dir_all(&world.destination).unwrap();
    screenshot(&world.destination.join("mine.png"), 40);
    {
        let mut engine = world.engine();
        engine.set_destination(&world.destination).unwrap();
        assert!(run_until(&mut engine, Duration::from_secs(10), |m| m.state().in_destination == 4 && idle(m)));
        let provenance = engine.provenance();
        let from = |name: &str| provenance.of(name).map(|i| (i.name.as_str(), i.launcher.as_str()));
        assert_eq!(from("a.png"), Some(("Fabric 26.2", "Prism Launcher")));
        assert_eq!(from("c.png"), Some(("Old World", "Prism Launcher")));
        assert_eq!(from("mine.png"), None);
        assert_eq!(provenance.instances.len(), 2);
        engine.save_all();
    }

    // The instance is deleted: its screenshots are still known by the name of its folder.
    fs::remove_dir_all(gone.parent().unwrap().parent().unwrap()).unwrap();
    let engine = world.engine();
    let provenance = engine.provenance();
    assert_eq!(provenance.of("b.png").map(|i| i.name.as_str()), Some("Fabric 26.2"));
    let old = provenance.of("c.png").expect("the folder still says what it was");
    assert!(old.name.eq_ignore_ascii_case("Old World") && old.launcher.is_empty(), "{old:?}");
}
