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
/// Folder with the skins of the players, next to the album.
pub const SKINS_FOLDER: &str = "skins";
/// Changes when screenshots are read better than before: they are all read again.
const READER: u32 = 1;
/// Smallest name size at which a face can be made out below it (about 24 pixels).
const MIN_FACE_SCALE: f32 = 1.3;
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
    /// Skins added from a file.
    pub skins: BTreeSet<String>,
    /// Skins that are not theirs.
    pub not_theirs: BTreeSet<String>,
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
    /// Skins whose face was searched for.
    pub faces: BTreeSet<String>,
    pub lookalikes: Vec<Lookalike>,
    /// The skin of a face right in the middle: in the third person view, whoever plays.
    pub middle: Option<WornSkin>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NameTag {
    pub text: String,
    pub certainty: Certainty,
    pub place: Hit,
    /// The skin worn by whoever is below, if it was recognized.
    pub skin: Option<WornSkin>,
    /// It was not read: that name was searched for and it fits.
    #[serde(default)]
    pub searched: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WornSkin {
    /// Name of the file in the skins folder, without `.png`.
    pub id: String,
    pub similarity: f32,
}

/// Someone whose name cannot be read, but who wears a skin of that player.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lookalike {
    pub player: String,
    pub skin: WornSkin,
    pub place: Hit,
}

/// What there is to look for in a screenshot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    pub screenshot: String,
    /// Read all the names. Otherwise it was done already.
    pub read: bool,
    pub names: Vec<String>,
    pub faces: Vec<FaceJob>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceJob {
    pub player: String,
    pub skin: String,
    /// Where their name is, if it was read.
    pub below: Option<Hit>,
}

/// What was found when carrying out a job.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub job: Job,
    pub names: Vec<NameTag>,
    pub lookalikes: Vec<Lookalike>,
    /// Skins recognized below names read earlier.
    pub worn: Vec<(Hit, WornSkin)>,
    pub middle: Option<WornSkin>,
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

    /// Returns `false` if it had been added already.
    pub fn add_skin(&mut self, player: &str, id: &str) -> bool {
        let c = self.correct(player);
        c.not_theirs.remove(id);
        c.skins.insert(id.into())
    }

    pub fn remove_skin(&mut self, player: &str, id: &str) {
        let c = self.correct(player);
        c.skins.remove(id);
        c.not_theirs.insert(id.into());
    }

    pub fn remove_screenshot(&mut self, player: &str, screenshot: &str) {
        self.correct(player).not_in.insert(screenshot.into());
    }

    /// Stores what was found.
    pub fn record(&mut self, r: Outcome) {
        let scan = self.screenshots.entry(r.job.screenshot).or_default();
        scan.searched.extend(r.job.names);
        scan.faces.extend(r.job.faces.into_iter().map(|f| f.skin));
        for fresh in r.names {
            if fresh.searched {
                scan.add_searched(fresh);
            } else {
                scan.names.push(fresh);
            }
        }
        for (place, skin) in r.worn {
            let better = |t: &&mut NameTag| {
                t.place == place && t.skin.as_ref().is_none_or(|s| s.similarity < skin.similarity)
            };
            if let Some(tag) = scan.names.iter_mut().find(better) {
                tag.skin = Some(skin);
            }
        }
        for fresh in r.lookalikes {
            // A player is in one place only: the closest one stays.
            match scan.lookalikes.iter_mut().find(|l| l.player == fresh.player) {
                None => scan.lookalikes.push(fresh),
                Some(old) if old.skin.similarity < fresh.skin.similarity => *old = fresh,
                Some(_) => {}
            }
        }
        scan.middle = r.middle.or(scan.middle.take());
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
            let mut skin = fresh.skin.clone();
            self.names.retain(|t| {
                let replaced = overlaps(t);
                if replaced && skin.is_none() {
                    skin = t.skin.clone();
                }
                !replaced
            });
            self.names.push(NameTag { skin, ..fresh });
        }
    }
}

/// Whether the face below the name can be made out.
pub fn face_is_visible(place: &Hit) -> bool {
    place.scale >= MIN_FACE_SCALE
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn tag(text: &str, x: f32, similarity: f32) -> NameTag {
        let place = Hit { similarity, x, y: 50.0, scale: 3.0, width: text.len() as f32 * 6.0 };
        NameTag { text: text.into(), certainty: Certainty::Alone, place, skin: None, searched: false }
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
    fn of_two_lookalikes_the_closest_stays() {
        let mut album = Album::default();
        for (skin, similarity) in [("a", 0.9), ("b", 0.99), ("c", 0.95)] {
            let worn = WornSkin { id: skin.into(), similarity };
            let fresh = Lookalike { player: "Anna".into(), skin: worn, place: tag("", 0.0, 1.0).place };
            let job = Job { screenshot: "one.png".into(), ..Job::default() };
            album.record(Outcome { job, lookalikes: vec![fresh], ..Outcome::default() });
        }
        let kept = &album.screenshots["one.png"].lookalikes;
        assert_eq!((kept.len(), kept[0].skin.id.as_str()), (1, "b"));
    }

    #[test]
    fn saves_and_reads_back_the_same() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(FILE);
        let mut album = Album::load(&file);
        album.record(read("one.png", vec![tag("Anna", 1.0, 0.9)]));
        assert!(album.add_skin("Anna", "pink") && !album.add_skin("Anna", "pink"));
        album.remove_skin("Anna", "pink");
        assert!(album.corrections["Anna"].skins.is_empty());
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
