//! Looks at the screenshots and notes down who is in them. Can be used from several threads.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use image::RgbaImage;

use crate::album::{FaceJob, Job, Lookalike, NameTag, Outcome, SKINS_FOLDER, WornSkin, face_is_visible};
use crate::face_search::{FaceHit, recoloring};
use crate::font::Font;
use crate::game_files::GameFiles;
use crate::head::{FaceView, look};
use crate::index::{SkinIndex, SkinMatch, open};
use crate::nametag::{Hit, Searcher};
use crate::picture::Picture;
use crate::reader::{self, Certainty, Reading};
use crate::skin::{Face, is_skin};

/// Least similarity to a skin the user said is that player's.
const KNOWN_SIMILARITY: f32 = 0.85;
/// To believe in any other skin: very similar, or quite similar and far ahead of the rest.
const SURE_SIMILARITY: f32 = 0.93;
const GOOD_SIMILARITY: f32 = 0.88;
const LEAD: f32 = 0.08;
/// In the dark (less bright than this, from 0 to 255) any black skin looks alike.
const MIN_BRIGHTNESS: f32 = 33.0;
/// If the game first saw that skin after the screenshot was taken, it is almost certainly not the
/// one.
const LATE_SIMILARITY: f32 = 0.97;
/// Least similarity worth noting down for a face without a name.
const NAMELESS_SIMILARITY: f32 = 0.78;
/// If the colours change less than this it is not a player but their icon in the player list or on
/// the map.
const UNLIT: f32 = 0.105;

const DIGEST_FILE: &str = "seen-skins.bin";

/// Everything needed to recognize players.
pub struct Analyzer {
    font: Option<Font>,
    index: SkinIndex,
    skins: PathBuf,
}

impl Analyzer {
    /// Reads what Minecraft has stored. The first time it can take a few minutes.
    pub fn prepare(game_files: &GameFiles, config_dir: &Path) -> Analyzer {
        Analyzer {
            font: Font::from_game(&game_files.jars),
            index: SkinIndex::load(&game_files.skins, &config_dir.join(DIGEST_FILE)),
            skins: config_dir.join(SKINS_FOLDER),
        }
    }

    /// Without the game's font names cannot be read.
    pub fn can_read(&self) -> bool {
        self.font.is_some()
    }

    /// Carries out a job with the screenshot in that file, taken at that time.
    pub fn look(&self, path: &Path, taken_at: SystemTime, job: Job) -> Outcome {
        let mut outcome = Outcome { job, ..Outcome::default() };
        if let Some(picture) = Picture::open(path) {
            self.fill(&mut outcome, &picture, taken_at);
        }
        outcome
    }

    fn fill(&self, outcome: &mut Outcome, picture: &Picture, taken_at: SystemTime) {
        let tag = |r: Reading, searched: bool| NameTag {
            // Without its box it is probably not a name: not worth looking below.
            skin: (r.certainty > Certainty::Unframed && face_is_visible(&r.place))
                .then(|| self.worn_below(picture, &r.place, taken_at))
                .flatten(),
            text: r.text,
            certainty: r.certainty,
            place: r.place,
            searched,
        };
        if outcome.job.read {
            if let Some(font) = &self.font {
                let readings = reader::read(&picture.brightness(), font);
                outcome.names.extend(readings.into_iter().map(|r| tag(r, false)));
            }
            let named = |w: &WornSkin| outcome.names.iter().any(|t| t.skin.as_ref().is_some_and(|s| s.id == w.id));
            outcome.middle = self.worn_in_the_middle(picture, taken_at).filter(|w| !named(w));
        }
        let (below, anywhere): (Vec<&FaceJob>, _) = outcome.job.faces.iter().partition(|f| f.below.is_some());
        for (f, place) in below.into_iter().filter_map(|f| Some((f, f.below?))) {
            outcome.worn.extend(self.wears(picture, &place, &f.skin).map(|w| (place, w)));
        }
        if outcome.job.names.is_empty() && anywhere.is_empty() {
            return;
        }
        let mut searcher = Searcher::new(picture);
        if let Some(font) = self.font.as_ref().filter(|_| !outcome.job.names.is_empty()) {
            let brightness = picture.brightness();
            for name in &outcome.job.names {
                let hits = searcher.above_heads(font, name);
                let readings = hits.into_iter().filter_map(|place| reader::judge(&brightness, font, name, place));
                outcome.names.extend(readings.map(|r| tag(r, true)));
            }
        }
        for f in anywhere {
            let Some(face) = self.face(&f.skin).filter(Face::has_detail) else { continue };
            let good = |a: &FaceHit| a.similarity >= NAMELESS_SIMILARITY && a.difference >= UNLIT;
            let Some(hit) = searcher.face(picture, &face).filter(good) else { continue };
            outcome.lookalikes.push(Lookalike {
                player: f.player.clone(),
                skin: WornSkin { id: f.skin.clone(), similarity: hit.similarity },
                place: Hit { similarity: hit.similarity, ..hit.place },
            });
        }
    }

    /// Whether whoever has that name above wears that skin.
    fn wears(&self, picture: &Picture, place: &Hit, id: &str) -> Option<WornSkin> {
        let mut only = SkinIndex::default();
        only.add(id.into(), self.face(id)?);
        let found = only.recognize(picture, place).filter(|c| c.similarity >= KNOWN_SIMILARITY)?;
        Some(WornSkin { id: id.into(), similarity: found.similarity })
    }

    /// The skin worn by whoever has that name above, out of all the ones the game has seen on this
    /// computer.
    fn worn_below(&self, picture: &Picture, place: &Hit, taken_at: SystemTime) -> Option<WornSkin> {
        self.trust(picture, place, self.index.recognize(picture, place)?, taken_at)
    }

    fn worn_in_the_middle(&self, picture: &Picture, taken_at: SystemTime) -> Option<WornSkin> {
        let (found, place) = self.index.recognize_middle(picture)?;
        let face = &self.index.skins[found.skin].face;
        let lit = recoloring(picture, face, &place, &found.pose) >= UNLIT;
        self.trust(picture, &place, found, taken_at).filter(|_| lit)
    }

    /// Keeps a skin only if there is hardly any doubt, and then copies it to the album.
    fn trust(&self, picture: &Picture, place: &Hit, c: SkinMatch, taken_at: SystemTime) -> Option<WornSkin> {
        let file = &self.index.skins[c.skin].file;
        let already_seen = self.index.seen_since(file).is_none_or(|t| t <= taken_at + Duration::from_secs(3600));
        let too_dark = look(picture, place, &c.pose, None).is_none_or(|v| brightness(&v) < MIN_BRIGHTNESS);
        if too_dark || !is_trustworthy(&c, already_seen) {
            return None;
        }
        Some(WornSkin { id: store_skin(file, &self.skins).ok()?, similarity: c.similarity })
    }

    fn face(&self, id: &str) -> Option<Face> {
        open(&self.skins.join(format!("{id}.png")))
    }
}

/// The brightness of the light parts of a face, leaving out the lightest: the crosshair in the
/// middle of the screen is white even at night.
fn brightness(face: &FaceView) -> f32 {
    let mut levels_sorted = face.map(|p| p.iter().sum::<f32>() / 3.0);
    levels_sorted.sort_by(f32::total_cmp);
    levels_sorted[levels_sorted.len() * 4 / 5]
}

/// Whether that skin is surely the one worn.
fn is_trustworthy(c: &SkinMatch, already_seen: bool) -> bool {
    let stands_out = c.similarity >= GOOD_SIMILARITY && c.similarity - c.runner_up >= LEAD;
    c.similarity >= LATE_SIMILARITY || already_seen && (c.similarity >= SURE_SIMILARITY || stands_out)
}

/// Copies a skin to the album folder and returns its id.
///
/// The id comes from the pixels: the same skin, added from another file or found by the game,
/// always has the same one.
pub fn store_skin(file: &Path, folder: &Path) -> Result<String, String> {
    let data = std::fs::read(file).map_err(|e| e.to_string())?;
    let image = image::load_from_memory(&data).map_err(|_| "it is not a PNG image")?.into_rgba8();
    if !is_skin(&image) {
        let (w, h) = image.dimensions();
        return Err(if (w, h) == (64, 64) || (w, h) == (64, 32) {
            "it has the size of a skin, but the face or the body is empty".into()
        } else {
            format!("it is {w}×{h}, and a Minecraft skin is 64×64")
        });
    }
    let id = content_id(&image);
    let destination = folder.join(format!("{id}.png"));
    if !destination.exists() {
        let mut png = std::io::Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
        craftshots_core::config::write_atomic(&destination, png.get_ref()).map_err(|e| e.to_string())?;
    }
    Ok(id)
}

/// 64-bit FNV-1a, twice with different starts.
fn content_id(image: &RgbaImage) -> String {
    let summary = |start: u64| {
        // Transparent pixels can hide any colour: they do not count.
        let pixels = image.pixels().flat_map(|p| if p[3] == 0 { [0; 4] } else { p.0 });
        pixels.fold(start, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
    };
    format!("{:016x}{:016x}", summary(0xcbf2_9ce4_8422_2325), summary(0x9e37_79b9_7f4a_7c15))
}

#[cfg(test)]
mod tests {
    use crate::skin::tests::made_up;
    use super::*;

    #[test]
    fn the_same_skin_from_two_files_is_one() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a.png"), tmp.path().join("b.png"));
        made_up(3).save(&a).unwrap();
        let mut other = made_up(3);
        other.put_pixel(60, 60, image::Rgba([200, 0, 0, 0])); // transparent: it looks the same
        other.save(&b).unwrap();
        let folder = tmp.path().join("skins");
        let id = store_skin(&a, &folder).unwrap();
        assert_eq!(store_skin(&b, &folder).unwrap(), id);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        assert_eq!(open(&folder.join(format!("{id}.png"))), Face::from_skin(&made_up(3)));
    }

    #[test]
    fn only_believes_in_skins_that_really_fit() {
        let pose = crate::head::poses()[0];
        let trustworthy = |similarity, runner_up, already_seen| {
            is_trustworthy(&SkinMatch { skin: 0, similarity, runner_up, pose }, already_seen)
        };
        assert!(trustworthy(0.95, 0.94, true), "very similar");
        assert!(trustworthy(0.896, 0.70, true), "quite similar, and far ahead");
        assert!(!trustworthy(0.90, 0.88, true), "others are almost as similar");
        assert!(!trustworthy(0.864, 0.60, true));
        assert!(!trustworthy(0.95, 0.60, false), "the game first saw it afterwards");
        assert!(trustworthy(0.99, 0.60, false));
    }

    #[test]
    fn the_crosshair_does_not_light_up_a_dark_face() {
        let mut face = std::array::from_fn(|i| [if i % 2 == 0 { 25.0 } else { 5.0 }; 3]);
        face[27..35].fill([255.0; 3]);
        assert!(brightness(&face) < MIN_BRIGHTNESS);
        assert!(brightness(&face.map(|p| p.map(|v| v * 2.0))) > MIN_BRIGHTNESS);
    }

    #[test]
    fn only_accepts_skin_files() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("x.png");
        std::fs::write(&file, "hello").unwrap();
        assert!(store_skin(&file, tmp.path()).unwrap_err().contains("PNG"));
        RgbaImage::new(200, 100).save(&file).unwrap();
        assert!(store_skin(&file, tmp.path()).unwrap_err().contains("200×100"));
        RgbaImage::new(64, 64).save(&file).unwrap();
        assert!(store_skin(&file, tmp.path()).unwrap_err().contains("empty"));
    }
}
