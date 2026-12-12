//! The album: what was read in each screenshot and what the user corrected.
//!
//! No image is looked at here, and nothing is decided either: who is who comes from putting
//! everything together, in [`crate::registry`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::font::HEIGHT;
use crate::reader::{Certainty, Reading};

pub const FILE: &str = "names.json";
/// Where the versions that also looked at skins keep their album. It is never written: they go on
/// using it, and what the user corrected there is the starting point here.
const EARLIER_FILE: &str = "players.json";
/// Changes when screenshots are read better than before: they are all read again.
const READER: u32 = 2;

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
}

/// A name read in a screenshot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NameTag {
    pub text: String,
    pub certainty: Certainty,
    /// How well what is seen fits those letters, from 0 to 1.
    pub similarity: f32,
    /// Where the text is.
    pub area: Area,
}

/// A rectangle of a screenshot, in its pixels, from its top left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    pub fn overlaps(&self, other: &Area) -> bool {
        let apart = |from: f32, size: f32, other_from: f32, other_size: f32| {
            from + size <= other_from || other_from + other_size <= from
        };
        !apart(self.x, self.width, other.x, other.width) && !apart(self.y, self.height, other.y, other.height)
    }
}

impl From<Reading> for NameTag {
    fn from(r: Reading) -> NameTag {
        // A tenth of a pixel is more than enough, and it keeps the file short.
        let tenths = |v: f32| (v * 10.0).round() / 10.0;
        let (width, height) = (r.place.width * r.place.scale, HEIGHT as f32 * r.place.scale);
        let area = Area { x: tenths(r.place.x), y: tenths(r.place.y), width: tenths(width), height: tenths(height) };
        NameTag { text: r.text, certainty: r.certainty, similarity: r.place.similarity, area }
    }
}

/// What can be told from the file however its readings were kept.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Kept {
    reader: u32,
    screenshots: serde_json::Value,
    corrections: BTreeMap<String, Correction>,
}

impl Kept {
    fn read(file: &Path) -> Option<Kept> {
        serde_json::from_slice(&std::fs::read(file).ok()?).ok()
    }
}

impl Album {
    /// A file that is missing or broken gives an album with nothing read. What the user corrected
    /// is never dropped because the readings are kept in another way: only they are done again.
    pub fn load(file: &Path) -> Album {
        let (screenshots, mut corrections) = match Kept::read(file) {
            Some(kept) if kept.reader == READER => {
                (serde_json::from_value(kept.screenshots).unwrap_or_default(), kept.corrections)
            }
            Some(kept) => (BTreeMap::new(), kept.corrections),
            None => {
                let earlier = Kept::read(&file.with_file_name(EARLIER_FILE)).unwrap_or_default();
                (BTreeMap::new(), earlier.corrections)
            }
        };
        corrections.retain(|_, c| *c != Correction::default());
        Album { reader: READER, screenshots, corrections }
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

    /// Stores the names read in a screenshot.
    pub fn record(&mut self, screenshot: &str, names: Vec<NameTag>) {
        self.screenshots.insert(screenshot.into(), ScanRecord { names });
    }

    /// Whether that screenshot is yet to be read.
    pub fn is_unread(&self, screenshot: &str) -> bool {
        !self.screenshots.contains_key(screenshot)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::nametag::Hit;

    pub fn tag(text: &str, x: f32, similarity: f32) -> NameTag {
        let area = Area { x, y: 50.0, width: text.len() as f32 * 18.0, height: 24.0 };
        NameTag { text: text.into(), certainty: Certainty::Alone, similarity, area }
    }

    #[test]
    fn keeps_where_each_name_is_and_how_large() {
        let place = Hit { similarity: 0.9, x: 100.04, y: 50.0, scale: 2.5, width: 23.0 };
        let tag = NameTag::from(Reading { text: "Anna".into(), place, certainty: Certainty::Alone });
        assert_eq!(tag.area, Area { x: 100.0, y: 50.0, width: 57.5, height: 20.0 });
        assert_eq!((tag.text.as_str(), tag.similarity), ("Anna", 0.9));
    }

    #[test]
    fn saves_and_reads_back_the_same() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(FILE);
        let mut album = Album::load(&file);
        assert!(album.is_unread("one.png"));
        album.record("one.png", vec![tag("Anna", 1.0, 0.9)]);
        assert!(!album.is_unread("one.png"));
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

    #[test]
    fn what_was_corrected_in_the_earlier_album_is_the_starting_point() {
        let tmp = tempfile::tempdir().unwrap();
        // As the versions that also looked at skins wrote it.
        let earlier = r#"{"reader":1,"screenshots":{"one.png":{"names":[{"text":"Anna","certainty":"Alone",
            "place":{"similarity":0.9,"x":1.0,"y":2.0,"scale":3.0,"width":23.0},"skin":null}],"faces":["Anna"]}},
            "corrections":{"Shop":{"hidden":true,"skins":["a1"]},"Anna":{"not_in":["two.png"]},
            "Bruno":{"skins":["b2"],"not_theirs":["c3"]}}}"#;
        let file = tmp.path().join(EARLIER_FILE);
        std::fs::write(&file, earlier).unwrap();

        let album = Album::load(&tmp.path().join(FILE));
        assert!(album.is_unread("one.png"), "it is read again, the new way");
        let hidden: Vec<&String> = album.corrections.iter().filter(|(_, c)| c.hidden).map(|(name, _)| name).collect();
        assert_eq!(hidden, ["Shop"]);
        assert!(album.corrections["Anna"].not_in.contains("two.png"));
        assert!(!album.corrections.contains_key("Bruno"), "nothing about them applies here");

        album.save(&tmp.path().join(FILE)).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), earlier, "and it is left as it was");
        // From then on, only the album of its own counts.
        let mut album = Album::load(&tmp.path().join(FILE));
        album.set_hidden("Shop", false);
        album.save(&tmp.path().join(FILE)).unwrap();
        assert!(!Album::load(&tmp.path().join(FILE)).corrections.contains_key("Shop"));
    }
}
