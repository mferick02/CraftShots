//! Finds the screenshots folders of the known launchers.
//!
//! Each launcher keeps its instances in a fixed place, so looking in those places is enough to know
//! where there are screenshots without asking the user.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths;

/// How a screenshots folder became known.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// It is in the folder of a known launcher.
    Launcher,
    /// It was detected because the game was running.
    Running,
    /// The user added it.
    Manual,
}

/// A folder screenshots are collected from.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// Stable id: the normalized path of the folder.
    pub id: String,
    /// Name of the instance.
    pub name: String,
    pub launcher: String,
    /// `screenshots` folder (it may not exist yet).
    pub folder: PathBuf,
    pub origin: Origin,
    /// Bedrock keeps the screenshots in subfolders.
    pub recursive: bool,
}

impl Source {
    pub fn new(name: &str, launcher: &str, folder: &Path, origin: Origin, recursive: bool) -> Source {
        let folder = paths::normalize(folder);
        Source {
            id: paths::key(&folder),
            name: name.to_string(),
            launcher: launcher.to_string(),
            folder,
            origin,
            recursive,
        }
    }

    /// Source from the game folder (the one that contains `screenshots`).
    pub fn of_game(name: &str, launcher: &str, game: &Path, origin: Origin) -> Source {
        Source::new(name, launcher, &game.join("screenshots"), origin, false)
    }
}

/// System folders where the launchers are looked for.
#[derive(Clone, Debug, Default)]
pub struct Environment {
    /// `%APPDATA%` on Windows.
    pub appdata: Option<PathBuf>,
    /// `%LOCALAPPDATA%` on Windows.
    pub localappdata: Option<PathBuf>,
    /// The user's home folder.
    pub home: Option<PathBuf>,
}

impl Environment {
    pub fn from_system() -> Environment {
        fn var(name: &str) -> Option<PathBuf> {
            std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
        }
        Environment {
            appdata: var("APPDATA").or_else(dirs::config_dir),
            localappdata: var("LOCALAPPDATA").or_else(dirs::data_local_dir),
            home: var("USERPROFILE").or_else(dirs::home_dir),
        }
    }

    /// Folder where the app keeps its configuration.
    pub fn config_dir(&self) -> PathBuf {
        self.appdata
            .clone()
            .or_else(|| self.home.clone())
            .unwrap_or_else(|| PathBuf::from("."))
            .join("CraftShots")
    }

    /// Folder suggested to gather the screenshots in.
    pub fn suggested_destination(&self) -> PathBuf {
        dirs::picture_dir()
            .or_else(|| self.home.as_ref().map(|h| h.join("Pictures")))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Minecraft")
    }
}

/// Looks for the screenshots folders of every known launcher.
pub fn discover(env: &Environment) -> Vec<Source> {
    let mut list = Vec::new();
    let appdata = env.appdata.as_deref();
    let local = env.localappdata.as_deref();
    let home = env.home.as_deref();

    // Official launcher and the ones that share its folder (classic Lunar, Feather, TLauncher…).
    for root in [
        appdata.map(|d| d.join(".minecraft")),
        home.map(|d| d.join(".minecraft")),
        home.map(|d| d.join("Library/Application Support/minecraft")),
    ]
    .into_iter()
    .flatten()
    {
        official(&root, &mut list);
    }

    // MultiMC family: one folder per instance with the game in `.minecraft` or `minecraft`.
    for (root, label, cfg) in [
        (appdata.map(|d| d.join("PrismLauncher")), "Prism Launcher", "prismlauncher.cfg"),
        (home.map(|d| d.join(".local/share/PrismLauncher")), "Prism Launcher", "prismlauncher.cfg"),
        (
            home.map(|d| d.join("Library/Application Support/PrismLauncher")),
            "Prism Launcher",
            "prismlauncher.cfg",
        ),
        (appdata.map(|d| d.join("PolyMC")), "PolyMC", "polymc.cfg"),
        (home.map(|d| d.join(".local/share/PolyMC")), "PolyMC", "polymc.cfg"),
    ] {
        if let Some(root) = root {
            multimc_family(&root, label, cfg, &mut list);
        }
    }

    // Launchers where each subfolder is a game folder itself.
    for (folder, label, sub) in [
        (appdata.map(|d| d.join("ModrinthApp/profiles")), "Modrinth App", None),
        (appdata.map(|d| d.join("com.modrinth.theseus/profiles")), "Modrinth App", None),
        (home.map(|d| d.join(".local/share/ModrinthApp/profiles")), "Modrinth App", None),
        (
            home.map(|d| d.join("Library/Application Support/ModrinthApp/profiles")),
            "Modrinth App",
            None,
        ),
        (home.map(|d| d.join("curseforge/minecraft/Instances")), "CurseForge", None),
        (home.map(|d| d.join(".lunarclient/profiles")), "Lunar Client", None),
        (appdata.map(|d| d.join("ATLauncher/instances")), "ATLauncher", None),
        (appdata.map(|d| d.join("gdlauncher_next/instances")), "GDLauncher", None),
        (
            appdata.map(|d| d.join("gdlauncher_carbon/data/instances")),
            "GDLauncher",
            Some("instance"),
        ),
        (appdata.map(|d| d.join(".technic/modpacks")), "Technic", None),
        (local.map(|d| d.join(".ftba/instances")), "FTB App", None),
    ] {
        if let Some(folder) = folder {
            subfolders(&folder, label, sub, &mut list);
        }
    }

    bedrock(env, &mut list);

    deduplicate(list)
}

fn deduplicate(list: Vec<Source>) -> Vec<Source> {
    let mut seen = std::collections::HashSet::new();
    list.into_iter().filter(|f| seen.insert(f.id.clone())).collect()
}

fn official(root: &Path, list: &mut Vec<Source>) {
    if !root.is_dir() {
        return;
    }
    list.push(Source::of_game("Global folder", "Minecraft (.minecraft)", root, Origin::Launcher));
    // Profiles of the official launcher with a game folder of their own.
    for file in ["launcher_profiles.json", "launcher_profiles_microsoft_store.json"] {
        let Ok(text) = fs::read_to_string(root.join(file)) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let Some(profiles) = json.get("profiles").and_then(|p| p.as_object()) else {
            continue;
        };
        for (id, profile) in profiles {
            let Some(dir) = profile.get("gameDir").and_then(|g| g.as_str()).filter(|g| !g.is_empty()) else {
                continue;
            };
            let dir = PathBuf::from(dir);
            if !dir.is_dir() {
                continue;
            }
            let name = profile
                .get("name")
                .and_then(|n| n.as_str())
                .filter(|n| !n.is_empty())
                .unwrap_or(id);
            list.push(Source::of_game(name, "Minecraft (.minecraft)", &dir, Origin::Launcher));
        }
    }
}

fn multimc_family(root: &Path, label: &str, cfg: &str, list: &mut Vec<Source>) {
    if !root.is_dir() {
        return;
    }
    let instances = match read_ini_key(&root.join(cfg), "InstanceDir") {
        Some(value) => {
            let path = PathBuf::from(value);
            if path.is_absolute() { path } else { root.join(path) }
        }
        None => root.join("instances"),
    };
    for dir in folders_in(&instances) {
        let instance_cfg = dir.join("instance.cfg");
        if !instance_cfg.is_file() {
            continue;
        }
        let Some(game) = [".minecraft", "minecraft"].iter().map(|n| dir.join(n)).find(|d| d.is_dir()) else {
            continue;
        };
        let name = read_ini_key(&instance_cfg, "name")
            .filter(|n| !n.is_empty() && !n.contains('\\'))
            .unwrap_or_else(|| name_of(&dir));
        list.push(Source::of_game(&name, label, &game, Origin::Launcher));
    }
}

fn subfolders(folder: &Path, label: &str, sub: Option<&str>, list: &mut Vec<Source>) {
    for dir in folders_in(folder) {
        let game = match sub {
            Some(s) => dir.join(s),
            None => dir.clone(),
        };
        if !looks_like_game(&game) {
            continue;
        }
        let name = name_in_json(&dir.join("instance.json")).unwrap_or_else(|| name_of(&dir));
        list.push(Source::of_game(&name, label, &game, Origin::Launcher));
    }
}

fn bedrock(env: &Environment, list: &mut Vec<Source>) {
    let mut folders = Vec::new();
    if let Some(appdata) = &env.appdata {
        for user in folders_in(&appdata.join("Minecraft Bedrock/Users")) {
            folders.push(user.join("games/com.mojang/Screenshots"));
        }
    }
    if let Some(local) = &env.localappdata {
        let state = local.join("Packages/Microsoft.MinecraftUWP_8wekyb3d8bbwe/LocalState");
        folders.push(state.join("games/com.mojang/Screenshots"));
        folders.push(state.join("Screenshots"));
    }
    let existing: Vec<PathBuf> = folders.into_iter().filter(|c| c.is_dir()).collect();
    for (i, folder) in existing.iter().enumerate() {
        let name = if existing.len() > 1 { format!("Bedrock {}", i + 1) } else { "Bedrock".to_string() };
        list.push(Source::new(&name, "Minecraft Bedrock", folder, Origin::Launcher, true));
    }
}

/// Direct subfolders of `dir`, sorted by name.
fn folders_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut list: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir() || t.is_symlink()).unwrap_or(false))
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    list.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    list
}

/// A folder looks like a game folder if it has something Minecraft creates.
fn looks_like_game(dir: &Path) -> bool {
    ["screenshots", "options.txt", "saves", "mods", "resourcepacks", "logs"]
        .iter()
        .any(|n| dir.join(n).exists())
}

/// Checks that `dir` is the game folder of a Minecraft client: it has an `options.txt` with the
/// game options.
pub fn is_client(dir: &Path) -> bool {
    let Ok(bytes) = fs::read(dir.join("options.txt")) else {
        return false;
    };
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(64 * 1024)]);
    text.contains("fov:") || text.contains("renderDistance:") || text.contains("key_key.")
}

/// Looks for a game folder in `dir` or in its `.minecraft`/`minecraft` subfolder.
pub fn game_in(dir: &Path) -> Option<PathBuf> {
    if is_client(dir) {
        return Some(dir.to_path_buf());
    }
    [".minecraft", "minecraft"].iter().map(|n| dir.join(n)).find(|d| is_client(d))
}

/// Readable name for a game folder found outside the launchers.
pub fn game_name(game: &Path) -> String {
    let name = name_of(game);
    if name.eq_ignore_ascii_case(".minecraft") || name.eq_ignore_ascii_case("minecraft") {
        if let Some(parent) = game.parent().filter(|p| p.file_name().is_some()) {
            let n = name_of(parent);
            if !n.eq_ignore_ascii_case("Roaming") {
                return n;
            }
        }
    }
    name
}

fn name_of(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| dir.to_string_lossy().into_owned())
}

/// Reads `key=value` from an INI-style configuration file.
fn read_ini_key(file: &Path, key: &str) -> Option<String> {
    let text = fs::read_to_string(file).ok()?;
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k.trim() == key {
            let v = v.trim();
            let v = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(v);
            return Some(v.to_string());
        }
    }
    None
}

fn name_in_json(file: &Path) -> Option<String> {
    let text = fs::read_to_string(file).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    json.get("name")
        .and_then(|n| n.as_str())
        .filter(|n| !n.is_empty())
        .map(|n| n.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment(base: &Path) -> Environment {
        Environment {
            appdata: Some(base.join("Roaming")),
            localappdata: Some(base.join("Local")),
            home: Some(base.join("home")),
        }
    }

    fn create(path: &Path) {
        fs::create_dir_all(path).unwrap();
    }

    #[test]
    fn finds_every_launcher() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let env = environment(base);

        // Official, with a profile that uses another folder.
        let global = base.join("Roaming/.minecraft");
        create(&global.join("screenshots"));
        let elsewhere = base.join("games/other-profile");
        create(&elsewhere);
        fs::write(
            global.join("launcher_profiles.json"),
            serde_json::json!({ "profiles": {
                "a1": { "name": "Survival", "gameDir": elsewhere },
                "b2": { "name": "Normal" }
            }})
            .to_string(),
        )
        .unwrap();

        // Prism: one instance with `minecraft` and another with `.minecraft`.
        let prism = base.join("Roaming/PrismLauncher");
        create(&prism.join("instances/one/minecraft/screenshots"));
        fs::write(prism.join("instances/one/instance.cfg"), "[General]\nname=Fabric 26.2\n").unwrap();
        create(&prism.join("instances/two/.minecraft"));
        fs::write(prism.join("instances/two/instance.cfg"), "name=Creative\n").unwrap();
        create(&prism.join("instances/_LAUNCHER_TEMP")); // without instance.cfg: ignored
        fs::write(prism.join("prismlauncher.cfg"), "InstanceDir=instances\n").unwrap();

        // Modrinth and Lunar.
        create(&base.join("Roaming/ModrinthApp/profiles/Farm/screenshots"));
        create(&base.join("Roaming/ModrinthApp/profiles/empty")); // does not look like a game
        create(&base.join("home/.lunarclient/profiles/26.3-a/screenshots"));

        // Bedrock.
        create(&base.join("Roaming/Minecraft Bedrock/Users/123/games/com.mojang/Screenshots"));

        let sources = discover(&env);
        let summary: Vec<(String, String)> =
            sources.iter().map(|f| (f.launcher.clone(), f.name.clone())).collect();
        assert_eq!(
            summary,
            vec![
                ("Minecraft (.minecraft)".to_string(), "Global folder".to_string()),
                ("Minecraft (.minecraft)".to_string(), "Survival".to_string()),
                ("Prism Launcher".to_string(), "Fabric 26.2".to_string()),
                ("Prism Launcher".to_string(), "Creative".to_string()),
                ("Modrinth App".to_string(), "Farm".to_string()),
                ("Lunar Client".to_string(), "26.3-a".to_string()),
                ("Minecraft Bedrock".to_string(), "Bedrock".to_string()),
            ]
        );
        let prism_one = sources.iter().find(|f| f.name == "Fabric 26.2").unwrap();
        assert!(prism_one.folder.ends_with("one/minecraft/screenshots"));
        assert!(sources.iter().find(|f| f.name == "Bedrock").unwrap().recursive);
    }

    #[test]
    fn prism_with_its_own_instances_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let other = base.join("D/instances");
        create(&other.join("x/.minecraft"));
        fs::write(other.join("x/instance.cfg"), "name=Ex\n").unwrap();
        let prism = base.join("Roaming/PrismLauncher");
        create(&prism);
        fs::write(prism.join("prismlauncher.cfg"), format!("InstanceDir={}\n", other.display())).unwrap();
        let sources = discover(&environment(base));
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].name, "Ex");
    }

    #[test]
    fn recognizes_a_client_by_its_options_txt() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("inst/minecraft");
        create(&game);
        assert!(!is_client(&game));
        fs::write(game.join("options.txt"), "version:4671\nfov:0.0\n").unwrap();
        assert!(is_client(&game));
        assert_eq!(game_in(&tmp.path().join("inst")), Some(tmp.path().join("inst/minecraft")));
        // Just any options.txt does not count.
        let other = tmp.path().join("project");
        create(&other);
        fs::write(other.join("options.txt"), "color=blue\n").unwrap();
        assert!(!is_client(&other));
    }

    #[test]
    fn game_folder_names() {
        assert_eq!(game_name(Path::new("/x/instances/My pack/.minecraft")), "My pack");
        assert_eq!(game_name(Path::new("/x/Roaming/.minecraft")), ".minecraft");
        assert_eq!(game_name(Path::new("/x/profiles/Farm")), "Farm");
    }
}
