//! Work with files that must not hold the window up: listing the library folder and sending
//! screenshots to the recycle bin or taking them out of it.
//!
//! A single thread does it all, in order: that way a listing requested after a deletion never
//! brings the deleted screenshot back.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use craftshots_core::{Screenshot, library};
use eframe::egui;

#[derive(Debug, PartialEq)]
pub enum FileTask {
    List(PathBuf),
    Delete(PathBuf),
    Restore(PathBuf),
}

#[derive(Debug)]
pub enum Done {
    /// Folder listed and its screenshots.
    Ready(PathBuf, Vec<Screenshot>),
    Deleted(PathBuf, Result<(), String>),
    Restored(PathBuf, Result<(), String>),
}

pub fn start(ctx: egui::Context) -> (Sender<FileTask>, Receiver<Done>) {
    let (ask, orders) = channel();
    let (count, done_tasks) = channel();
    std::thread::spawn(move || {
        for task in orders {
            let done_task = match task {
                FileTask::List(folder) => {
                    let list = library::list_all(&folder);
                    Done::Ready(folder, list)
                }
                FileTask::Delete(path) => {
                    let outcome = delete(&path);
                    Done::Deleted(path, outcome)
                }
                FileTask::Restore(path) => {
                    let outcome = restore(&path);
                    Done::Restored(path, outcome)
                }
            };
            if count.send(done_task).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    (ask, done_tasks)
}

/// Sends a screenshot to the recycle bin.
fn delete(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(()); // it was deleted some other way
    }
    trash::delete(path).map_err(|e| e.to_string())
}

/// Returns to its place the screenshot that was deleted from that path.
#[cfg(windows)]
fn restore(path: &Path) -> Result<(), String> {
    use craftshots_core::paths;
    let key = paths::key(path);
    let trashed = trash::os_limited::list()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|item| paths::key(&item.original_path()) == key)
        .max_by_key(|item| item.time_deleted)
        .ok_or("it is no longer in the recycle bin")?;
    trash::os_limited::restore_all([trashed]).map_err(|e| e.to_string())?;
    if path.exists() { Ok(()) } else { Err("Windows did not return it to its folder".into()) }
}

#[cfg(not(windows))]
fn restore(_path: &Path) -> Result<(), String> {
    Err("only available on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uses the real recycle bin (and leaves it as it was), so it has to be asked for:
    /// `cargo test -p craftshots -- --ignored`
    #[test]
    #[ignore]
    fn the_recycle_bin_keeps_and_returns_a_screenshot() {
        let tmp = tempfile::tempdir().unwrap();
        let path = craftshots_core::paths::normalize(tmp.path()).join("2026-12-09_14.32.05 (tést ñ).png");
        std::fs::write(&path, b"content").unwrap();
        delete(&path).unwrap();
        assert!(!path.exists());
        restore(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"content");
        assert!(restore(&path).is_err(), "there is nothing left to restore");
    }
}
