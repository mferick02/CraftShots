//! Detects Minecraft instances by looking at the running processes.
//!
//! Minecraft Java is a `java`/`javaw` process. Its game folder can be worked out without touching
//! the game, trying in this order:
//!
//! 1. the `--gameDir` argument, used by the official launcher and most others;
//! 2. `-Djava.library.path`, which in Prism and MultiMC points to the `natives` folder of the
//!    instance (they pass `--gameDir` some other way);
//! 3. the working directory of the process.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::sources::{game_in, is_client};

/// Times a process whose folder could not be worked out yet is tried again (a newly created
/// instance takes a while to write its `options.txt`).
const MAX_ATTEMPTS: u8 = 40;

/// Works out the game folder from the command line and the working directory of a Java process.
pub fn game_folder(cmd: &[String], cwd: Option<&Path>) -> Option<PathBuf> {
    // 1. --gameDir <path> or --gameDir=<path>
    for (i, arg) in cmd.iter().enumerate() {
        let value = if arg == "--gameDir" {
            cmd.get(i + 1).map(|s| s.as_str())
        } else {
            arg.strip_prefix("--gameDir=")
        };
        if let Some(value) = value {
            let dir = PathBuf::from(value.trim_matches('"'));
            if dir.is_dir() {
                return Some(dir);
            }
        }
    }
    // 2. -Djava.library.path=<instance>/natives
    for arg in cmd {
        let Some(value) = arg.strip_prefix("-Djava.library.path=") else {
            continue;
        };
        for piece in std::env::split_paths(value.trim_matches('"')) {
            let mut current = Some(piece.as_path());
            for _ in 0..3 {
                let Some(dir) = current else { break };
                if let Some(game) = game_in(dir) {
                    return Some(game);
                }
                current = dir.parent();
            }
        }
    }
    // 3. working directory
    cwd.filter(|d| is_client(d)).map(|d| d.to_path_buf())
}

fn is_java(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == "java" || n == "javaw" || n == "java.exe" || n == "javaw.exe"
}

/// Watches the Java processes and reports each game folder only once.
pub struct Detector {
    system: System,
    /// Java processes already seen → attempts they have left (0 = solved or discarded).
    shown: HashMap<Pid, u8>,
}

impl Detector {
    pub fn new() -> Option<Detector> {
        Some(Detector { system: System::new().ok()?, shown: HashMap::new() })
    }

    /// Checks the processes and returns the game folders just worked out.
    pub fn poll(&mut self) -> Vec<PathBuf> {
        // First only the list of processes, which is cheap.
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        let java: Vec<Pid> = self
            .system
            .processes()
            .iter()
            .filter(|(_, p)| is_java(&p.name().to_string_lossy()))
            .map(|(pid, _)| *pid)
            .collect();
        self.shown.retain(|pid, _| java.contains(pid));

        let pending: Vec<Pid> = java
            .iter()
            .copied()
            .filter(|pid| self.shown.get(pid).copied().unwrap_or(MAX_ATTEMPTS) > 0)
            .collect();
        if pending.is_empty() {
            return Vec::new();
        }
        // The command line and the directory are only read for the pending Java ones.
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pending),
            false,
            ProcessRefreshKind::nothing()
                .with_cmd(UpdateKind::OnlyIfNotSet)
                .with_cwd(UpdateKind::Always),
        );

        let mut found = Vec::new();
        for pid in pending {
            let remaining = self.shown.entry(pid).or_insert(MAX_ATTEMPTS);
            let Some(process) = self.system.process(pid) else {
                *remaining = 0;
                continue;
            };
            let cmd: Vec<String> = process.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
            match game_folder(&cmd, process.cwd()) {
                Some(dir) => {
                    *remaining = 0;
                    found.push(dir);
                }
                None => *remaining -= 1,
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn client(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("options.txt"), "version:4671\nfov:0.0\n").unwrap();
    }

    #[test]
    fn the_official_launcher_uses_game_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("new profile");
        fs::create_dir_all(&game).unwrap(); // still without options.txt: the argument is enough
        let j = game.to_string_lossy().into_owned();
        let cmd = args(&["javaw.exe", "-Xmx2G", "net.minecraft.client.main.Main", "--gameDir", &j, "--width", "854"]);
        assert_eq!(game_folder(&cmd, None), Some(game.clone()));
        let cmd = args(&["javaw.exe", &format!("--gameDir={j}")]);
        assert_eq!(game_folder(&cmd, None), Some(game));
    }

    #[test]
    fn prism_is_deduced_from_the_natives_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let instance = tmp.path().join("instances/Fabric 26.2");
        client(&instance.join("minecraft"));
        fs::create_dir_all(instance.join("natives")).unwrap();
        let natives = instance.join("natives").to_string_lossy().into_owned();
        let cmd = args(&[
            "javaw.exe",
            "-Xms512m",
            &format!("-Djava.library.path={natives}"),
            "-cp",
            "NewLaunch.jar",
            "org.prismlauncher.EntryPoint",
        ]);
        assert_eq!(game_folder(&cmd, None), Some(instance.join("minecraft")));
    }

    #[test]
    fn working_directory_as_a_last_resort() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("profile");
        client(&game);
        let cmd = args(&["java", "-jar", "client.jar"]);
        assert_eq!(game_folder(&cmd, Some(&game)), Some(game));
    }

    #[test]
    fn just_any_java_does_not_count() {
        let tmp = tempfile::tempdir().unwrap();
        // A server or a project with a screenshots folder but without the game's options.txt.
        let dir = tmp.path().join("server");
        fs::create_dir_all(dir.join("screenshots")).unwrap();
        fs::write(dir.join("server.properties"), "motd=hello\n").unwrap();
        let natives = dir.join("libs").to_string_lossy().into_owned();
        let cmd = args(&["java", &format!("-Djava.library.path={natives}"), "-jar", "paper.jar", "nogui"]);
        assert_eq!(game_folder(&cmd, Some(&dir)), None);
    }
}
