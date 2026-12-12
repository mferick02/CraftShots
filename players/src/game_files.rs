//! What Minecraft already has stored on the computer that helps to recognize players: its font, the
//! skins it has seen and the game logs.

use std::path::{Path, PathBuf};

use craftshots_core::Environment;
use craftshots_core::sources::discover;

#[derive(Default, Debug)]
pub struct GameFiles {
    /// The game's `.jar` files, where the font is.
    pub jars: Vec<PathBuf>,
    /// `assets` folders, with the texts of the game in every language.
    pub assets: Vec<PathBuf>,
    /// `assets/skins` folders.
    pub skins: Vec<PathBuf>,
    /// `logs` folders of each instance.
    pub logs: Vec<PathBuf>,
}

impl GameFiles {
    pub fn search(env: &Environment) -> GameFiles {
        let mut r = GameFiles::default();
        for root in roots(env) {
            let assets = root.join("assets");
            if assets.join("skins").is_dir() {
                r.skins.push(assets.join("skins"));
            }
            r.assets.push(assets);
            for (dir, sub) in [("versions", ""), ("libraries/com/mojang/minecraft", "client")] {
                for version in folders_in(&root.join(dir)) {
                    let jars = files_in(&version).filter(|p| {
                        let name = p.file_name().unwrap_or_default().to_string_lossy();
                        name.ends_with(".jar") && name.contains(sub)
                    });
                    r.jars.extend(jars);
                }
            }
        }
        for source in discover(env) {
            if let Some(logs) = source.folder.parent().map(|game| game.join("logs")).filter(|d| d.is_dir()) {
                r.logs.push(logs);
            }
        }
        r
    }
}

/// Folders where the launchers keep what all their instances share.
fn roots(env: &Environment) -> Vec<PathBuf> {
    let mut list = Vec::new();
    if let Some(d) = &env.appdata {
        let own = [
            ".minecraft",
            "PrismLauncher",
            "PolyMC",
            "ModrinthApp/meta",
            "com.modrinth.theseus/meta",
            "ATLauncher",
            "gdlauncher_next/datastore",
        ];
        list.extend(own.iter().map(|s| d.join(s)));
    }
    if let Some(d) = &env.home {
        let own = [
            ".minecraft",
            ".lunarclient/shared",
            "curseforge/minecraft/Install",
            ".local/share/PrismLauncher",
            ".local/share/PolyMC",
            ".local/share/ModrinthApp/meta",
            "Library/Application Support/minecraft",
            "Library/Application Support/PrismLauncher",
            "Library/Application Support/ModrinthApp/meta",
        ];
        list.extend(own.iter().map(|s| d.join(s)));
    }
    list.retain(|d| d.is_dir());
    list
}

pub(crate) fn folders_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut list: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    list.sort();
    list
}

pub(crate) fn files_in(dir: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file())
}
