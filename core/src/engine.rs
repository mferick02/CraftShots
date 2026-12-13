//! The engine: keeps the list of screenshots folders, watches them and copies every new image to
//! the library folder.
//!
//! It has no threads of its own: whoever uses it calls [`Engine::step`] several times a second.
//! Each step does a little work and returns at once.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};

use crate::activity::ActivityLog;
use crate::config::{Config, SavedSource};
use crate::image;
use crate::import::{ImportJob, ImportPhase, UiImport};
use crate::ledger::Ledger;
use crate::paths;
use crate::processes::Detector;
use crate::provenance::Provenance;
use crate::sources::{self, Environment, Origin, Source};

pub const CONFIG_FILE: &str = "settings.json";
pub const LEDGER_FILE: &str = "imported.json";
pub const ACTIVITY_FILE: &str = "activity.log";

/// How often the processes are looked at, and whether the folders are still there.
const POLL_EVERY: Duration = Duration::from_secs(5);
/// How often the launcher folders are looked at again.
const REDISCOVER_EVERY: Duration = Duration::from_secs(30);
/// How often every folder is gone through in case some event was missed.
const RESCAN_EVERY: Duration = Duration::from_secs(300);
/// Time without changes to consider a file finished.
const SETTLED_AFTER: Duration = Duration::from_millis(600);
/// Most work per step, so as not to block whoever asks for the state.
const SLICE: Duration = Duration::from_millis(40);
const SAVE_EVERY: Duration = Duration::from_secs(2);
/// A file this old is no longer being written, whatever its ending.
const OLD: Duration = Duration::from_secs(120);

struct SourceState {
    source: Source,
    active: bool,
    watching: bool,
    exists: bool,
    screenshots: usize,
}

/// File that appeared recently and may still be being written.
struct Pending {
    source: String,
    size: u64,
    changed: Instant,
    seen_at: Instant,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct UiSource {
    pub id: String,
    pub name: String,
    pub launcher: String,
    pub folder: String,
    pub active: bool,
    pub exists: bool,
    pub screenshots: usize,
    pub origin: Origin,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

/// Everything the window needs to draw itself.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct UiState {
    pub configured: bool,
    pub destination: String,
    pub suggested_destination: String,
    /// Images currently in the library folder.
    pub in_destination: usize,
    /// Screenshots in the active instance folders.
    pub screenshots_found: usize,
    pub collecting: Option<Progress>,
    pub move_files: bool,
    pub instance_suffix: bool,
    /// Whether the window has to look for players in the screenshots.
    pub find_players: bool,
    /// Filled in by the app: the core knows nothing about autostart.
    pub autostart: bool,
    pub error: Option<String>,
    pub sources: Vec<UiSource>,
    /// Screenshots of another folder that are being checked or imported.
    pub import: Option<UiImport>,
}

/// Result of an [`Engine::step`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Step {
    /// Something the window shows has changed.
    pub changed: bool,
    /// There is work left in the queue: better call again without waiting.
    pub busy: bool,
}

pub struct Engine {
    config_dir: PathBuf,
    env: Environment,
    config: Config,
    /// `config.destination`, already normalized.
    destination: Option<PathBuf>,
    ledger: Ledger,
    ledger_dirty: Option<Instant>,
    sources: Vec<SourceState>,
    watcher: Option<RecommendedWatcher>,
    events: Receiver<notify::Result<notify::Event>>,
    pending: HashMap<PathBuf, Pending>,
    queue: VecDeque<(PathBuf, String)>,
    queued: HashSet<PathBuf>,
    batch_total: usize,
    batch_done: usize,
    batch_new: usize,
    detect_processes: bool,
    detector: Option<Detector>,
    last_poll: Option<Instant>,
    last_discovery: Option<Instant>,
    last_rescan: Option<Instant>,
    in_destination: usize,
    error: Option<String>,
    announced: HashSet<String>,
    /// Loose folder whose screenshots are being checked or imported.
    import_job: Option<ImportJob>,
    activity: ActivityLog,
}

impl Engine {
    pub fn new(env: Environment) -> Engine {
        Engine::with_options(env, true)
    }

    /// `detect_processes = false` leaves out the detection of the running game; tests use it so as
    /// not to depend on what is open.
    pub fn with_options(env: Environment, detect_processes: bool) -> Engine {
        let config_dir = env.config_dir();
        let config = Config::load(&config_dir.join(CONFIG_FILE));
        let activity = ActivityLog::new(&config_dir.join(ACTIVITY_FILE));
        let destination = config.destination.as_deref().map(paths::normalize);

        let mut ledger = Ledger::load(&config_dir.join(LEDGER_FILE));
        let destination_key = destination.as_deref().map(paths::key).unwrap_or_default();
        if ledger.destination != destination_key {
            ledger = Ledger { destination: destination_key, imported: HashMap::new() };
        }

        let (tx, events) = channel();
        let watcher = match notify::recommended_watcher(tx) {
            Ok(v) => Some(v),
            Err(e) => {
                activity.write_line(&format!("Could not create the folder watcher: {e}"));
                None
            }
        };

        let mut engine = Engine {
            config_dir,
            env,
            config,
            destination,
            ledger,
            ledger_dirty: None,
            sources: Vec::new(),
            watcher,
            events,
            pending: HashMap::new(),
            queue: VecDeque::new(),
            queued: HashSet::new(),
            batch_total: 0,
            batch_done: 0,
            batch_new: 0,
            detect_processes,
            detector: None,
            last_poll: None,
            last_discovery: None,
            last_rescan: None,
            in_destination: 0,
            error: None,
            announced: HashSet::new(),
            import_job: None,
            activity,
        };
        engine.rediscover();
        engine.last_discovery = Some(Instant::now());
        engine.count_destination();
        engine.activity.write_line(&format!("Start: {} known screenshots folders", engine.sources.len()));
        engine
    }

    // ───────────────────────── cycle ─────────────────────────

    /// Does a short stretch of work. It has to be called several times a second.
    pub fn step(&mut self) -> Step {
        let mut changed = false;

        while let Ok(outcome) = self.events.try_recv() {
            if let Ok(event) = outcome {
                self.on_event(event);
            }
        }

        if due(&mut self.last_discovery, REDISCOVER_EVERY) {
            changed |= self.rediscover();
        }
        if due(&mut self.last_poll, POLL_EVERY) {
            changed |= self.poll_processes();
            changed |= self.update_watches();
        }
        if self.queue.is_empty() && due(&mut self.last_rescan, RESCAN_EVERY) {
            self.queue_all();
            changed |= self.count_destination();
        }

        changed |= self.check_pending();

        if !self.queue.is_empty() {
            let limit = Instant::now() + SLICE;
            while Instant::now() < limit {
                let Some((path, id)) = self.queue.pop_front() else { break };
                self.queued.remove(&path);
                self.batch_done += 1;
                self.process_file(&path, &id, true);
            }
            changed = true;
            if self.queue.is_empty() {
                if self.batch_new > 0 {
                    let count_text = match self.batch_new {
                        1 => "1 screenshot collected".to_string(),
                        n => format!("{n} screenshots collected"),
                    };
                    self.activity.write_line(&format!("Rescan finished: {count_text}"));
                }
                self.batch_total = 0;
                self.batch_done = 0;
                self.batch_new = 0;
                self.count_destination();
                self.save_ledger();
            }
        }

        changed |= self.advance_import();

        if self.ledger_dirty.is_some_and(|t| t.elapsed() >= SAVE_EVERY) {
            self.save_ledger();
        }

        let importing = self.import_job.as_ref().is_some_and(ImportJob::working);
        Step { changed, busy: !self.queue.is_empty() || importing }
    }

    /// Gives a stretch of work to the folder being checked or imported.
    fn advance_import(&mut self) -> bool {
        let Some(import_job) = self.import_job.as_mut() else {
            return false;
        };
        let before = import_job.state();
        if !import_job.advance(SLICE) {
            return false;
        }
        let now = import_job.state();
        self.in_destination += now.copied - before.copied;
        if now.phase == ImportPhase::Finished {
            let folder = import_job.folder().display().to_string();
            let text = if now.new_count == 0 {
                format!("Checked {folder}: its {} screenshots were here already", now.total)
            } else {
                format!(
                    "Imported from {folder}: {} copied, {} already here, {} with errors",
                    now.copied, now.repeated, now.failed
                )
            };
            self.activity.write_line(&text);
            self.count_destination();
        }
        true
    }

    /// Saves what is pending; called when the app closes.
    pub fn save_all(&mut self) {
        self.save_ledger();
    }

    // ───────────────────────── user requests ─────────────────────────

    /// Sets the folder where the screenshots are gathered and starts gathering them.
    pub fn set_destination(&mut self, path: &Path) -> Result<(), String> {
        if path.as_os_str().is_empty() {
            return Err("Choose a folder.".into());
        }
        if !path.is_absolute() {
            return Err("Write the full path of the folder.".into());
        }
        fs::create_dir_all(path).map_err(|e| format!("Could not create the folder: {e}"))?;
        let destination = paths::normalize(path);
        if let Some(ef) = self.sources.iter().find(|ef| paths::is_within(&destination, &ef.source.folder)) {
            return Err(format!(
                "That is the screenshots folder of “{}”. Choose another one to gather them in.",
                ef.source.name
            ));
        }
        let test = destination.join(".craftshots.test");
        fs::write(&test, b"").map_err(|e| format!("Cannot write to that folder: {e}"))?;
        let _ = fs::remove_file(&test);

        let key = paths::key(&destination);
        if self.ledger.destination != key {
            self.ledger = Ledger { destination: key, imported: HashMap::new() };
            self.save_ledger();
        }
        self.activity.write_line(&format!("Destination folder: {}", destination.display()));
        self.config.destination = Some(destination.clone());
        self.destination = Some(destination);
        self.save_config();

        self.queue.clear();
        self.queued.clear();
        self.pending.clear();
        self.import_job = None;
        self.batch_total = 0;
        self.batch_done = 0;
        self.batch_new = 0;
        self.error = None;
        self.count_destination();
        self.update_watches();
        self.queue_all();
        self.last_rescan = Some(Instant::now());
        Ok(())
    }

    /// Changes an option (`move_files`, `instance_suffix` or `find_players`). Returns whether it exists.
    pub fn set_option(&mut self, name: &str, value: bool) -> bool {
        match name {
            "move_files" => self.config.move_files = value,
            "instance_suffix" => self.config.instance_suffix = value,
            "find_players" => self.config.find_players = value,
            _ => return false,
        }
        self.save_config();
        true
    }

    /// Turns a screenshots folder on or off.
    pub fn set_source_active(&mut self, id: &str, active: bool) {
        let Some(ef) = self.sources.iter_mut().find(|ef| ef.source.id == id) else {
            return;
        };
        ef.active = active;
        self.config.disabled.retain(|d| d != id);
        if !active {
            self.config.disabled.push(id.to_string());
        }
        self.save_config();
        self.update_watches();
    }

    /// Adds a folder chosen by the user: the one of the instance, the one of the game or
    /// `screenshots` itself will do. Returns the name it was given.
    pub fn add_manual(&mut self, path: &Path) -> Result<String, String> {
        if !path.is_dir() {
            return Err("That folder does not exist.".into());
        }
        let path = paths::normalize(path);
        let is_screenshots =
            path.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("screenshots"));
        let (folder, name) = if is_screenshots {
            let game = path.parent().unwrap_or(&path).to_path_buf();
            (path.clone(), sources::game_name(&game))
        } else if let Some(game) = sources::game_in(&path) {
            (game.join("screenshots"), sources::game_name(&game))
        } else if path.join("screenshots").is_dir() {
            (path.join("screenshots"), sources::game_name(&path))
        } else if !list_images(&path, false).is_empty() {
            (path.clone(), sources::game_name(&path))
        } else {
            return Err("No Minecraft instance or screenshots were found in that folder.".into());
        };
        let source = Source::new(&name, "Added by hand", &folder, Origin::Manual, false);
        if let Some(destination) = &self.destination {
            if paths::is_within(&source.folder, destination) || paths::is_within(destination, &source.folder) {
                return Err("That is the folder where the screenshots are gathered.".into());
            }
        }
        if self.sources.iter().any(|ef| ef.source.id == source.id) {
            return Err("That folder is already on the list.".into());
        }
        self.activity.write_line(&format!("Folder added by hand: {}", source.folder.display()));
        self.config.extra_sources.push(saved_source(&source));
        self.config.disabled.retain(|d| d != &source.id);
        self.save_config();
        self.add_source(source);
        self.update_watches();
        Ok(name)
    }

    /// Removes a folder added by hand or detected with the game running.
    pub fn remove_source(&mut self, id: &str) {
        let Some(i) = self.sources.iter().position(|ef| ef.source.id == id) else {
            return;
        };
        if self.sources[i].source.origin == Origin::Launcher {
            return;
        }
        let ef = self.sources.remove(i);
        if ef.watching {
            if let Some(v) = self.watcher.as_mut() {
                let _ = v.unwatch(&ef.source.folder);
            }
        }
        self.config.extra_sources.retain(|g| paths::key(&paths::normalize(&g.folder)) != id);
        self.config.disabled.retain(|d| d != id);
        self.save_config();
    }

    /// Starts checking a folder where the user kept screenshots by hand. It copies nothing: it only
    /// counts which ones are missing from the library folder. The result is in [`UiState::import`].
    pub fn check_folder(&mut self, path: &Path) -> Result<(), String> {
        let Some(destination) = self.destination.clone() else {
            return Err("First choose the folder to gather the screenshots in.".into());
        };
        if self.import_job.as_ref().is_some_and(|t| t.phase() == ImportPhase::Copying) {
            return Err("Wait until the previous folder has been imported.".into());
        }
        let normal = paths::normalize(path);
        if let Some(ef) = self.sources.iter().find(|ef| ef.active && paths::is_within(&normal, &ef.source.folder)) {
            let name = &ef.source.name;
            return Err(format!("That folder belongs to “{name}”: its screenshots are collected on their own."));
        }
        self.import_job = Some(ImportJob::new(&normal, &destination)?);
        Ok(())
    }

    /// The user saw the check and accepts: the missing screenshots are copied.
    pub fn confirm_import(&mut self) -> bool {
        self.import_job.as_mut().is_some_and(ImportJob::confirm)
    }

    /// Discards the check, stops the copy or dismisses the summary already read. What was already
    /// copied stays in the library folder.
    pub fn close_import(&mut self) {
        if self.import_job.take().is_some() {
            self.count_destination();
        }
    }

    /// Goes through every folder now.
    pub fn sync_now(&mut self) {
        self.rediscover();
        self.update_watches();
        self.queue_all();
        self.count_destination();
    }

    /// Counts the library folder again: the window deleted or restored a screenshot.
    pub fn recount(&mut self) {
        self.count_destination();
    }

    pub fn destination(&self) -> Option<&Path> {
        self.destination.as_deref()
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn state(&self) -> UiState {
        UiState {
            configured: self.destination.is_some(),
            destination: self.destination.as_ref().map(|d| d.display().to_string()).unwrap_or_default(),
            suggested_destination: self.env.suggested_destination().display().to_string(),
            in_destination: self.in_destination,
            screenshots_found: self.sources.iter().filter(|ef| ef.active).map(|ef| ef.screenshots).sum(),
            collecting: (self.batch_total > 0)
                .then_some(Progress { done: self.batch_done.min(self.batch_total), total: self.batch_total }),
            move_files: self.config.move_files,
            instance_suffix: self.config.instance_suffix,
            find_players: self.config.find_players,
            autostart: false,
            error: self.error.clone(),
            sources: self
                .sources
                .iter()
                .map(|ef| UiSource {
                    id: ef.source.id.clone(),
                    name: ef.source.name.clone(),
                    launcher: ef.source.launcher.clone(),
                    folder: ef.source.folder.display().to_string(),
                    active: ef.active,
                    exists: ef.exists,
                    screenshots: ef.screenshots,
                    origin: ef.source.origin,
                })
                .collect(),
            import: self.import_job.as_ref().map(ImportJob::state),
        }
    }

    /// Which instance each screenshot in the library folder came from.
    pub fn provenance(&self) -> Provenance {
        Provenance::build(&self.ledger, self.sources.iter().map(|ef| &ef.source))
    }

    // ───────────────────────── folders ─────────────────────────

    /// Looks for the launcher folders again and updates the list.
    fn rediscover(&mut self) -> bool {
        let mut changed = false;
        let mut found = sources::discover(&self.env);

        // Saved folders are kept, unless a launcher already knows them.
        let mut still_there = Vec::new();
        for g in &self.config.extra_sources {
            let f = Source::new(&g.name, &g.launcher, &g.folder, g.origin, g.recursive);
            if found.iter().any(|e| e.id == f.id) {
                continue;
            }
            still_there.push(g.clone());
            found.push(f);
        }
        if still_there.len() != self.config.extra_sources.len() {
            self.config.extra_sources = still_there;
            self.save_config();
        }

        // Out with the ones that no longer exist (deleted instances).
        let mut i = 0;
        while i < self.sources.len() {
            if found.iter().any(|e| e.id == self.sources[i].source.id) {
                i += 1;
                continue;
            }
            let ef = self.sources.remove(i);
            if ef.watching {
                if let Some(v) = self.watcher.as_mut() {
                    let _ = v.unwatch(&ef.source.folder);
                }
            }
            self.activity.write_line(&format!("No longer exists: {}", ef.source.folder.display()));
            changed = true;
        }

        for f in found {
            match self.sources.iter_mut().find(|ef| ef.source.id == f.id) {
                Some(ef) => {
                    if ef.source != f {
                        ef.source = f;
                        changed = true;
                    }
                }
                None => {
                    self.add_source(f);
                    changed = true;
                }
            }
        }
        changed
    }

    fn add_source(&mut self, source: Source) {
        let active = !self.config.disabled.contains(&source.id);
        let exists = source.folder.is_dir();
        let screenshots = if exists { list_images(&source.folder, source.recursive).len() } else { 0 };
        self.sources.push(SourceState { source, active, watching: false, exists, screenshots });
    }

    /// Looks for a running Minecraft in a folder that is not known yet.
    fn poll_processes(&mut self) -> bool {
        if !self.detect_processes {
            return false;
        }
        if self.detector.is_none() {
            self.detector = Detector::new();
        }
        let Some(detector) = self.detector.as_mut() else {
            return false;
        };
        let mut changed = false;
        for game in detector.poll() {
            let game = paths::normalize(&game);
            let source =
                Source::of_game(&sources::game_name(&game), "Detected while playing", &game, Origin::Running);
            if self.sources.iter().any(|ef| ef.source.id == source.id) {
                continue;
            }
            self.activity.write_line(&format!("Running instance detected: {}", game.display()));
            self.config.extra_sources.push(saved_source(&source));
            self.save_config();
            self.add_source(source);
            changed = true;
        }
        changed
    }

    /// Starts or stops watching each folder as appropriate.
    fn update_watches(&mut self) -> bool {
        let mut changed = false;
        let mut to_queue = Vec::new();
        for i in 0..self.sources.len() {
            let folder = self.sources[i].source.folder.clone();
            let exists = folder.is_dir();
            if exists != self.sources[i].exists {
                self.sources[i].exists = exists;
                changed = true;
            }
            let clashes = self
                .destination
                .as_ref()
                .is_some_and(|d| paths::is_within(&folder, d) || paths::is_within(d, &folder));
            let wants = self.destination.is_some() && self.sources[i].active && exists && !clashes;
            let watching = self.sources[i].watching;
            if wants && !watching {
                let mode =
                    if self.sources[i].source.recursive {
                        RecursiveMode::Recursive
                    } else {
                        RecursiveMode::NonRecursive
                    };
                let outcome = match self.watcher.as_mut() {
                    Some(v) => v.watch(&folder, mode),
                    None => Ok(()), // without a watcher there are still the periodic rescans
                };
                match outcome {
                    Ok(()) => {
                        self.sources[i].watching = true;
                        to_queue.push(i);
                        changed = true;
                    }
                    Err(e) => {
                        if self.announced.insert(self.sources[i].source.id.clone()) {
                            self.activity.write_line(&format!("Could not watch {}: {e}", folder.display()));
                        }
                    }
                }
            } else if !wants && watching {
                if let Some(v) = self.watcher.as_mut() {
                    let _ = v.unwatch(&folder);
                }
                self.sources[i].watching = false;
                changed = true;
            }
        }
        for i in to_queue {
            self.queue_source(i);
        }
        changed
    }

    fn queue_all(&mut self) {
        for i in 0..self.sources.len() {
            if self.sources[i].watching {
                self.queue_source(i);
            }
        }
    }

    /// Queues the images of a folder that have not been collected yet.
    fn queue_source(&mut self, i: usize) {
        let folder = self.sources[i].source.folder.clone();
        let recursive = self.sources[i].source.recursive;
        let id = self.sources[i].source.id.clone();
        let list = list_images(&folder, recursive);
        self.sources[i].screenshots = list.len();
        for (path, meta) in list {
            if self.ledger.imported.contains_key(&Ledger::key(&path, &meta)) {
                continue;
            }
            if self.pending.contains_key(&path) || !self.queued.insert(path.clone()) {
                continue;
            }
            self.queue.push_back((path, id.clone()));
            self.batch_total += 1;
        }
    }

    fn count_destination(&mut self) -> bool {
        let n = match &self.destination {
            Some(d) => list_images(d, false).len(),
            None => 0,
        };
        let changed = n != self.in_destination;
        self.in_destination = n;
        changed
    }

    // ───────────────────────── new files ─────────────────────────

    fn on_event(&mut self, event: notify::Event) {
        if !matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_) | EventKind::Any) {
            return;
        }
        for path in event.paths {
            if !image::is_image(&path) {
                continue;
            }
            let Some(id) = self.source_of(&path) else { continue };
            let now = Instant::now();
            self.pending
                .entry(path)
                .and_modify(|p| p.changed = now)
                .or_insert(Pending { source: id, size: 0, changed: now, seen_at: now });
        }
    }

    /// Watched folder a file belongs to.
    fn source_of(&self, path: &Path) -> Option<String> {
        let key = paths::key(path);
        let parent = path.parent().map(paths::key);
        let sep = if cfg!(windows) { '\\' } else { '/' };
        self.sources
            .iter()
            .filter(|ef| ef.watching)
            .find(|ef| {
                let id = &ef.source.id;
                parent.as_ref() == Some(id)
                    || (ef.source.recursive && key.starts_with(id.as_str()) && key[id.len()..].starts_with(sep))
            })
            .map(|ef| ef.source.id.clone())
    }

    /// Collects the files that just appeared and have been fully written.
    fn check_pending(&mut self) -> bool {
        if self.pending.is_empty() {
            return false;
        }
        let now = Instant::now();
        let mut ready_files = Vec::new();
        let mut discard = Vec::new();
        for (path, p) in self.pending.iter_mut() {
            match fs::metadata(path) {
                Ok(meta) if meta.is_file() => {
                    if meta.len() != p.size {
                        p.size = meta.len();
                        p.changed = now;
                        continue;
                    }
                    let settled = now.duration_since(p.changed);
                    if meta.len() > 0 && settled >= SETTLED_AFTER && (image::is_complete(path) || settled >= OLD) {
                        ready_files.push((path.clone(), p.source.clone()));
                    } else if now.duration_since(p.seen_at) > OLD * 2 {
                        discard.push(path.clone());
                    }
                }
                _ => {
                    if now.duration_since(p.seen_at) > Duration::from_secs(10) {
                        discard.push(path.clone());
                    }
                }
            }
        }
        for path in discard {
            self.pending.remove(&path);
        }
        let mut changed = false;
        for (path, id) in ready_files {
            self.pending.remove(&path);
            changed |= self.process_file(&path, &id, false);
        }
        changed
    }

    /// Collects a file if needed. `from_queue` tells that it comes from a rescan and not from a
    /// live event.
    fn process_file(&mut self, path: &Path, id: &str, from_queue: bool) -> bool {
        let Some(destination) = self.destination.clone() else {
            return false;
        };
        let Some(ef) = self.sources.iter_mut().find(|ef| ef.source.id == id) else {
            return false;
        };
        if !ef.active {
            return false;
        }
        let source = ef.source.clone();
        let Ok(meta) = fs::metadata(path) else {
            return false;
        };
        if !meta.is_file() || meta.len() == 0 {
            return false;
        }
        let key = Ledger::key(path, &meta);
        if self.ledger.imported.contains_key(&key) {
            return false;
        }
        if from_queue {
            // In a rescan the file may be half written: let it wait.
            let age = meta.modified().ok().and_then(|t| SystemTime::now().duration_since(t).ok());
            let recent = age.is_none_or(|e| e < Duration::from_secs(2));
            let old = age.is_some_and(|e| e >= OLD);
            if recent || !(old || image::is_complete(path)) {
                let now = Instant::now();
                self.pending.entry(path.to_path_buf()).or_insert(Pending {
                    source: id.to_string(),
                    size: meta.len(),
                    changed: now,
                    seen_at: now,
                });
                return false;
            }
        } else {
            ef.screenshots += 1;
        }

        match collect(path, &meta, &source, &destination, self.config.move_files, self.config.instance_suffix) {
            Ok(imported) => {
                if imported.fresh {
                    self.in_destination += 1;
                    if from_queue {
                        self.batch_new += 1;
                    } else {
                        let line = format!("New screenshot from “{}”: {}", source.name, imported.name);
                        self.activity.write_line(&line);
                    }
                }
                self.ledger.imported.insert(key, imported.name);
                self.ledger_dirty.get_or_insert_with(Instant::now);
                self.error = None;
                true
            }
            Err(Failure::Origin(_)) => false, // tried again in the next rescan
            Err(Failure::Destination(e)) => {
                let text = format!("Could not save to {}: {e}", destination.display());
                if self.error.as_ref() != Some(&text) {
                    self.activity.write_line(&text);
                }
                self.error = Some(text);
                // Without a destination there is no point in going on with the queue; the periodic
                // rescan tries again.
                self.queue.clear();
                self.queued.clear();
                self.pending.clear();
                true
            }
        }
    }

    // ───────────────────────── saving ─────────────────────────

    fn save_config(&mut self) {
        if let Err(e) = self.config.save(&self.config_dir.join(CONFIG_FILE)) {
            self.activity.write_line(&format!("Could not save the configuration: {e}"));
        }
    }

    fn save_ledger(&mut self) {
        self.ledger_dirty = None;
        if let Err(e) = self.ledger.save(&self.config_dir.join(LEDGER_FILE)) {
            self.activity.write_line(&format!("Could not save the list of imported files: {e}"));
        }
    }
}

/// Whether `every` has gone by since the last time (and in that case restarts the count).
fn due(last: &mut Option<Instant>, every: Duration) -> bool {
    let now = Instant::now();
    match last {
        Some(t) if now.duration_since(*t) < every => false,
        _ => {
            *last = Some(now);
            true
        }
    }
}

fn saved_source(source: &Source) -> SavedSource {
    SavedSource {
        folder: source.folder.clone(),
        name: source.name.clone(),
        launcher: source.launcher.clone(),
        origin: source.origin,
        recursive: source.recursive,
    }
}

/// Images in a folder (and in its subfolders if `recursive`), in order.
pub fn list_images(folder: &Path, recursive: bool) -> Vec<(PathBuf, Metadata)> {
    let mut output = Vec::new();
    let mut stack = vec![(folder.to_path_buf(), 0u8)];
    while let Some((dir, level)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for input in entries.flatten() {
            let Ok(meta) = input.metadata() else {
                continue;
            };
            let path = input.path();
            if meta.is_dir() {
                if recursive && level < 4 {
                    stack.push((path, level + 1));
                }
            } else if meta.is_file() && meta.len() > 0 && image::is_image(&path) {
                output.push((path, meta));
            }
        }
    }
    output.sort_by(|a, b| a.0.cmp(&b.0));
    output
}

// ───────────────────────── copying a file ─────────────────────────

/// Result of collecting a file.
#[derive(Debug, PartialEq)]
pub struct ImportedFile {
    /// Name it has in the library folder.
    pub name: String,
    /// `false` if the library folder already had that same file.
    pub fresh: bool,
}

#[derive(Debug)]
pub enum Failure {
    /// The source file could not be read (for example, it is still in use).
    Origin(io::Error),
    /// The library folder does not admit the file.
    Destination(io::Error),
}

/// Takes a file to the library folder without overwriting anything.
///
/// It keeps the original name. If there is a different file with that name it adds the name of the
/// instance; if there is an identical one, it does nothing.
pub fn collect(
    origin: &Path,
    meta: &Metadata,
    source: &Source,
    destination: &Path,
    move_files: bool,
    instance_suffix: bool,
) -> Result<ImportedFile, Failure> {
    if paths::is_within(origin, destination) {
        return Err(Failure::Origin(io::Error::other("the file is already in the library folder")));
    }
    let name = origin
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| Failure::Origin(io::Error::other("path without a file name")))?;
    let (base, ext) = match name.rsplit_once('.') {
        Some((b, e)) => (b.to_string(), e.to_string()),
        None => (name.clone(), String::new()),
    };
    // Bedrock names screenshots with an identifier; they are given the date, as Java does, so that
    // they are in order next to the others.
    let base = if looks_like_uuid(&base) { minecraft_date(meta).unwrap_or(base) } else { base };
    let instance = paths::safe_name(&source.name);
    let with_ext = |s: String| if ext.is_empty() { s } else { format!("{s}.{ext}") };

    fs::create_dir_all(destination).map_err(Failure::Destination)?;
    File::open(origin).map_err(Failure::Origin)?;
    // In a folder that syncs with the cloud the file is really copied: the service may replace or
    // empty its files, and with a hard link that would also reach the original screenshot in the
    // instance.
    let allow_links = !paths::in_cloud(destination);

    let mut candidates = Vec::with_capacity(100);
    if !instance_suffix {
        candidates.push(with_ext(base.clone()));
    }
    candidates.push(with_ext(format!("{base} ({instance})")));
    for n in 2..100 {
        candidates.push(with_ext(format!("{base} ({instance}) {n}")));
    }

    for candidate in candidates {
        let path = destination.join(&candidate);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                transfer(origin, meta, &path, move_files, allow_links).map_err(Failure::Destination)?;
                return Ok(ImportedFile { name: candidate, fresh: true });
            }
            Err(e) => return Err(Failure::Destination(e)),
            Ok(existing) => {
                let same = existing.is_file()
                    && existing.len() == meta.len()
                    && same_content(origin, &path).unwrap_or(false);
                if same {
                    if move_files {
                        let _ = fs::remove_file(origin);
                    }
                    return Ok(ImportedFile { name: candidate, fresh: false });
                }
            }
        }
    }
    Err(Failure::Destination(io::Error::other("there are too many files with the same name")))
}

fn transfer(origin: &Path, meta: &Metadata, destination: &Path, move_files: bool, allow_links: bool) -> io::Result<()> {
    if move_files {
        if fs::rename(origin, destination).is_ok() {
            return Ok(());
        }
        // Another drive: copy and delete the original.
        copy(origin, meta, destination)?;
        let _ = fs::remove_file(origin);
        Ok(())
    } else {
        // On the same drive, a hard link takes no extra space.
        if allow_links && fs::hard_link(origin, destination).is_ok() {
            return Ok(());
        }
        copy(origin, meta, destination)
    }
}

/// Copies with a temporary name and renames it when done, so that a half-written file is never seen
/// in the library folder.
fn copy(origin: &Path, meta: &Metadata, destination: &Path) -> io::Result<()> {
    let mut partial = destination.as_os_str().to_os_string();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let outcome = (|| {
        fs::copy(origin, &partial)?;
        if let Ok(date) = meta.modified() {
            if let Ok(file) = File::options().write(true).open(&partial) {
                let _ = file.set_modified(date);
            }
        }
        fs::rename(&partial, destination)
    })();
    if outcome.is_err() {
        let _ = fs::remove_file(&partial);
    }
    outcome
}

pub(crate) fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let mut fa = File::open(a)?;
    let mut fb = File::open(b)?;
    let mut ba = vec![0u8; 64 * 1024];
    let mut bb = vec![0u8; 64 * 1024];
    loop {
        let na = read_full(&mut fa, &mut ba)?;
        let nb = read_full(&mut fb, &mut bb)?;
        if na != nb || ba[..na] != bb[..nb] {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
    }
}

fn read_full(file: &mut File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut total = 0;
    while total < buffer.len() {
        match file.read(&mut buffer[total..])? {
            0 => break,
            n => total += n,
        }
    }
    Ok(total)
}

fn looks_like_uuid(text: &str) -> bool {
    text.len() == 36
        && text.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// Modification date in the format of Java screenshots: `2026-12-09_14.32.05`.
fn minecraft_date(meta: &Metadata) -> Option<String> {
    let date: chrono::DateTime<chrono::Local> = meta.modified().ok()?.into();
    Some(date.format("%Y-%m-%d_%H.%M.%S").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(name: &str, folder: &Path) -> Source {
        Source::new(name, "Test", folder, Origin::Manual, false)
    }

    fn write_to(path: &Path, content: &[u8]) -> Metadata {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        fs::metadata(path).unwrap()
    }

    #[test]
    fn copies_keeping_the_name() {
        let tmp = tempfile::tempdir().unwrap();
        let origin = tmp.path().join("a/screenshots/2026-12-09_14.32.05.png");
        let meta = write_to(&origin, b"one");
        let destination = tmp.path().join("photos");
        let f = source("A", origin.parent().unwrap());
        let r = collect(&origin, &meta, &f, &destination, false, false).unwrap();
        assert_eq!(r, ImportedFile { name: "2026-12-09_14.32.05.png".into(), fresh: true });
        assert_eq!(fs::read(destination.join(&r.name)).unwrap(), b"one");
        assert!(origin.exists(), "copying does not remove the original");
    }

    #[test]
    fn same_name_with_other_content_gets_the_instance_name() {
        let tmp = tempfile::tempdir().unwrap();
        let destination = tmp.path().join("photos");
        let name = "2026-12-09_14.32.05.png";
        let a = tmp.path().join("a/screenshots").join(name);
        let b = tmp.path().join("b/screenshots").join(name);
        let c = tmp.path().join("c/screenshots").join(name);
        let ma = write_to(&a, b"from a");
        let mb = write_to(&b, b"from b");
        let mc = write_to(&c, b"from c");
        let fa = source("Fabric: 26.2", a.parent().unwrap());
        let fb = source("Fabric: 26.2", b.parent().unwrap());
        assert!(collect(&a, &ma, &fa, &destination, false, false).unwrap().fresh);
        let rb = collect(&b, &mb, &fb, &destination, false, false).unwrap();
        assert_eq!(rb.name, "2026-12-09_14.32.05 (Fabric_ 26.2).png");
        let rc = collect(&c, &mc, &fb, &destination, false, false).unwrap();
        assert_eq!(rc.name, "2026-12-09_14.32.05 (Fabric_ 26.2) 2.png");
        assert_eq!(fs::read(destination.join(name)).unwrap(), b"from a");
        assert_eq!(fs::read(destination.join(&rb.name)).unwrap(), b"from b");
    }

    #[test]
    fn an_identical_file_is_not_duplicated() {
        let tmp = tempfile::tempdir().unwrap();
        let destination = tmp.path().join("photos");
        let a = tmp.path().join("a/screenshots/x.png");
        let b = tmp.path().join("b/screenshots/x.png");
        let ma = write_to(&a, b"same");
        let mb = write_to(&b, b"same");
        collect(&a, &ma, &source("A", a.parent().unwrap()), &destination, false, false).unwrap();
        let r = collect(&b, &mb, &source("B", b.parent().unwrap()), &destination, false, false).unwrap();
        assert_eq!(r, ImportedFile { name: "x.png".into(), fresh: false });
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
    }

    #[test]
    fn without_links_the_copy_is_independent() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a/screenshots/x.png");
        let ma = write_to(&a, b"original");
        let duplicate = tmp.path().join("cloud/x.png");
        fs::create_dir_all(duplicate.parent().unwrap()).unwrap();
        transfer(&a, &ma, &duplicate, false, false).unwrap();
        // Writing over the copy (without replacing the file) must not touch the original.
        let mut opened = File::options().write(true).open(&duplicate).unwrap();
        io::Write::write_all(&mut opened, b"REPLACED").unwrap();
        drop(opened);
        assert_eq!(fs::read(&a).unwrap(), b"original");
        assert_eq!(fs::read(&duplicate).unwrap(), b"REPLACED");
    }

    #[test]
    fn moving_removes_the_original() {
        let tmp = tempfile::tempdir().unwrap();
        let destination = tmp.path().join("photos");
        let a = tmp.path().join("a/screenshots/x.png");
        let ma = write_to(&a, b"content");
        collect(&a, &ma, &source("A", a.parent().unwrap()), &destination, true, false).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read(destination.join("x.png")).unwrap(), b"content");
    }

    #[test]
    fn optional_instance_suffix() {
        let tmp = tempfile::tempdir().unwrap();
        let destination = tmp.path().join("photos");
        let a = tmp.path().join("a/screenshots/x.png");
        let ma = write_to(&a, b"content");
        let r = collect(&a, &ma, &source("My world", a.parent().unwrap()), &destination, false, true).unwrap();
        assert_eq!(r.name, "x (My world).png");
    }

    #[test]
    fn bedrock_screenshots_are_named_by_date() {
        let tmp = tempfile::tempdir().unwrap();
        let destination = tmp.path().join("photos");
        let a = tmp.path().join("b/Screenshots/1/5ea5248e-c9e9-41a9-bd91-cb62ab0c7deb.jpeg");
        let ma = write_to(&a, b"jpeg");
        let r = collect(&a, &ma, &source("Bedrock", &tmp.path().join("b/Screenshots")), &destination, false, false)
            .unwrap();
        let expected = format!("{}.jpeg", minecraft_date(&ma).unwrap());
        assert_eq!(r.name, expected);
        assert_eq!(r.name.len(), "2026-12-09_14.32.05.jpeg".len());
    }

    #[test]
    fn never_touches_a_file_already_in_the_destination() {
        let tmp = tempfile::tempdir().unwrap();
        let destination = tmp.path().join("photos");
        let inside = destination.join("x.png");
        let m = write_to(&inside, b"content");
        let r = collect(&inside, &m, &source("A", &destination), &destination, true, false);
        assert!(matches!(r, Err(Failure::Origin(_))));
        assert!(inside.exists());
    }
}
