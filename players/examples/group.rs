//! Does without a window the same as the “Players” tab, to try it on a real folder. The album is
//! saved in the folder it is given.
//!
//! `group <screenshots> <album> <threads> [command...]`, where each command is:
//! `+name`, `skin:name:file.png`, `yes:name:skin` or `no:name:skin` (the beginning of the skin id
//! is enough).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use craftshots_core::{Environment, library};
use craftshots_players::album::{Album, FILE, SKINS_FOLDER};
use craftshots_players::analysis::{Analyzer, store_skin};
use craftshots_players::game_files::GameFiles;
use craftshots_players::logs::KnownPlayers;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (screenshots, dir, threads) = (library::list_all(Path::new(&args[0])), PathBuf::from(&args[1]), args[2].parse().unwrap());
    let game_files = GameFiles::search(&Environment::from_system());
    let t = Instant::now();
    let known_players = KnownPlayers::read(&game_files.logs);
    println!("logs in {:.1} s: account {:?}", t.elapsed().as_secs_f32(), known_players.account);
    println!("who you play with most: {:?}", &known_players.players[..known_players.players.len().min(10)]);

    let mut album = Album::load(&dir.join(FILE));
    for request in &args[3..] {
        if let Some(name) = request.strip_prefix('+') {
            album.add_person(name, known_players.account.as_deref() == Some(name));
            continue;
        }
        let parts: Vec<&str> = request.splitn(3, ':').collect();
        let [what, name, rest] = parts[..] else { panic!("cannot understand {request}") };
        if what == "skin" {
            let id = store_skin(Path::new(rest), &dir.join(SKINS_FOLDER)).unwrap();
            println!("{name}: skin {id}, new: {}", album.add_skin(name, &id, true));
        } else {
            let question = album.questions().into_iter().find(|p| p.person == name && p.skin.starts_with(rest));
            album.answer(&question.expect("there is no such question"), what == "yes", &HashSet::new());
        }
    }

    let t = Instant::now();
    let analyzer = Analyzer::prepare(&game_files, &dir);
    println!("ready in {:.1} s; can read names: {}", t.elapsed().as_secs_f32(), analyzer.can_read());
    let t = Instant::now();
    let (album, done) = (Mutex::new(album), AtomicUsize::new(0));
    for pass in 1.. {
        let jobs: HashMap<String, _> = {
            let album = album.lock().unwrap();
            screenshots.iter().filter_map(|c| Some((c.name.clone(), album.pending(&c.name)?))).collect()
        };
        if jobs.is_empty() {
            break;
        }
        println!("pass {pass}: {} screenshots", jobs.len());
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    while let Some(c) = screenshots.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let Some(job) = jobs.get(&c.name).cloned() else { continue };
                        let outcome = analyzer.look(&c.path, c.taken_at(), job);
                        let mut album = album.lock().unwrap();
                        album.record(outcome);
                        if done.fetch_add(1, Ordering::Relaxed) % 50 == 0 {
                            album.save(&dir.join(FILE)).unwrap();
                        }
                    }
                });
            }
        });
    }
    let album = album.into_inner().unwrap();
    album.save(&dir.join(FILE)).unwrap();
    println!("{} screenshots looked at in {:.0} s", done.into_inner(), t.elapsed().as_secs_f32());
    for p in &album.people {
        println!("{}: {} screenshots", p.name, album.screenshots_of(&p.name).len());
        for s in &p.skins {
            println!("   skin {} by hand: {}, in {} screenshots", &s.id[..8], s.by_hand, album.screenshots_with_skin(&p.name, &s.id));
        }
    }
    for p in album.questions() {
        let cases: Vec<_> = p.cases.iter().take(6).map(|(c, _)| c.as_str()).collect();
        println!("? {:?} {} {} in {}: {}", p.doubt, p.person, &p.skin[..8], p.cases.len(), cases.join(" "));
    }
}
