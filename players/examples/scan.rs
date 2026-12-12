//! Does without a window the same as the “Players” tab, to try it on a real folder. The album is
//! saved in the folder it is given; the screenshots are only read.
//!
//! `scan <screenshots> <album> <threads>`; with 0 threads it only lists what the album already has.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Instant, SystemTime};

use craftshots_core::{Environment, Screenshot, library};
use craftshots_players::album::{Album, FILE};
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
    let unread: VecDeque<&Screenshot> = screenshots.iter().filter(|c| album.is_unread(&c.name)).collect();
    if threads > 0 && !unread.is_empty() && analyzer.can_read() {
        let (count, t, queue, shared) = (unread.len(), Instant::now(), Mutex::new(unread), Mutex::new(&mut album));
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    loop {
                        let Some(c) = queue.lock().unwrap().pop_front() else { break };
                        let names = analyzer.look(&c.path);
                        shared.lock().unwrap().record(&c.name, names);
                    }
                });
            }
        });
        println!("{count} screenshots in {:.1} s", t.elapsed().as_secs_f32());
        album.save(&dir.join(FILE)).unwrap();
    }
    let t = Instant::now();
    let registry = Registry::build(&album, &known, &list, analyzer.font());
    println!("{} players; put together in {} ms", registry.players.len(), t.elapsed().as_millis());
    for p in registry.players {
        println!("{:5}  {}", p.screenshots.len(), p.name);
    }
}
