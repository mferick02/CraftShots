//! Searches for the face of a known skin in a screenshot where the name cannot be read: with the
//! interface hidden, in third person or behind a wall.
//!
//! Without the name there is no telling where to look, so it only finds faces almost from the front
//! and without a helmet.

use crate::head::{Pose, look, refine};
use crate::nametag::{Hit, Searcher};
use crate::picture::Picture;
use crate::skin::{Face, PIXELS, SIDE};

/// Similarity of the brightness above which it is worth looking closely.
const BRIGHTNESS_THRESHOLD: f32 = 0.70;
/// Places looked at closely for each skin.
const CANDIDATES: usize = 24;
/// Side of the face in the reduced picture: from this size to twice as much at each level.
const MIN_SIDE: f32 = 12.0;
const SIZES: usize = 6;
/// How much the face narrows when turning sideways and when looking up or down.
const YAWS: [f32; 3] = [0.0, 30.0, 48.0];
const PITCHES: [f32; 2] = [0.0, 32.0];
/// Font pixels the face would measure and its distance to the name.
const FONT_PIXELS_PER_FACE: f32 = 18.75;
const NAME_TO_FACE: f32 = 26.4;

/// A face similar to that of a skin. `place` is where their name would be.
#[derive(Clone, Copy, Debug)]
pub struct FaceHit {
    pub similarity: f32,
    pub place: Hit,
    pub pose: Pose,
    /// How much the colours differ from the skin, compared with its brightness. In the game the
    /// light always changes them; in the player list and on the map they are the same.
    pub difference: f32,
}

/// A box that resembles the face: its centre and its size.
struct Candidate {
    similarity: f32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Searcher {
    /// The place in the screenshot where that face fits best.
    pub fn face(&mut self, picture: &Picture, face: &Face) -> Option<FaceHit> {
        let mut candidates = Vec::new();
        // The full-size level would only add tiny faces, which cannot be told apart.
        for level in self.levels.iter_mut().skip(1) {
            let reduction = level.reduction;
            for t in 0..SIZES {
                let side = MIN_SIDE * 2f32.powf(t as f32 / SIZES as f32);
                for yaw in YAWS {
                    for pitch in PITCHES {
                        let w = (side * yaw.to_radians().cos()).round() as usize;
                        let h = (side * pitch.to_radians().cos()).round() as usize;
                        let template = draw(face, w, h);
                        level.correlate(template, (w, h), BRIGHTNESS_THRESHOLD, &mut self.template, |similarity, x, y| {
                            candidates.push(Candidate {
                                similarity,
                                x: (x as f32 + w as f32 / 2.0) * reduction,
                                y: (y as f32 + h as f32 / 2.0) * reduction,
                                width: w as f32 * reduction,
                                height: h as f32 * reduction,
                            });
                        });
                    }
                }
            }
        }
        deduplicate(candidates)
            .into_iter()
            .flat_map(|c| close_up(picture, face, &c))
            .max_by(|a, b| a.similarity.total_cmp(&b.similarity))
    }
}

/// Where the name would be for a face of that size centred there, as [`look`] expects it.
pub(crate) fn name_above((x, y): (f32, f32), side: f32) -> Hit {
    let scale = side / FONT_PIXELS_PER_FACE;
    Hit { similarity: 0.0, x, y: y - NAME_TO_FACE * scale, scale, width: 0.0 }
}

/// A face that looks straight at the camera.
pub(crate) const FACING: Pose = Pose { camera: 0.0, yaw: 0.0, pitch: 0.0, neck: 1.0, side: 0.0, size: 1.0, fov: 80.0 };

/// How much the colours of that place differ from the face, compared with its brightness.
pub(crate) fn recoloring(picture: &Picture, face: &Face, place: &Hit, pose: &Pose) -> f32 {
    let brightness = face.difference(&[[0.0; 3]; PIXELS]).max(1.0);
    look(picture, place, pose, Some(face)).map_or(1.0, |v| face.difference(&v) / brightness)
}

/// Compares the face in colour, refining the pose. The same box can be a large face turned far away
/// or a smaller one from the front: all of them are tried.
fn close_up(picture: &Picture, face: &Face, c: &Candidate) -> Option<FaceHit> {
    let mut best: Option<FaceHit> = None;
    for pitch in [0.0f32, 32.0, -32.0] {
        let side = (c.height / pitch.to_radians().cos()).max(c.width);
        let place = name_above((c.x, c.y), side);
        let yaw = (c.width / side).acos().to_degrees();
        for yaw in [yaw, -yaw] {
            let (similarity, pose) = refine(picture, &place, face, Pose { yaw, pitch, ..FACING });
            if best.is_none_or(|m| similarity > m.similarity) {
                let difference = recoloring(picture, face, &place, &pose);
                best = Some(FaceHit { similarity, place, pose, difference });
            }
        }
    }
    best
}

/// The brightness of the face at that size.
fn draw(face: &Face, w: usize, h: usize) -> Vec<f32> {
    const FINE: usize = 3;
    let point = |i: usize, n: usize| (i * SIDE / (n * FINE)).min(SIDE - 1);
    let mut data = vec![0.0; w * h];
    for y in 0..h * FINE {
        for x in 0..w * FINE {
            let [r, g, b] = face.colors[point(y, h) * SIDE + point(x, w)];
            data[(y / FINE) * w + x / FINE] += r.max(g).max(b) as f32;
        }
    }
    data
}

/// Keeps the best of each place, and only the best places.
fn deduplicate(mut all_hits: Vec<Candidate>) -> Vec<Candidate> {
    all_hits.sort_by(|a, b| b.similarity.total_cmp(&a.similarity));
    let mut kept: Vec<Candidate> = Vec::new();
    for c in all_hits {
        if kept.iter().all(|b| (c.x - b.x).abs().max((c.y - b.y).abs()) > b.height * 0.4) {
            kept.push(c);
            if kept.len() == CANDIDATES {
                break;
            }
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use crate::head::tests::paint;
    use crate::skin::tests::made_up;
    use super::*;

    #[test]
    fn finds_a_face_without_a_name() {
        let face = Face::from_skin(&made_up(11)).unwrap();
        let mut picture = Picture::new(image::RgbImage::from_fn(1280, 720, |x, y| {
            image::Rgb([(x % 97) as u8, (y % 61) as u8 * 2, ((x + y) % 43) as u8 * 3])
        }));
        let place = Hit { similarity: 0.0, x: 700.0, y: 250.0, scale: 4.0, width: 0.0 };
        let pose =
            Pose { camera: 0.0, yaw: 20.0, pitch: 5.0, neck: 1.0, side: 0.0, size: 1.0, fov: 78.0 };
        paint(&mut picture, &place, &face, &pose);
        let mut searcher = Searcher::new(&picture);
        let view = searcher.face(&picture, &face).unwrap();
        assert!(view.similarity > 0.9, "{view:?}");
        assert!((view.place.x - 700.0).abs() < 25.0 && (view.place.y - 250.0).abs() < 25.0, "{view:?}");
        let other = Face::from_skin(&made_up(12)).unwrap();
        assert!(searcher.face(&picture, &other).is_none_or(|v| v.similarity < 0.6));
    }
}
