//! The screenshots that are already in the library folder, as the gallery shows them.

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Datelike, Local, NaiveDateTime, Timelike};

use crate::engine::list_images;

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];

/// An image in the library folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Screenshot {
    pub path: PathBuf,
    pub name: String,
    /// When it was taken: the date in the name if it has one and, if not, that of the file.
    pub date: NaiveDateTime,
    pub modified: Option<SystemTime>,
    pub size: u64,
}

impl Screenshot {
    fn new(path: PathBuf, meta: &Metadata) -> Screenshot {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let modified = meta.modified().ok();
        let date = date_from_name(&name)
            .or_else(|| modified.map(|t| DateTime::<Local>::from(t).naive_local()))
            .unwrap_or_default();
        Screenshot { path, name, date, modified, size: meta.len() }
    }

    /// When it was taken, to compare it with the date of other files.
    pub fn taken_at(&self) -> SystemTime {
        let local = self.date.and_local_timezone(Local).earliest().map(SystemTime::from);
        local.or(self.modified).unwrap_or(SystemTime::UNIX_EPOCH)
    }

    /// Year and month, for grouping.
    pub fn month(&self) -> (i32, u32) {
        (self.date.year(), self.date.month())
    }

    /// `December 2026`
    pub fn month_title(&self) -> String {
        let month = self.month_name();
        format!("{}{} {}", month[..1].to_uppercase(), &month[1..], self.date.year())
    }

    /// `9 Dec, 14:32`
    pub fn short_date(&self) -> String {
        let f = &self.date;
        format!("{} {}, {}:{:02}", f.day(), &self.month_name()[..3], f.hour(), f.minute())
    }

    /// `9 December 2026, 14:32`
    pub fn long_date(&self) -> String {
        let f = &self.date;
        format!("{} {} {}, {}:{:02}", f.day(), self.month_name(), f.year(), f.hour(), f.minute())
    }

    fn month_name(&self) -> &'static str {
        MONTHS[self.date.month0() as usize]
    }
}

/// The screenshots in the library folder, newest first.
pub fn list_all(destination: &Path) -> Vec<Screenshot> {
    let mut list: Vec<Screenshot> =
        list_images(destination, false).into_iter().map(|(path, meta)| Screenshot::new(path, &meta)).collect();
    list.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| b.name.cmp(&a.name)));
    list
}

/// Minecraft names screenshots by date: `2026-12-09_14.32.05.png`.
fn date_from_name(name: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(name.get(..19)?, "%Y-%m-%d_%H.%M.%S").ok()
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_date_comes_from_the_name_newest_first() {
        let tmp = tempfile::tempdir().unwrap();
        for name in ["2026-01-19_21.37.39.png", "2026-12-09_14.32.05 (Fabric 26.2).png", "2025-03-01_09.05.00.jpeg"] {
            fs::write(tmp.path().join(name), b"x").unwrap();
        }
        fs::write(tmp.path().join("notes.txt"), b"x").unwrap();
        let list = list_all(tmp.path());
        let names: Vec<&str> = list.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            ["2026-12-09_14.32.05 (Fabric 26.2).png", "2026-01-19_21.37.39.png", "2025-03-01_09.05.00.jpeg"]
        );
        assert_eq!(list[0].month_title(), "December 2026");
        assert_eq!(list[0].short_date(), "9 Dec, 14:32");
        assert_eq!(list[2].long_date(), "1 March 2025, 9:05");
        assert_eq!(list[1].month(), (2026, 1));
    }

    #[test]
    fn without_a_date_in_the_name_the_file_date_is_used() {
        let tmp = tempfile::tempdir().unwrap();
        // 2026-06-15 12:00 UTC: it is June in every time zone.
        let june = SystemTime::UNIX_EPOCH + Duration::from_secs(1_781_524_800);
        for name in ["ñandú at the base at sunset.png", "short.png"] {
            let path = tmp.path().join(name);
            fs::write(&path, b"x").unwrap();
            File::options().write(true).open(&path).unwrap().set_modified(june).unwrap();
        }
        let list = list_all(tmp.path());
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|c| c.month() == (2026, 6)), "{list:?}");
    }
}
