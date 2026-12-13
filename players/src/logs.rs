//! What the game logs tell: who you have played with and with which account.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use flate2::read::MultiGzDecoder;
use serde::Deserialize;

use crate::game_files::{GameFiles, files_in};

const THREADS: usize = 4;

#[derive(Debug, Default, PartialEq)]
pub struct KnownPlayers {
    /// The account used the most on this computer. The others (a friend who logged in once) count
    /// as any other player.
    pub account: Option<String>,
    /// Everyone else who wrote, came, left or made an advancement.
    pub players: HashSet<String>,
    /// The account in use when each screenshot was taken, by file name.
    pub taken_by: HashMap<String, String>,
    /// Who each run of the game with screenshots told about, and the run each screenshot was
    /// taken in, by file name.
    pub sessions: Vec<HashSet<String>>,
    pub taken_in: HashMap<String, usize>,
}

/// What a log tells.
#[derive(Default)]
struct Session {
    account: Option<String>,
    others: HashSet<String>,
    screenshots: Vec<String>,
}

impl KnownPlayers {
    pub fn read(game_files: &GameFiles) -> KnownPlayers {
        let files: Vec<PathBuf> = game_files.logs.iter().flat_map(|d| files_in(d)).collect();
        let phrases = phrases(game_files);
        // There are usually hundreds of small files: opening them takes longer than reading them.
        let parsed: Vec<_> = std::thread::scope(|s| {
            let workers: Vec<_> = files
                .chunks(files.len().div_ceil(THREADS).max(1))
                .map(|part| s.spawn(|| part.iter().map(|a| read_log(a, &phrases)).collect::<Vec<_>>()))
                .collect();
            workers.into_iter().filter_map(|t| t.join().ok()).flatten().collect()
        });
        let mut accounts: HashMap<String, usize> = HashMap::new();
        let (mut players, mut taken_by) = (HashSet::new(), HashMap::new());
        let (mut sessions, mut taken_in) = (Vec::new(), HashMap::new());
        for session in parsed {
            players.extend(session.others.iter().cloned());
            if let Some(account) = session.account {
                taken_by.extend(session.screenshots.iter().map(|s| (s.clone(), account.clone())));
                *accounts.entry(account).or_default() += 1;
            }
            if !session.screenshots.is_empty() {
                taken_in.extend(session.screenshots.into_iter().map(|s| (s, sessions.len())));
                sessions.push(session.others);
            }
        }
        let account = accounts.iter().max_by_key(|(name, times)| (**times, Reverse(*name))).map(|(n, _)| n.clone());
        players.extend(accounts.into_keys());
        players.retain(|n| Some(n) != account.as_ref());
        sessions.iter_mut().for_each(|s| s.retain(|n| Some(n) != account.as_ref()));
        KnownPlayers { account, players, taken_by, sessions, taken_in }
    }

    /// Who the game told about while it ran, the time a screenshot was taken: any of them may be
    /// in it. `None` if no log tells of that screenshot.
    pub fn around(&self, screenshot: &str) -> Option<&HashSet<String>> {
        self.taken_in.get(screenshot).and_then(|session| self.sessions.get(*session))
    }
}

/// How the game says in the chat that a player did something: what goes before their name and what
/// comes after.
#[derive(Debug, PartialEq)]
struct Phrase {
    before: String,
    after: String,
}

impl Phrase {
    /// From the text of the game, as in “%s joined the game”.
    fn new(text: &str) -> Option<Phrase> {
        let text = text.replace("%1$s", "%s").replace("%2$s", "%s");
        let (before, after) = text.split_once("%s")?;
        let after = after.split("%s").next().unwrap_or_default().trim_end();
        (!after.is_empty()).then(|| Phrase { before: before.into(), after: after.into() })
    }

    fn name<'a>(&self, chat: &'a str) -> Option<&'a str> {
        let rest = chat.strip_prefix(self.before.as_str())?;
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_')?;
        rest[end..].starts_with(&self.after).then(|| &rest[..end])
    }
}

/// The phrases in English and in the languages the game is set to.
fn phrases(game_files: &GameFiles) -> Vec<Phrase> {
    const ENGLISH: [&str; 5] = [
        "%s joined the game",
        "%s left the game",
        "%s has made the advancement %s",
        "%s has completed the challenge %s",
        "%s has reached the goal %s",
    ];
    const KEYS: [&str; 5] = [
        "multiplayer.player.joined",
        "multiplayer.player.left",
        "chat.type.advancement.task",
        "chat.type.advancement.challenge",
        "chat.type.advancement.goal",
    ];
    let mut languages: Vec<String> = game_files
        .logs
        .iter()
        .filter_map(|logs| std::fs::read_to_string(logs.parent()?.join("options.txt")).ok())
        .filter_map(|o| o.lines().find_map(|l| l.strip_prefix("lang:")).map(|l| l.trim().to_lowercase()))
        .filter(|l| !l.starts_with("en_"))
        .collect();
    languages.sort();
    languages.dedup();
    let mut phrases: Vec<Phrase> = ENGLISH.iter().filter_map(|t| Phrase::new(t)).collect();
    for texts in languages.iter().filter_map(|l| language(&game_files.assets, l)) {
        phrases.extend(KEYS.iter().filter_map(|k| Phrase::new(texts.get(*k)?)));
    }
    phrases
}

/// The texts of the game in that language. The game keeps them under the hash of their content, and
/// each version has an index that tells which is which.
fn language(assets: &[PathBuf], code: &str) -> Option<HashMap<String, String>> {
    #[derive(Deserialize)]
    struct Index {
        objects: HashMap<String, Object>,
    }
    #[derive(Deserialize)]
    struct Object {
        hash: String,
    }
    let texts = |assets: &PathBuf, index: &Path| {
        let index: Index = serde_json::from_slice(&std::fs::read(index).ok()?).ok()?;
        let hash = &index.objects.get(&format!("minecraft/lang/{code}.json"))?.hash;
        let file = assets.join("objects").join(hash.get(..2)?).join(hash);
        serde_json::from_slice(&std::fs::read(file).ok()?).ok()
    };
    assets.iter().find_map(|a| files_in(&a.join("indexes")).find_map(|index| texts(a, &index)))
}

fn read_log(file: &Path, phrases: &[Phrase]) -> Session {
    let mut session = Session::default();
    let Ok(opened) = File::open(file) else { return session };
    let content: Box<dyn Read> = match file.extension().and_then(|e| e.to_str()) {
        Some("gz") => Box::new(MultiGzDecoder::new(BufReader::new(opened))),
        Some("log") => Box::new(opened),
        _ => return session,
    };
    let mut reader = BufReader::new(content);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(n) if n > 0 => {}
            _ => return session,
        }
        // Most lines are messages from mods: out with them as soon as possible.
        if !contains_bytes(&line, b"[CHAT] ") && !contains_bytes(&line, b"Setting user: ") {
            continue;
        }
        let text = String::from_utf8_lossy(&line);
        if let Some((_, name)) = text.split_once("Setting user: ") {
            session.account = valid_name(name.trim()).or(session.account);
        } else if let Some((_, chat)) = text.split_once("[CHAT] ") {
            session.others.extend(speaker(chat.trim(), phrases));
            session.screenshots.extend(screenshot(chat));
        }
    }
}

/// The player a chat line is about, if it is of an unmistakable kind: what they say, when they join
/// or leave and the advancements they make.
fn speaker(chat: &str, phrases: &[Phrase]) -> Option<String> {
    let says = || chat.strip_prefix('<')?.split_once("> ").map(|(n, _)| n);
    let joins_or_leaves = || chat.strip_prefix("[+] ").or_else(|| chat.strip_prefix("[-] "));
    let does = || phrases.iter().find_map(|p| p.name(chat));
    valid_name(says().or_else(joins_or_leaves).or_else(does)?)
}

/// The file name of a screenshot, if the line says it was saved: “Saved screenshot as
/// 2026-12-09_14.32.05.png”. The words depend on the language; the name does not.
fn screenshot(chat: &str) -> Option<String> {
    let is_dated = |w: &&str| w.len() >= 23 && w.ends_with(".png") && w[..4].bytes().all(|b| b.is_ascii_digit());
    chat.split_whitespace().filter(|w| w.is_ascii()).find(is_dated).map(str::to_string)
}

fn contains_bytes(line: &[u8], part: &[u8]) -> bool {
    line.windows(part.len()).any(|v| v == part)
}

/// Minecraft names have 3 to 16 letters, digits or underscores.
fn valid_name(text: &str) -> Option<String> {
    let valid = (3..=16).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    valid.then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use super::*;

    fn phrase(text: &str) -> Phrase {
        Phrase::new(text).unwrap()
    }

    #[test]
    fn finds_the_account_and_everyone_else() {
        let tmp = tempfile::tempdir().unwrap();
        let logs = tmp.path().join("logs");
        std::fs::create_dir(&logs).unwrap();
        let one = "[10:00:00] [Render thread/INFO]: Setting user: My_Self\n\
                   [10:01:00] [Render thread/INFO]: [System] [CHAT] <Anna> hello\n\
                   [10:01:05] [Render thread/INFO]: [System] [CHAT] <My_Self> hello\n\
                   [10:02:00] [Render thread/INFO]: [System] [CHAT] Bruno joined the game\n\
                   [10:02:01] [Render thread/INFO]: [System] [CHAT] The server joined the game\n";
        std::fs::write(logs.join("latest.log"), one).unwrap();
        std::fs::write(logs.join("1.log"), "Setting user: My_Self\n").unwrap();
        // A friend logged in once with their account on this computer.
        let friends = "Setting user: Friend\n[CHAT] <Dora> hi\n[CHAT] Captura guardada como 2026-12-09_14.32.05.png\n";
        std::fs::write(logs.join("2.log"), friends).unwrap();
        std::fs::write(logs.join("other.txt"), "[CHAT] <Nobody_1> x").unwrap();
        let file = File::create(logs.join("2026-12-01-1.log.gz")).unwrap();
        let mut gz = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        gz.write_all("[09:00:00] [Render thread/INFO]: [CHAT] Carla ha entrado\n".as_bytes()).unwrap();
        gz.finish().unwrap();

        // The game is in Spanish.
        std::fs::write(tmp.path().join("options.txt"), "version:1\nlang:es_es\n").unwrap();
        let assets = tmp.path().join("assets");
        let index = r#"{"objects": {"minecraft/lang/es_es.json": {"hash": "abc123", "size": 1}}}"#;
        craftshots_core::config::write_atomic(&assets.join("indexes/1.json"), index.as_bytes()).unwrap();
        let texts = r#"{"multiplayer.player.joined": "%s ha entrado"}"#;
        craftshots_core::config::write_atomic(&assets.join("objects/ab/abc123"), texts.as_bytes()).unwrap();

        let k = KnownPlayers::read(&GameFiles { logs: vec![logs], assets: vec![assets], ..GameFiles::default() });
        assert_eq!(k.account.as_deref(), Some("My_Self"));
        assert_eq!(k.players, HashSet::from(["Anna", "Bruno", "Carla", "Dora", "Friend"].map(String::from)));
        assert_eq!(k.taken_by, HashMap::from([("2026-12-09_14.32.05.png".to_string(), "Friend".to_string())]));
        // Who was there when a screenshot was taken is whoever the same log tells about.
        assert_eq!(k.around("2026-12-09_14.32.05.png"), Some(&HashSet::from(["Dora".to_string()])));
        assert_eq!(k.around("2026-12-01_10.00.00.png"), None);
    }

    #[test]
    fn tells_who_each_line_is_about() {
        let phrases =
            [phrase("%s left the game"), phrase("%1$s hat das Ziel %2$s erreicht"), phrase("Spieler %s kam")];
        for line in ["<Anna> hello", "[+] Anna", "[-] Anna", "Anna left the game", "Anna hat das Ziel [X] erreicht",
            "Spieler Anna kam"]
        {
            assert_eq!(speaker(line, &phrases).as_deref(), Some("Anna"), "{line}");
        }
        for line in ["Crates » You received x1", "Error: Player not found.", "[+] two words", "Anna said something"] {
            assert_eq!(speaker(line, &phrases), None, "{line}");
        }
    }
}
