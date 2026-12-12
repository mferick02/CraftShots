//! Brings in at once the screenshots the user kept by hand in another folder.
//!
//! It goes in two stages. First the folder is checked without copying anything: each image is
//! compared by content with what is already in the library folder, so a different name does not
//! matter. When the user sees the result and confirms it, only the missing ones are copied. The
//! source folder is never touched.

use std::collections::{HashMap, VecDeque};
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::engine::{collect, list_images, same_content};
use crate::paths;
use crate::sources::{Origin, Source};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ImportPhase {
    /// Comparing the folder with what is already there; nothing is copied yet.
    Checking,
    /// Check finished: waiting for the user to confirm it.
    Ready,
    Copying,
    Finished,
}

/// What the window shows about an import.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct UiImport {
    pub folder: String,
    /// Name of the folder, without the path.
    pub name: String,
    pub phase: ImportPhase,
    /// Images in the folder.
    pub total: usize,
    /// Progress of the current phase: checked out of `total` or copied out of `new_count`.
    pub done: usize,
    /// The ones that are not in the library folder.
    pub new_count: usize,
    /// The ones that were already there, or are repeated within the folder itself.
    pub repeated: usize,
    pub copied: usize,
    pub failed: usize,
}

pub struct ImportJob {
    /// The source folder; its name tells files apart if two names clash.
    source: Source,
    destination: PathBuf,
    phase: ImportPhase,
    to_check: VecDeque<(PathBuf, Metadata)>,
    to_copy: VecDeque<(PathBuf, Metadata)>,
    /// Files already seen, by size: those in the library folder and the new ones of this folder.
    /// The content is only compared if the size matches.
    known_players: HashMap<u64, Vec<PathBuf>>,
    total: usize,
    new_count: usize,
    repeated: usize,
    copied: usize,
    failed: usize,
}

impl ImportJob {
    /// Prepares the check of `folder` (with its subfolders) against `destination`.
    pub fn new(folder: &Path, destination: &Path) -> Result<ImportJob, String> {
        if !folder.is_dir() {
            return Err("That folder does not exist.".into());
        }
        let folder = paths::normalize(folder);
        let destination = paths::normalize(destination);
        if paths::is_within(&folder, &destination) {
            return Err("That is already the folder where the screenshots are gathered.".into());
        }
        // If the chosen folder contains the library, what is in the library does not count.
        let to_check: VecDeque<(PathBuf, Metadata)> = list_images(&folder, true)
            .into_iter()
            .filter(|(path, _)| !paths::is_within(path, &destination))
            .collect();
        if to_check.is_empty() {
            return Err("No screenshots were found in that folder.".into());
        }
        let mut known_players: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        for (path, meta) in list_images(&destination, true) {
            known_players.entry(meta.len()).or_default().push(path);
        }
        let name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| folder.display().to_string());
        Ok(ImportJob {
            source: Source::new(&name, "Imported by hand", &folder, Origin::Manual, true),
            destination,
            phase: ImportPhase::Checking,
            total: to_check.len(),
            to_check,
            to_copy: VecDeque::new(),
            known_players,
            new_count: 0,
            repeated: 0,
            copied: 0,
            failed: 0,
        })
    }

    pub fn phase(&self) -> ImportPhase {
        self.phase
    }

    pub fn folder(&self) -> &Path {
        &self.source.folder
    }

    /// There is pending work that does not depend on the user.
    pub fn working(&self) -> bool {
        matches!(self.phase, ImportPhase::Checking | ImportPhase::Copying)
    }

    /// The user accepts: the new screenshots are copied. Only valid once the check is finished.
    pub fn confirm(&mut self) -> bool {
        if self.phase != ImportPhase::Ready {
            return false;
        }
        self.phase = ImportPhase::Copying;
        true
    }

    /// Works for at most `slice`. Returns `false` if there was nothing to do.
    pub fn advance(&mut self, slice: Duration) -> bool {
        if !self.working() {
            return false;
        }
        let limit = Instant::now() + slice;
        loop {
            match self.phase {
                ImportPhase::Checking => match self.to_check.pop_front() {
                    Some((path, meta)) => self.check(path, meta),
                    None => {
                        self.phase = if self.new_count == 0 { ImportPhase::Finished } else { ImportPhase::Ready };
                    }
                },
                ImportPhase::Copying => match self.to_copy.pop_front() {
                    Some((path, meta)) => self.copy(&path, &meta),
                    None => self.phase = ImportPhase::Finished,
                },
                ImportPhase::Ready | ImportPhase::Finished => break,
            }
            if Instant::now() >= limit {
                break;
            }
        }
        true
    }

    fn check(&mut self, path: PathBuf, meta: Metadata) {
        let repeated = self
            .known_players
            .get(&meta.len())
            .is_some_and(|equal| equal.iter().any(|other| same_content(&path, other).unwrap_or(false)));
        if repeated {
            self.repeated += 1;
        } else {
            // It is noted down so that another identical copy in the same folder does not count
            // twice.
            self.known_players.entry(meta.len()).or_default().push(path.clone());
            self.new_count += 1;
            self.to_copy.push_back((path, meta));
        }
    }

    fn copy(&mut self, path: &Path, meta: &Metadata) {
        match collect(path, meta, &self.source, &self.destination, false, false) {
            Ok(imported) if imported.fresh => self.copied += 1,
            Ok(_) => {
                // It got to the library folder some other way while waiting for the confirmation.
                self.new_count -= 1;
                self.repeated += 1;
            }
            Err(_) => self.failed += 1,
        }
    }

    pub fn state(&self) -> UiImport {
        let done = match self.phase {
            ImportPhase::Checking => self.total - self.to_check.len(),
            ImportPhase::Ready => self.total,
            ImportPhase::Copying | ImportPhase::Finished => self.copied + self.failed,
        };
        UiImport {
            folder: self.source.folder.display().to_string(),
            name: self.source.name.clone(),
            phase: self.phase,
            total: self.total,
            done,
            new_count: self.new_count,
            repeated: self.repeated,
            copied: self.copied,
            failed: self.failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn write_to(path: &Path, content: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut v: Vec<String> =
            fs::read_dir(folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    /// Advances until the import has no work of its own.
    fn complete(t: &mut ImportJob) {
        while t.advance(Duration::from_millis(50)) {}
    }

    #[test]
    fn checks_without_copying_and_copies_only_what_is_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let destination = tmp.path().join("photos");
        let folder = tmp.path().join("hand copies");
        write_to(&destination.join("2026-01-01_10.00.00.png"), b"one");
        write_to(&destination.join("2026-01-02_10.00.00.png"), b"two");
        write_to(&folder.join("2026-01-01_10.00.00.png"), b"one"); // same screenshot, same name
        write_to(&folder.join("the castle one.png"), b"two"); // same screenshot with another name
        write_to(&folder.join("2026-01-03_10.00.00.png"), b"three"); // new
        write_to(&folder.join("2026-01-02_10.00.00.png"), b"other"); // same name, another image

        let mut t = ImportJob::new(&folder, &destination).unwrap();
        assert_eq!(t.phase(), ImportPhase::Checking);
        complete(&mut t);
        let e = t.state();
        assert_eq!((e.phase, e.total, e.new_count, e.repeated), (ImportPhase::Ready, 4, 2, 2));
        assert_eq!(names(&destination).len(), 2, "checking copies nothing");

        assert!(t.confirm());
        complete(&mut t);
        let e = t.state();
        assert_eq!((e.phase, e.copied, e.failed), (ImportPhase::Finished, 2, 0));
        assert_eq!(
            names(&destination),
            vec![
                "2026-01-01_10.00.00.png",
                "2026-01-02_10.00.00 (hand copies).png",
                "2026-01-02_10.00.00.png",
                "2026-01-03_10.00.00.png",
            ]
        );
        let kept = fs::read(destination.join("2026-01-02_10.00.00.png")).unwrap();
        assert_eq!(kept, b"two", "it does not overwrite what was there");
        assert_eq!(fs::read(destination.join("2026-01-02_10.00.00 (hand copies).png")).unwrap(), b"other");
        assert_eq!(names(&folder).len(), 4, "the source folder stays as it was");
    }

    #[test]
    fn with_nothing_new_it_ends_without_confirmation() {
        let tmp = tempfile::tempdir().unwrap();
        let destination = tmp.path().join("photos");
        let folder = tmp.path().join("hand");
        write_to(&destination.join("a.png"), b"one");
        write_to(&folder.join("copy of a.png"), b"one");
        let mut t = ImportJob::new(&folder, &destination).unwrap();
        complete(&mut t);
        let e = t.state();
        assert_eq!((e.phase, e.new_count, e.repeated, e.copied), (ImportPhase::Finished, 0, 1, 0));
        assert!(!t.confirm());
        assert_eq!(names(&destination), vec!["a.png"]);
    }

    #[test]
    fn includes_subfolders_and_skips_identical_copies() {
        let tmp = tempfile::tempdir().unwrap();
        let destination = tmp.path().join("photos");
        let folder = tmp.path().join("hand");
        fs::create_dir_all(&destination).unwrap();
        write_to(&folder.join("a.png"), b"one");
        write_to(&folder.join("old world/a (2).png"), b"one"); // the same one, saved twice
        write_to(&folder.join("old world/b.jpg"), b"two");
        write_to(&folder.join("notes.txt"), b"not an image");
        let mut t = ImportJob::new(&folder, &destination).unwrap();
        complete(&mut t);
        assert_eq!((t.state().total, t.state().new_count, t.state().repeated), (3, 2, 1));
        t.confirm();
        complete(&mut t);
        assert_eq!(names(&destination), vec!["a.png", "b.jpg"]);
    }

    #[test]
    fn same_size_with_other_content_is_not_repeated() {
        let tmp = tempfile::tempdir().unwrap();
        let destination = tmp.path().join("photos");
        let folder = tmp.path().join("hand");
        write_to(&destination.join("a.png"), b"AAAA");
        write_to(&folder.join("b.png"), b"BBBB");
        let mut t = ImportJob::new(&folder, &destination).unwrap();
        complete(&mut t);
        assert_eq!((t.state().new_count, t.state().repeated), (1, 0));
    }

    #[test]
    fn rejects_useless_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let destination = tmp.path().join("photos");
        write_to(&destination.join("a.png"), b"one");
        write_to(&destination.join("album/b.png"), b"two");
        fs::create_dir_all(tmp.path().join("empty_one")).unwrap();
        assert!(ImportJob::new(&tmp.path().join("missing"), &destination).is_err());
        assert!(ImportJob::new(&tmp.path().join("empty_one"), &destination).is_err());
        assert!(ImportJob::new(&destination, &destination).is_err());
        assert!(ImportJob::new(&destination.join("album"), &destination).is_err());
    }

    #[test]
    fn a_folder_containing_the_destination_does_not_import_itself() {
        let tmp = tempfile::tempdir().unwrap();
        let images = tmp.path().join("Pictures");
        let destination = images.join("Minecraft");
        write_to(&destination.join("a.png"), b"one");
        write_to(&images.join("loose.png"), b"two");
        let mut t = ImportJob::new(&images, &destination).unwrap();
        complete(&mut t);
        assert_eq!((t.state().total, t.state().new_count), (1, 1));
        t.confirm();
        complete(&mut t);
        assert_eq!(names(&destination), vec!["a.png", "loose.png"]);
    }
}
