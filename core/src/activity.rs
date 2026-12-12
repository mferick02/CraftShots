//! Text log of what the app does, to be able to check what happened.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

const MAX_SIZE: u64 = 512 * 1024;

pub struct ActivityLog {
    file: PathBuf,
}

impl ActivityLog {
    pub fn new(file: &Path) -> ActivityLog {
        // If the log grew too much, only its second half is kept.
        if let Ok(meta) = fs::metadata(file) {
            if meta.len() > MAX_SIZE {
                if let Ok(bytes) = fs::read(file) {
                    let half = bytes.len() / 2;
                    let cut = bytes[half..]
                        .iter()
                        .position(|b| *b == b'\n')
                        .map(|i| half + i + 1)
                        .unwrap_or(0);
                    let _ = fs::write(file, &bytes[cut..]);
                }
            }
        }
        ActivityLog { file: file.to_path_buf() }
    }

    pub fn write_line(&self, text: &str) {
        if let Some(parent) = self.file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&self.file) {
            let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
            let _ = writeln!(f, "{now}  {text}");
        }
    }
}
