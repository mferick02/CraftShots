//! What the game logs tell: who you have played with and with which account.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use flate2::read::MultiGzDecoder;

use crate::game_files::files_in;

const THREADS: usize = 4;
/// Sessions someone has to be in not to be a stranger from a server.
const MIN_SESSIONS: usize = 2;

#[derive(Debug, Default, PartialEq)]
pub struct KnownPlayers {
    /// The account used the most on this computer. The others (a friend who logged in once) count
    /// as any other player.
    pub account: Option<String>,
    /// The other players, starting with the most usual company. Being together in a session of
    /// three says more than on a server with a hundred.
    pub players: Vec<String>,
}

impl KnownPlayers {
    pub fn read(folders: &[PathBuf]) -> KnownPlayers {
        let files: Vec<PathBuf> = folders.iter().flat_map(|d| files_in(d)).collect();
        let mut accounts: HashMap<String, f32> = HashMap::new();
        let mut companions: HashMap<String, f32> = HashMap::new();
        let mut sessions: HashMap<String, usize> = HashMap::new();
        // There are usually hundreds of small files: opening them takes longer than reading them.
        let parsed: Vec<_> = std::thread::scope(|s| {
            let workers: Vec<_> = files
                .chunks(files.len().div_ceil(THREADS).max(1))
                .map(|part| s.spawn(|| part.iter().map(|a| read_log(a)).collect::<Vec<_>>()))
                .collect();
            workers.into_iter().filter_map(|t| t.join().ok()).flatten().collect()
        });
        for (own, others) in parsed {
            own.into_iter().for_each(|n| *accounts.entry(n).or_default() += 1.0);
            let weight = 1.0 / others.len().max(1) as f32;
            for n in others {
                *sessions.entry(n.clone()).or_default() += 1;
                *companions.entry(n).or_default() += weight;
            }
        }
        let account = by_weight(accounts).into_iter().next();
        companions.retain(|n, _| Some(n) != account.as_ref() && sessions[n] >= MIN_SESSIONS);
        KnownPlayers { account, players: by_weight(companions) }
    }

    /// The name with its real case, which is how it reads in the game.
    pub fn spelling(&self, name: &str) -> Option<&str> {
        self.account.iter().chain(&self.players).find(|n| n.eq_ignore_ascii_case(name)).map(String::as_str)
    }
}

fn by_weight(accounts: HashMap<String, f32>) -> Vec<String> {
    let mut list: Vec<(String, f32)> = accounts.into_iter().collect();
    list.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list.into_iter().map(|(name, _)| name).collect()
}

/// Own accounts and other players that show up in a log.
fn read_log(file: &Path) -> (HashSet<String>, HashSet<String>) {
    let (mut accounts, mut others) = (HashSet::new(), HashSet::new());
    let Ok(opened) = File::open(file) else { return (accounts, others) };
    let content: Box<dyn Read> = match file.extension().and_then(|e| e.to_str()) {
        Some("gz") => Box::new(MultiGzDecoder::new(BufReader::new(opened))),
        Some("log") => Box::new(opened),
        _ => return (accounts, others),
    };
    let mut reader = BufReader::new(content);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(n) if n > 0 => {}
            _ => return (accounts, others),
        }
        // Most lines are messages from mods: out with them as soon as possible.
        if !contains_bytes(&line, b"[CHAT] ") && !contains_bytes(&line, b"Setting user: ") {
            continue;
        }
        let text = String::from_utf8_lossy(&line);
        if let Some((_, name)) = text.split_once("Setting user: ") {
            accounts.extend(valid_name(name.trim()));
        } else if let Some((_, chat)) = text.split_once("[CHAT] ") {
            others.extend(speaker(chat.trim()));
        }
    }
}

/// The player a chat line is about, if it is of an unmistakable kind: what they say, when they join
/// or leave and the advancements they make.
fn speaker(chat: &str) -> Option<String> {
    const EVENTS: [&str; 8] = [
        "joined the game",
        "left the game",
        "has made the",
        "has completed the",
        "has reached the goal",
        "se ha unido",
        "ha completado",
        "ha conseguido",
    ];
    let says = || chat.strip_prefix('<')?.split_once("> ").map(|(n, _)| n);
    let joins_or_leaves = || chat.strip_prefix("[+] ").or_else(|| chat.strip_prefix("[-] "));
    let does = || chat.split_once(' ').filter(|(_, rest)| EVENTS.iter().any(|h| rest.starts_with(h))).map(|(n, _)| n);
    valid_name(says().or_else(joins_or_leaves).or_else(does)?)
}

fn contains_bytes(line: &[u8], part: &[u8]) -> bool {
    line.windows(part.len()).any(|v| v == part)
}

/// Minecraft names have 3 to 16 letters, digits or underscores.
pub fn valid_name(text: &str) -> Option<String> {
    let valid = (3..=16).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    valid.then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use super::*;

    #[test]
    fn sorts_players_by_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        let one = "[10:00:00] [Render thread/INFO]: Setting user: My_Self\n\
                   [10:00:30] [Render thread/INFO]: [System] [CHAT] <Nobody_1> only once\n\
                   [10:01:00] [Render thread/INFO]: [System] [CHAT] <Anna> hello\n\
                   [10:01:05] [Render thread/INFO]: [System] [CHAT] <My_Self> hello\n\
                   [10:02:00] [Render thread/INFO]: [System] [CHAT] Anna joined the game\n\
                   [10:02:01] [Render thread/INFO]: [System] [CHAT] The server joined the game\n";
        std::fs::write(tmp.path().join("latest.log"), one).unwrap();
        let mut gz = flate2::write::GzEncoder::new(
            File::create(tmp.path().join("2026-12-01-1.log.gz")).unwrap(),
            flate2::Compression::fast(),
        );
        gz.write_all(b"[09:00:00] [Render thread/INFO]: [CHAT] <Anna> again\n").unwrap();
        gz.finish().unwrap();
        std::fs::write(tmp.path().join("other.txt"), "[CHAT] <Nobody_1> x").unwrap();
        // A friend logged in twice with their account on this computer, and I three times.
        for (n, account) in ["My_Self", "My_Self", "Anna_Two", "Anna_Two"].iter().enumerate() {
            let text = format!("Setting user: {account}\n[CHAT] <Anna_Two> hello\n");
            std::fs::write(tmp.path().join(format!("{n}.log")), text).unwrap();
        }
        // On a full server, Carla is in more sessions than Anna, but with many more people.
        let crowd: String = (0..20).map(|n| format!("[CHAT] [+] Crowd_{n}\n")).collect();
        for n in 5..9 {
            std::fs::write(tmp.path().join(format!("{n}.log")), format!("{crowd}[CHAT] [-] Carla\n")).unwrap();
        }
        let c = KnownPlayers::read(&[tmp.path().to_path_buf()]);
        assert_eq!(c.account.as_deref(), Some("My_Self"));
        assert_eq!(c.players[..3], ["Anna_Two", "Anna", "Carla"]);
        assert!(!c.players.iter().any(|n| n == "Nobody_1"), "someone seen once is not suggested");
        assert_eq!(c.spelling("anna"), Some("Anna"));
    }

    #[test]
    fn tells_who_each_line_is_about() {
        let lines =
            ["<Anna> hello", "[+] Anna", "[-] Anna", "Anna left the game", "Anna ha completado el desafío [X]"];
        for line in lines {
            assert_eq!(speaker(line).as_deref(), Some("Anna"), "{line}");
        }
        for line in ["Crates » You received x1", "Error: Player not found.", "[+] two words", "Anna said something"] {
            assert_eq!(speaker(line), None, "{line}");
        }
    }
}
