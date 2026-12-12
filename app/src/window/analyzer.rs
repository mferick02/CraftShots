//! The threads that look at the screenshots to find out who is in them.
//!
//! They only work while the window is open and with the lowest priority, to take nothing away from
//! the game. What they find is saved every few seconds: when the window opens again they carry on
//! where they left off.

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use craftshots_core::{Environment, Screenshot};
use craftshots_players::album::{self, Album, Job, Outcome};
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
    /// Reading the font, the skins and the logs the game has stored.
    #[default]
    Preparing,
    Scanning,
    /// There is no Minecraft to take the font from: names cannot be read.
    NoFont,
}

/// How much is left to look at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    /// Screenshots whose names have not been read yet.
    pub unread: usize,
    /// Screenshots, read already, where someone in particular is being searched for.
    pub searching: usize,
}

#[derive(Default)]
struct BoardData {
    album: Album,
    /// Newest first.
    screenshots: Vec<(String, SystemTime)>,
    paths: HashMap<String, PathBuf>,
    known_players: KnownPlayers,
    phase: Phase,
    queue: VecDeque<Job>,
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
    /// `dir` is the folder where the album and the skins are kept.
    pub fn new(ctx: &egui::Context, env: Environment, dir: PathBuf) -> Analysis {
        let album = Album::load(&dir.join(album::FILE));
        let data = BoardData { album, version: 1, ..BoardData::default() };
        let board = Arc::new(Board { data: Mutex::new(data), wake: Condvar::new(), dir });
        Analysis { board, env, ctx: ctx.clone() }
    }

    pub fn skins_folder(&self) -> PathBuf {
        self.board.dir.join(album::SKINS_FOLDER)
    }

    pub fn version(&self) -> u64 {
        lock(&self.board.data).version
    }

    pub fn phase(&self) -> Phase {
        lock(&self.board.data).phase
    }

    pub fn progress(&self) -> Progress {
        lock(&self.board.data).progress()
    }

    /// Nothing left to look at or to prepare.
    pub fn up_to_date(&self) -> bool {
        let d = lock(&self.board.data);
        d.phase != Phase::Preparing && d.planned == d.version && d.progress() == Progress::default()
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
        let mut d = lock(&self.board.data);
        d.close = true;
        self.board.save(&mut d);
        self.board.wake.notify_all();
    }
}

impl Board {
    fn save(&self, d: &mut BoardData) {
        if d.unsaved {
            // If it fails (disk full, no permission) it is tried again with the next change.
            d.unsaved = d.album.save(&self.dir.join(album::FILE)).is_err();
            d.saved_at = Some(Instant::now());
        }
    }

    /// Waits until there is a screenshot to look at. `None` if it is time to finish.
    fn next_job(&self) -> Option<(Job, PathBuf, SystemTime)> {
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

    fn progress(&self) -> Progress {
        let unread = self.paths.keys().filter(|name| !self.album.screenshots.contains_key(*name)).count();
        Progress { unread, searching: if unread == 0 { self.queue.len() + self.in_progress } else { 0 } }
    }

    fn list(&self) -> Vec<(&str, SystemTime)> {
        self.screenshots.iter().map(|(name, taken_at)| (name.as_str(), *taken_at)).collect()
    }

    fn registry(&self) -> Registry {
        Registry::build(&self.album, &self.known_players, &self.list())
    }

    /// The next screenshot to look at. What is worth looking for depends on what was found in the
    /// others, so it is only thought over when everything planned is done.
    fn next(&mut self) -> Option<(Job, PathBuf, SystemTime)> {
        if self.queue.is_empty() && self.in_progress == 0 && self.planned != self.version {
            self.queue = self.registry().jobs(&self.album, &self.list()).into();
            self.planned = self.version;
        }
        let job = self.queue.pop_front()?;
        let taken_at = self.screenshots.iter().find(|(name, _)| *name == job.screenshot)?.1;
        let path = self.paths.get(&job.screenshot)?.clone();
        self.in_progress += 1;
        Some((job, path, taken_at))
    }

    fn record(&mut self, outcome: Outcome) {
        self.album.record(outcome);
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
        let analyzer = Analyzer::prepare(&game_files, &board.dir);
        (analyzer, known_players.join().unwrap_or_default())
    });
    {
        let mut d = lock(&board.data);
        d.known_players = known_players;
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
                while let Some((job, path, taken_at)) = board.next_job() {
                    let duplicate = job.clone();
                    // One odd screenshot must not stop the analysis of the rest.
                    let outcome = catch_unwind(AssertUnwindSafe(|| analyzer.look(&path, taken_at, job)))
                        .unwrap_or_else(|_| Outcome { job: duplicate, ..Outcome::default() });
                    let mut d = lock(&board.data);
                    d.record(outcome);
                    if d.saved_at.is_none_or(|t| t.elapsed() > SAVE_INTERVAL) {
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
    use craftshots_players::album::NameTag;
    use craftshots_players::nametag::Hit;
    use craftshots_players::reader::Certainty;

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
    fn reads_everything_before_searching_for_anyone() {
        let mut d = board(&["c", "b", "a"]);
        assert_eq!(d.progress(), Progress { unread: 3, searching: 0 });
        let first = d.next().unwrap().0;
        let second = d.next().unwrap().0;
        assert_eq!((first.screenshot.as_str(), second.screenshot.as_str()), ("c", "b"), "no two threads on the same");
        let place = Hit { similarity: 0.99, x: 1.0, y: 1.0, scale: 3.0, width: 20.0 };
        let anna =
            NameTag { text: "Anna".into(), certainty: Certainty::Alone, place, skin: None, searched: false };
        d.record(Outcome { job: first, names: vec![anna], ..Outcome::default() });
        let third = d.next().unwrap().0;
        assert!(third.read && d.next().is_none(), "the others are still busy: nothing new is planned yet");
        d.record(Outcome { job: second, ..Outcome::default() });
        assert!(d.next().is_none());
        d.record(Outcome { job: third, ..Outcome::default() });

        // Everything is read: Anna is searched for in the other two, once.
        let mut searched = Vec::new();
        while let Some((job, ..)) = d.next() {
            assert_eq!((job.read, &job.names[..]), (false, &["Anna".to_string()][..]));
            searched.push(job.screenshot.clone());
            d.record(Outcome { job, ..Outcome::default() });
        }
        assert_eq!(searched, ["b", "a"]);
        assert_eq!((d.progress(), d.planned), (Progress::default(), d.version));
    }
}
