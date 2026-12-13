//! The threads that look at the screenshots to find out who is in them.
//!
//! They only work if the user wants players to be found, while the window is open and with the
//! lowest priority, to take nothing away from the game. What they find is saved every few seconds:
//! when the window opens again they carry on where they left off.

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use craftshots_core::{Environment, Screenshot};
use craftshots_players::album::{self, Album, NameTag};
use craftshots_players::analysis::Analyzer;
use craftshots_players::game_files::GameFiles;
use craftshots_players::logs::KnownPlayers;
use craftshots_players::registry::Registry;
use eframe::egui;

use crate::common::lock;

const SAVE_INTERVAL: Duration = Duration::from_secs(10);

/// What the analysis is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Phase {
    /// Reading the font and the logs the game has stored.
    #[default]
    Preparing,
    Scanning,
    /// There is no Minecraft to take the font from: names cannot be read.
    NoFont,
}

#[derive(Default)]
struct BoardData {
    album: Album,
    /// Newest first.
    screenshots: Vec<(String, SystemTime)>,
    paths: HashMap<String, PathBuf>,
    known_players: KnownPlayers,
    /// What reads the screenshots, once it is ready: its font says how much room a name takes.
    analyzer: Option<Arc<Analyzer>>,
    phase: Phase,
    /// Screenshots that are yet to be read.
    queue: VecDeque<String>,
    in_progress: usize,
    /// Changes every time any of the above changes.
    version: u64,
    /// The version the queue was made for.
    planned: u64,
    unsaved: bool,
    saved_at: Option<Instant>,
    running: bool,
    close: bool,
}

struct Board {
    data: Mutex<BoardData>,
    wake: Condvar,
    dir: PathBuf,
}

/// The album of players and the threads that fill it in.
pub struct Analysis {
    board: Arc<Board>,
    env: Environment,
    ctx: egui::Context,
}

impl Analysis {
    /// `dir` is the folder where the album is kept.
    pub fn new(ctx: &egui::Context, env: Environment, dir: PathBuf) -> Analysis {
        Analysis { board: Board::open(dir), env, ctx: ctx.clone() }
    }

    /// Saves what was read and ends the threads, letting go of everything they had in memory. It
    /// can be started again.
    pub fn stop(&mut self) {
        self.board.close();
        self.board = Board::open(self.board.dir.clone());
    }

    pub fn version(&self) -> u64 {
        lock(&self.board.data).version
    }

    pub fn phase(&self) -> Phase {
        lock(&self.board.data).phase
    }

    /// Screenshots whose names have not been read yet.
    pub fn unread(&self) -> usize {
        lock(&self.board.data).unread()
    }

    /// Nothing left to look at or to prepare.
    pub fn up_to_date(&self) -> bool {
        let d = lock(&self.board.data);
        d.phase != Phase::Preparing && d.unread() == 0
    }

    /// Everyone found so far.
    pub fn registry(&self) -> Registry {
        lock(&self.board.data).registry()
    }

    /// Changes the album, saves it and puts the threads to work on what is missing.
    pub fn change<R>(&self, f: impl FnOnce(&mut Album) -> R) -> R {
        let mut d = lock(&self.board.data);
        let r = f(&mut d.album);
        d.changed();
        d.unsaved = true;
        self.board.save(&mut d);
        self.board.wake.notify_all();
        r
    }

    pub fn set_screenshots(&self, screenshots: &[Screenshot]) {
        let mut d = lock(&self.board.data);
        d.screenshots = screenshots.iter().map(|c| (c.name.clone(), c.taken_at())).collect();
        d.paths = screenshots.iter().map(|c| (c.name.clone(), c.path.clone())).collect();
        d.changed();
        self.board.wake.notify_all();
    }

    /// Asks for another frame in a while.
    pub fn look_again_in(&self, time: Duration) {
        self.ctx.request_repaint_after(time);
    }

    /// Starts the threads the first time they are needed.
    pub fn start(&self) {
        if std::mem::replace(&mut lock(&self.board.data).running, true) {
            return;
        }
        let (board, env, ctx) = (self.board.clone(), self.env.clone(), self.ctx.clone());
        std::thread::spawn(move || run_workers(&board, &env, &ctx));
    }
}

impl Drop for Analysis {
    fn drop(&mut self) {
        self.board.close();
    }
}

impl Board {
    /// With the album of that folder.
    fn open(dir: PathBuf) -> Arc<Board> {
        let album = Album::load(&dir.join(album::FILE));
        let data = BoardData { album, version: 1, ..BoardData::default() };
        Arc::new(Board { data: Mutex::new(data), wake: Condvar::new(), dir })
    }

    /// Tells the threads to finish. From here on nothing else is saved.
    fn close(&self) {
        let mut d = lock(&self.data);
        d.close = true;
        self.save(&mut d);
        self.wake.notify_all();
    }

    fn save(&self, d: &mut BoardData) {
        if d.unsaved {
            // If it fails (disk full, no permission) it is tried again with the next change.
            d.unsaved = d.album.save(&self.dir.join(album::FILE)).is_err();
            d.saved_at = Some(Instant::now());
        }
    }

    /// Waits until there is a screenshot to look at. `None` if it is time to finish.
    fn next_job(&self) -> Option<(String, PathBuf)> {
        let mut d = lock(&self.data);
        loop {
            if d.close {
                return None;
            }
            if let Some(job) = d.next() {
                return Some(job);
            }
            self.save(&mut d);
            d = self.wake.wait(d).unwrap_or_else(|e| e.into_inner());
        }
    }
}

impl BoardData {
    /// Something else is known: what was left to do may no longer be the same.
    fn changed(&mut self) {
        self.version += 1;
        self.queue.clear();
    }

    fn unread(&self) -> usize {
        self.paths.keys().filter(|name| self.album.is_unread(name)).count()
    }

    fn list(&self) -> Vec<(&str, SystemTime)> {
        self.screenshots.iter().map(|(name, taken_at)| (name.as_str(), *taken_at)).collect()
    }

    fn registry(&self) -> Registry {
        let font = self.analyzer.as_deref().and_then(Analyzer::font);
        Registry::build(&self.album, &self.known_players, &self.list(), font)
    }

    /// The next screenshot to read, the newest first, with its file.
    fn next(&mut self) -> Option<(String, PathBuf)> {
        if self.queue.is_empty() && self.in_progress == 0 && self.planned != self.version {
            let unread = self.screenshots.iter().map(|(name, _)| name).filter(|name| self.album.is_unread(name));
            self.queue = unread.cloned().collect();
            self.planned = self.version;
        }
        let screenshot = self.queue.pop_front()?;
        let path = self.paths.get(&screenshot)?.clone();
        self.in_progress += 1;
        Some((screenshot, path))
    }

    fn record(&mut self, screenshot: &str, names: Vec<NameTag>) {
        self.album.record(screenshot, names);
        self.in_progress -= 1;
        self.version += 1;
        self.unsaved = true;
    }
}

fn run_workers(board: &Board, env: &Environment, ctx: &egui::Context) {
    low_priority();
    let game_files = GameFiles::search(env);
    let (analyzer, known_players) = std::thread::scope(|s| {
        let known_players = s.spawn(|| {
            low_priority();
            KnownPlayers::read(&game_files)
        });
        let analyzer = Arc::new(Analyzer::prepare(&game_files));
        (analyzer, known_players.join().unwrap_or_default())
    });
    {
        let mut d = lock(&board.data);
        d.known_players = known_players;
        d.analyzer = Some(analyzer.clone());
        d.phase = if analyzer.can_read() { Phase::Scanning } else { Phase::NoFont };
        d.changed();
        ctx.request_repaint();
    }
    // Without the font nothing would be found, and the screenshots would be left as read.
    if !analyzer.can_read() {
        return;
    }

    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 3).clamp(1, 4);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                low_priority();
                while let Some((screenshot, path)) = board.next_job() {
                    // One odd screenshot must not stop the analysis of the rest.
                    let names = catch_unwind(AssertUnwindSafe(|| analyzer.look(&path))).unwrap_or_default();
                    let mut d = lock(&board.data);
                    d.record(&screenshot, names);
                    // Once closed, the album may already be in someone else's hands.
                    if !d.close && d.saved_at.is_none_or(|t| t.elapsed() > SAVE_INTERVAL) {
                        board.save(&mut d);
                    }
                    let is_last = d.in_progress == 0;
                    drop(d);
                    if is_last {
                        board.wake.notify_all();
                    }
                    ctx.request_repaint();
                }
            });
        }
    });
}

/// This thread only works when nobody else needs the processor or the disk.
fn low_priority() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
        SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(names: &[&str]) -> BoardData {
        BoardData {
            screenshots: names.iter().map(|n| (n.to_string(), SystemTime::UNIX_EPOCH)).collect(),
            paths: names.iter().map(|n| (n.to_string(), PathBuf::from(n))).collect(),
            version: 1,
            ..BoardData::default()
        }
    }

    #[test]
    fn every_screenshot_is_read_once() {
        let mut d = board(&["c", "b", "a"]);
        assert_eq!(d.unread(), 3);
        let first = d.next().unwrap().0;
        let second = d.next().unwrap().0;
        assert_eq!((first.as_str(), second.as_str()), ("c", "b"), "no two threads on the same");
        d.record(&first, Vec::new());
        let third = d.next().unwrap().0;
        assert!(third == "a" && d.next().is_none());
        d.record(&second, Vec::new());
        d.record(&third, Vec::new());
        assert!(d.next().is_none() && d.unread() == 0 && d.album.screenshots.len() == 3);

        // A new screenshot shows up: it is the only one left to read.
        d.screenshots.insert(0, ("d".into(), SystemTime::UNIX_EPOCH));
        d.paths.insert("d".into(), PathBuf::from("d"));
        d.changed();
        assert_eq!((d.unread(), d.next().map(|n| n.0)), (1, Some("d".to_string())));
    }
}
