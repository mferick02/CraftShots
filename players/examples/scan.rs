//! Does without a window the same as the “Players” tab, to try it on a real folder. The album is
//! saved in the folder it is given; the screenshots are only read.
//!
//! `scan <screenshots> <album> <threads>`; with 0 threads it only lists what the album already has.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Instant, SystemTime};

use craftshots_core::{Environment, library};
use craftshots_players::album::{Album, FILE, Job};
use craftshots_players::analysis::Analyzer;
use craftshots_players::game_files::GameFiles;
use craftshots_players::logs::KnownPlayers;
use craftshots_players::registry::Registry;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (dir, threads): (PathBuf, usize) = (PathBuf::from(&args[1]), args[2].parse().unwrap());
    let screenshots = library::list_all(Path::new(&args[0]));
    let list: Vec<(&str, SystemTime)> = screenshots.iter().map(|c| (c.name.as_str(), c.taken_at())).collect();
    let game_files = GameFiles::search(&Environment::from_system());
    let t = Instant::now();
    let known = KnownPlayers::read(&game_files);
    println!("logs in {:.1} s: {} players", t.elapsed().as_secs_f32(), known.players.len());
    let analyzer = Analyzer::prepare(&game_files);
    println!("can read names: {}", analyzer.can_read());

    let mut album = Album::load(&dir.join(FILE));
    loop {
        let t = Instant::now();
        let registry = Registry::build(&album, &known, &list);
        let jobs: VecDeque<Job> = registry.jobs(&album, &list).into();
        println!("{} players; planned in {} ms", registry.players.len(), t.elapsed().as_millis());
        if jobs.is_empty() || threads == 0 {
            break;
        }
        let (count, names) = (jobs.len(), jobs.iter().map(|j| j.names.len()).sum::<usize>());
        let (t, queue, shared) = (Instant::now(), Mutex::new(jobs), Mutex::new(&mut album));
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    loop {
                        let Some(job) = queue.lock().unwrap().pop_front() else { break };
                        let c = screenshots.iter().find(|c| c.name == job.screenshot).unwrap();
                        let outcome = analyzer.look(&c.path, job);
                        shared.lock().unwrap().record(outcome);
                    }
                });
            }
        });
        println!("{count} screenshots and {names} names in {:.1} s", t.elapsed().as_secs_f32());
        album.save(&dir.join(FILE)).unwrap();
    }
    for p in Registry::build(&album, &known, &list).players {
        println!("{:5}  {}", p.screenshots.len(), p.name);
    }
}
