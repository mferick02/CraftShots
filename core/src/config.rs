//! The user's preferences, saved as JSON.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::sources::Origin;

/// A screenshots folder that does not come from scanning the launchers: the user added it by hand
/// or it was detected with the game running.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SavedSource {
    pub folder: PathBuf,
    pub name: String,
    pub launcher: String,
    pub origin: Origin,
    #[serde(default)]
    pub recursive: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Folder where the screenshots are gathered. Without it the app copies nothing.
    pub destination: Option<PathBuf>,
    /// Move new screenshots instead of copying them.
    pub move_files: bool,
    /// Add the name of the instance to the file name.
    pub instance_suffix: bool,
    /// Read the names in the screenshots to list who is in them. Off unless the user asks for it:
    /// it is work for the computer that gathering does not need. Only the window does it.
    pub find_players: bool,
    pub extra_sources: Vec<SavedSource>,
    /// Ids of the folders the user turned off.
    pub disabled: Vec<String>,
}

impl Config {
    pub fn load(file: &Path) -> Config {
        fs::read_to_string(file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        write_atomic(file, text.as_bytes())
    }
}

/// Writes to a temporary file first and then renames it, so as not to leave a half-written file if
/// the app closes meanwhile.
pub fn write_atomic(file: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut temporal = file.as_os_str().to_os_string();
    temporal.push(".tmp");
    let temporal = PathBuf::from(temporal);
    fs::write(&temporal, data)?;
    fs::rename(&temporal, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("sub").join("settings.json");
        let mut c = Config::default();
        c.destination = Some(tmp.path().join("photos"));
        c.move_files = true;
        c.disabled.push("x".into());
        c.save(&file).unwrap();
        assert_eq!(Config::load(&file), c);
    }

    #[test]
    fn a_broken_file_gives_the_defaults() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("settings.json");
        std::fs::write(&file, "{ this is not json").unwrap();
        assert_eq!(Config::load(&file), Config::default());
    }
}
