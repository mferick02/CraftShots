//! The album: what was read in each screenshot and what the user corrected.
//!
//! No image is looked at here, and nothing is decided either: who is who comes from putting
//! everything together, in [`crate::registry`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::nametag::Hit;
use crate::reader::Certainty;

pub const FILE: &str = "players.json";
/// Changes when screenshots are read better than before: they are all read again.
const READER: u32 = 1;
/// How much worse a name that was searched for may fit and still replace a name read there.
const DOUBT: f32 = 0.04;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Album {
    reader: u32,
    /// What was found in each screenshot, by file name.
    pub screenshots: BTreeMap<String, ScanRecord>,
    /// By player name.
    pub corrections: BTreeMap<String, Correction>,
}

/// What the user changed by hand about a player.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Correction {
    /// It is not shown in the list: it was not a player, or they do not care about them.
    pub hidden: bool,
    /// Screenshots they are not in.
    pub not_in: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanRecord {
    /// Every name floating in the screenshot.
    pub names: Vec<NameTag>,
    /// Players who were searched for one by one, because they were around when it was taken.
    pub searched: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NameTag {
    pub text: String,
    pub certainty: Certainty,
    pub place: Hit,
    /// It was not read: that name was searched for and it fits.
    #[serde(default)]
    pub searched: bool,
}

/// What there is to look for in a screenshot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    pub screenshot: String,
    /// Read all the names. Otherwise it was done already.
    pub read: bool,
    /// Players to search for one by one.
    pub names: Vec<String>,
}

/// What was found when carrying out a job.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub job: Job,
    pub names: Vec<NameTag>,
}

impl Album {
    /// A file that is missing or broken gives an empty album.
    pub fn load(file: &Path) -> Album {
        let read = std::fs::read(file).ok().and_then(|d| serde_json::from_slice::<Album>(&d).ok());
        let mut album = read.unwrap_or_default();
        if album.reader != READER {
            album.screenshots.clear();
            album.reader = READER;
        }
        album
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        craftshots_core::config::write_atomic(file, &serde_json::to_vec(self)?)
    }

    fn correct(&mut self, player: &str) -> &mut Correction {
        self.corrections.entry(player.into()).or_default()
    }

    pub fn set_hidden(&mut self, player: &str, hidden: bool) {
        self.correct(player).hidden = hidden;
    }

    pub fn remove_screenshot(&mut self, player: &str, screenshot: &str) {
        self.correct(player).not_in.insert(screenshot.into());
    }

    /// Stores what was found.
    pub fn record(&mut self, r: Outcome) {
        let scan = self.screenshots.entry(r.job.screenshot).or_default();
        scan.searched.extend(r.job.names);
        for fresh in r.names {
            if fresh.searched {
                scan.add_searched(fresh);
            } else {
                scan.names.push(fresh);
            }
        }
    }
}

impl ScanRecord {
    /// A name that was searched for is worth more than what was read in the same place if it fits
    /// the same or if it completes it.
    fn add_searched(&mut self, fresh: NameTag) {
        let overlaps = |t: &NameTag| {
            let (a, b) = (&t.place, &fresh.place);
            (a.y - b.y).abs() < 4.0 * a.scale.max(b.scale)
                && a.x < b.x + b.width * b.scale
                && b.x < a.x + a.width * a.scale
        };
        let worse = |t: &NameTag| {
            fresh.text.contains(&t.text) || fresh.place.similarity >= t.place.similarity - DOUBT
        };
        if self.names.iter().filter(|t| overlaps(t)).all(worse) {
            self.names.retain(|t| !overlaps(t));
            self.names.push(fresh);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn tag(text: &str, x: f32, similarity: f32) -> NameTag {
        let place = Hit { similarity, x, y: 50.0, scale: 3.0, width: text.len() as f32 * 6.0 };
        NameTag { text: text.into(), certainty: Certainty::Alone, place, searched: false }
    }

    pub fn read(screenshot: &str, names: Vec<NameTag>) -> Outcome {
        let job = Job { screenshot: screenshot.into(), read: true, ..Job::default() };
        Outcome { job, names, ..Outcome::default() }
    }

    fn searched(text: &str, x: f32, similarity: f32) -> Outcome {
        let job = Job { screenshot: "one.png".into(), names: vec![text.into()], ..Job::default() };
        Outcome { job, names: vec![NameTag { searched: true, ..tag(text, x, similarity) }], ..Outcome::default() }
    }

    fn texts(album: &Album) -> Vec<&str> {
        album.screenshots["one.png"].names.iter().map(|t| t.text.as_str()).collect()
    }

    #[test]
    fn a_name_that_was_searched_for_completes_what_was_read() {
        let mut album = Album::default();
        album.record(read("one.png", vec![tag("na_77", 40.0, 0.95), tag("Bruno", 900.0, 0.99)]));
        album.record(searched("Anna_77", 10.0, 0.80));
        assert_eq!(texts(&album), ["Bruno", "Anna_77"]);
        album.record(searched("Brumo", 900.0, 0.85));
        assert_eq!(texts(&album), ["Bruno", "Anna_77"], "what was read fits clearly better");
        assert_eq!(album.screenshots["one.png"].searched.len(), 2);
    }

    #[test]
    fn saves_and_reads_back_the_same() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(FILE);
        let mut album = Album::load(&file);
        album.record(read("one.png", vec![tag("Anna", 1.0, 0.9)]));
        album.set_hidden("Bruno", true);
        album.remove_screenshot("Anna", "two.png");
        album.save(&file).unwrap();
        assert_eq!(Album::load(&file), album);

        // Read by an older version: the screenshots are read again, the corrections stay.
        album.reader = 0;
        album.save(&file).unwrap();
        let again = Album::load(&file);
        assert!(again.screenshots.is_empty() && again.corrections == album.corrections);
        std::fs::write(&file, "{broken").unwrap();
        assert!(Album::load(&file).corrections.is_empty());
    }
}
