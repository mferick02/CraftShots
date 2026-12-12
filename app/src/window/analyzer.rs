//! The threads that look at the screenshots to find out who is in them.
//!
//! They only work while the window is open and with the lowest priority, to take nothing away from
//! the game. What they find is saved every few seconds: when the window opens again they carry on
//! where they left off.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use craftshots_core::{Environment, Screenshot};
use craftshots_players::album::{self, Album, Job, Outcome};
use craftshots_players::analysis::Analyzer;
use craftshots_players::game_files::GameFiles;
use craftshots_players::logs::KnownPlayers;
use eframe::egui;

use crate::common::lock;

const SAVE_INTERVAL: Duration = Duration::from_secs(10);

/// What the analysis is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Phase {
    /// There is nobody to look for.
    #[default]
    Idle,
    /// Reading the font and the skins the game has stored.
    Preparing,
    Scanning,
    /// There is no Minecraft to take the font from: it can only search by skin.
    NoFont,
}

#[derive(Default)]
struct BoardData {
    album: Album,
    /// Name, path and time of each screenshot, newest first.
    screenshots: Vec<(String, PathBuf, SystemTime)>,
    in_progress: HashSet<String>,
    phase: Phase,
    known_players: KnownPlayers,
    /// Changes every time any of the above changes.
    version: u64,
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

    pub fn read<R>(&self, f: impl FnOnce(&Album, &KnownPlayers) -> R) -> R {
        let d = lock(&self.board.data);
        f(&d.album, &d.known_players)
    }

    /// Changes the album, saves it and puts the threads to work on what is missing.
    pub fn change<R>(&self, f: impl FnOnce(&mut Album) -> R) -> R {
        let mut d = lock(&self.board.data);
        let r = f(&mut d.album);
        d.version += 1;
        d.unsaved = true;
        self.board.save(&mut d);
        self.board.wake.notify_all();
        r
    }

    pub fn set_screenshots(&self, screenshots: &[Screenshot]) {
        let mut d = lock(&self.board.data);
        d.screenshots = screenshots.iter().map(|c| (c.name.clone(), c.path.clone(), c.taken_at())).collect();
        d.version += 1;
        self.board.wake.notify_all();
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

    /// Waits until there is something to do. `None` if it is time to finish.
    fn wait_for<T>(&self, ready: impl Fn(&mut BoardData) -> Option<T>) -> Option<T> {
        let mut d = lock(&self.data);
        loop {
            if d.close {
                return None;
            }
            if let Some(t) = ready(&mut d) {
                return Some(t);
            }
            self.save(&mut d);
            d = self.wake.wait(d).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn set_phase(&self, phase: Phase, ctx: &egui::Context) {
        let mut d = lock(&self.data);
        d.phase = phase;
        d.version += 1;
        ctx.request_repaint();
    }
}

impl BoardData {
    /// The next screenshot to look at. Names in all of them first, which say the most; faces after
    /// that.
    fn next(&mut self) -> Option<(Job, PathBuf, SystemTime)> {
        let mut after = None;
        for (name, path, taken_at) in &self.screenshots {
            if self.in_progress.contains(name) {
                continue;
            }
            let Some(job) = self.album.pending(name) else { continue };
            let urgent = !job.names.is_empty();
            if urgent || after.is_none() {
                after = Some((job, path.clone(), *taken_at));
            }
            if urgent {
                break;
            }
        }
        let picked = after?;
        self.in_progress.insert(picked.0.screenshot.clone());
        Some(picked)
    }
}

fn run_workers(board: &Board, env: &Environment, ctx: &egui::Context) {
    low_priority();
    let game_files = GameFiles::search(env);
    std::thread::scope(|s| {
        s.spawn(|| {
            low_priority();
            let known_players = KnownPlayers::read(&game_files.logs);
            let mut d = lock(&board.data);
            // In case they added themselves before we knew which account is theirs.
            for person in &mut d.album.people {
                person.is_self |= known_players.account.as_ref() == Some(&person.name);
            }
            d.known_players = known_players;
            d.version += 1;
            ctx.request_repaint();
        });
        analyze(board, &game_files, ctx);
    });
}

fn analyze(board: &Board, game_files: &GameFiles, ctx: &egui::Context) {
    // Preparing the analysis is expensive: only once there is someone to look for.
    if board.wait_for(|d| (!d.album.people.is_empty()).then_some(())).is_none() {
        return;
    }
    board.set_phase(Phase::Preparing, ctx);
    let analyzer = Analyzer::prepare(game_files, &board.dir);
    board.set_phase(if analyzer.can_read() { Phase::Scanning } else { Phase::NoFont }, ctx);

    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 3).clamp(1, 4);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                low_priority();
                while let Some((job, path, taken_at)) = board.wait_for(BoardData::next) {
                    let screenshot = job.screenshot.clone();
                    let duplicate = job.clone();
                    // One odd screenshot must not stop the analysis of the rest.
                    let outcome = catch_unwind(AssertUnwindSafe(|| analyzer.look(&path, taken_at, job)))
                        .unwrap_or_else(|_| Outcome { job: duplicate, sightings: Vec::new() });
                    let mut d = lock(&board.data);
                    d.album.record(outcome);
                    d.in_progress.remove(&screenshot);
                    d.version += 1;
                    d.unsaved = true;
                    if d.saved_at.is_none_or(|t| t.elapsed() > SAVE_INTERVAL) {
                        board.save(&mut d);
                    }
                    drop(d);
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

    #[test]
    fn names_are_searched_first_and_faces_after() {
        let mut d = BoardData::default();
        d.screenshots = ["c", "b", "a"].map(|n| (n.to_string(), PathBuf::from(n), SystemTime::UNIX_EPOCH)).into();
        assert!(d.next().is_none(), "without people there is nothing to look at");
        d.album.add_person("Anna", false);
        d.album.add_skin("Anna", "x", true);
        let mut request = Vec::new();
        while let Some((job, ..)) = d.next() {
            request.push((job.screenshot.clone(), job.faces.len()));
            d.in_progress.remove(&job.screenshot);
            d.album.record(Outcome { job, sightings: vec![] });
        }
        let expected = [("c", 0), ("b", 0), ("a", 0), ("c", 1), ("b", 1), ("a", 1)];
        assert_eq!(request, expected.map(|(n, faces)| (n.to_string(), faces)));
    }

    #[test]
    fn two_threads_never_take_the_same_screenshot() {
        let mut d = BoardData::default();
        d.screenshots = ["b", "a"].map(|n| (n.to_string(), PathBuf::from(n), SystemTime::UNIX_EPOCH)).into();
        d.album.add_person("Anna", false);
        assert_eq!(d.next().unwrap().0.screenshot, "b");
        assert_eq!(d.next().unwrap().0.screenshot, "a");
        assert!(d.next().is_none());
    }
}
