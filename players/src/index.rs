//! Every skin Minecraft has seen on this computer, ready to compare.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::face_search::{FACING, name_above};
use crate::game_files::{files_in, folders_in};
use crate::head::{FaceView, Pose, look, poses, refine};
use crate::nametag::Hit;
use crate::picture::Picture;
use crate::skin::{Face, PIXELS, SIDE};

/// Points per side in the first, coarser comparison.
const COARSE: usize = 4;
const DIMS: usize = 2 * COARSE * COARSE * 3;
/// Skins that make it to the fine comparison.
const FINALISTS: usize = 200;
/// And those that are refined twice.
const REFINED_TWICE: usize = 20;
/// Two faces with a mean colour difference below this look practically the same.
pub const NEARLY_EQUAL: f32 = 12.0;

/// A face and the file it came from.
pub struct KnownSkin {
    pub file: PathBuf,
    pub face: Face,
}

#[derive(Default)]
pub struct SkinIndex {
    /// Folders they came from.
    folders: Vec<PathBuf>,
    pub skins: Vec<KnownSkin>,
    /// The face of each skin, reduced and ready to compare.
    coarse: Vec<[f32; DIMS]>,
}

/// The skin that fits a head best.
#[derive(Clone, Copy, Debug)]
pub struct SkinMatch {
    pub skin: usize,
    pub similarity: f32,
    /// Similarity of the best skin that looks different: if it is almost the same, the answer is
    /// not certain.
    pub runner_up: f32,
    pub pose: Pose,
}

impl SkinIndex {
    /// Reads the skins the game stores. Notes down in `digest` the faces already read, so as not to
    /// repeat it.
    pub fn load(folders: &[PathBuf], digest: &Path) -> SkinIndex {
        let mut known_faces = read_digest(digest);
        let mut seen = HashSet::new();
        let files: Vec<PathBuf> = folders
            .iter()
            .flat_map(|c| folders_in(c))
            .flat_map(|d| files_in(&d).collect::<Vec<_>>())
            .filter(|a| seen.insert(name(a)))
            .collect();

        let unread: Vec<&PathBuf> = files.iter().filter(|a| !known_faces.contains_key(&name(a))).collect();
        if !unread.is_empty() {
            let per_thread = unread.len().div_ceil(4);
            let parts: Vec<Vec<(String, Option<Face>)>> = std::thread::scope(|s| {
                let workers: Vec<_> = unread
                    .chunks(per_thread)
                    .map(|part| s.spawn(move || part.iter().map(|a| (name(a), open(a))).collect()))
                    .collect();
                workers.into_iter().filter_map(|t| t.join().ok()).collect()
            });
            known_faces.extend(parts.into_iter().flatten());
            // If it cannot be saved, they are read again next time.
            let _ = write_digest(digest, &known_faces);
        }

        let mut index = SkinIndex { folders: folders.to_vec(), ..SkinIndex::default() };
        for file in files {
            let face = known_faces.remove(&name(&file)).flatten();
            if let Some(face) = face.filter(Face::has_detail) {
                index.add(file, face);
            }
        }
        index
    }

    pub fn add(&mut self, file: PathBuf, face: Face) {
        self.coarse.push(reduce(&face.view()));
        self.skins.push(KnownSkin { file, face });
    }

    /// When the game first saw that skin, in any of its folders.
    pub fn seen_since(&self, file: &Path) -> Option<SystemTime> {
        let name = file.file_name()?;
        let group = file.parent()?.file_name()?;
        let copies = self.folders.iter().map(|c| c.join(group).join(name));
        copies.filter_map(|c| c.metadata().ok()?.modified().ok()).min()
    }

    /// The skin worn by the head below that name.
    pub fn recognize(&self, picture: &Picture, place: &Hit) -> Option<SkinMatch> {
        let poses = poses();
        let mut best_poses = vec![(0.0f32, 0usize); self.skins.len()];
        for (n, pose) in poses.iter().enumerate() {
            let Some(view) = look(picture, place, pose, None) else { continue };
            let view = reduce(&view);
            for (best, skin) in best_poses.iter_mut().zip(&self.coarse) {
                let v = product(&view, skin);
                if v > best.0 {
                    *best = (v, n);
                }
            }
        }
        let mut order: Vec<usize> = (0..best_poses.len()).filter(|i| best_poses[*i].0 > 0.0).collect();
        order.sort_unstable_by(|a, b| best_poses[*b].0.total_cmp(&best_poses[*a].0));
        let mut finalists: Vec<(usize, f32, Pose)> = order
            .into_iter()
            .take(FINALISTS)
            .map(|i| {
                let (v, p) = refine(picture, place, &self.skins[i].face, poses[best_poses[i].1]);
                (i, v, p)
            })
            .collect();
        // The best ones are refined again: the first time they may have stopped at an almost good
        // pose.
        for _ in 0..2 {
            finalists.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (i, v, p) in finalists.iter_mut().take(REFINED_TWICE) {
                (*v, *p) = refine(picture, place, &self.skins[*i].face, *p);
            }
        }
        finalists.sort_by(|a, b| b.1.total_cmp(&a.1));
        self.winner(&finalists)
    }

    /// The first of some skins already sorted.
    fn winner(&self, finalists: &[(usize, f32, Pose)]) -> Option<SkinMatch> {
        let &(skin, similarity, pose) = finalists.first()?;
        let picked = self.skins[skin].face.view();
        let other = |i: usize| self.skins[i].face.difference(&picked) > NEARLY_EQUAL;
        let runner_up = finalists.iter().find(|(i, ..)| other(*i)).map_or(0.0, |f| f.1);
        Some(SkinMatch { skin, similarity, runner_up, pose })
    }

    /// The skin of a face that looks straight at the camera right in the middle of the picture, and
    /// where its name would be. That is how whoever plays looks in the third person view: the
    /// camera always points at their eyes.
    pub fn recognize_middle(&self, picture: &Picture) -> Option<(SkinMatch, Hit)> {
        /// Side of the face compared with the height of the picture. The usual one depends on the
        /// field of view, and with a wall behind the camera it comes closer.
        const SIDES: (f32, f32) = (0.035, 0.22);
        /// How far above the middle its centre is, in skin pixels.
        const RISES: [f32; 4] = [0.0, 0.5, 1.0, 1.5];
        const MAX_TURN: f32 = 12.0;
        let (width, height) = (picture.width as f32, picture.height as f32);
        let mut best_places = vec![(0.0f32, 0.0f32, 0.0f32); self.skins.len()];
        let mut side = height * SIDES.0;
        while side < height * SIDES.1 {
            for rise in RISES {
                let y = height / 2.0 - rise * side / SIDE as f32;
                let Some(view) = look(picture, &name_above((width / 2.0, y), side), &FACING, None) else { continue };
                let view = reduce(&view);
                for (best, skin) in best_places.iter_mut().zip(&self.coarse) {
                    let v = product(&view, skin);
                    if v > best.0 {
                        *best = (v, y, side);
                    }
                }
            }
            side *= 1.05;
        }
        let mut order: Vec<usize> = (0..best_places.len()).filter(|i| best_places[*i].0 > 0.5).collect();
        order.sort_unstable_by(|a, b| best_places[*b].0.total_cmp(&best_places[*a].0));
        let place = |i: usize| name_above((width / 2.0, best_places[i].1), best_places[i].2);
        let refined = order.into_iter().take(REFINED_TWICE * 2).map(|i| {
            let (v, p) = refine(picture, &place(i), &self.skins[i].face, FACING);
            (i, v, p)
        });
        let mut finalists: Vec<(usize, f32, Pose)> = refined.filter(|(.., p)| p.yaw.abs() <= MAX_TURN).collect();
        finalists.sort_by(|a, b| b.1.total_cmp(&a.1));
        let winner = self.winner(&finalists)?;
        Some((winner, place(winner.skin)))
    }
}

fn product(a: &[f32; DIMS], b: &[f32; DIMS]) -> f32 {
    // In blocks of eight so that the compiler uses vector instructions.
    let mut sums = [0.0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            sums[i] += x[i] * y[i];
        }
    }
    sums.iter().sum()
}

/// Reduces the face and leaves it ready to compare with a simple product: the first half without
/// the mean brightness and the second without the mean of each channel (the same as
/// `head::similarity`).
fn reduce(face: &FaceView) -> [f32; DIMS] {
    let mut colors = [[0.0f32; 3]; COARSE * COARSE];
    let mut means = [0.0f32; 3];
    for (i, color) in face.iter().enumerate() {
        let j = (i / SIDE / 2) * COARSE + (i % SIDE) / 2;
        for c in 0..3 {
            colors[j][c] += color[c] / 4.0;
            means[c] += color[c] / PIXELS as f32;
        }
    }
    let mean = means.iter().sum::<f32>() / 3.0;
    let mut v = [0.0; DIMS];
    for (i, color) in colors.iter().enumerate() {
        for c in 0..3 {
            v[i * 3 + c] = color[c] - mean;
            v[DIMS / 2 + i * 3 + c] = color[c] - means[c];
        }
    }
    for part in v.chunks_exact_mut(DIMS / 2) {
        let norm = part.iter().map(|x| x * x).sum::<f32>().sqrt();
        // Almost plain: there is nothing to compare.
        let k = if norm > 1.0 { std::f32::consts::FRAC_1_SQRT_2 / norm } else { 0.0 };
        part.iter_mut().for_each(|x| *x *= k);
    }
    v
}

fn name(file: &Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Reads the face of a skin file. `None` if it is not one.
pub fn open(file: &Path) -> Option<Face> {
    let data = std::fs::read(file).ok()?;
    Face::from_skin(&image::load_from_memory(&data).ok()?.into_rgba8())
}

// ───────────────────────── digest on disk ─────────────────────────

const MAGIC: &[u8; 8] = b"CSkins02";
const RECORD_SIZE: usize = PIXELS * 3 + 8;

/// For each file: length of the name, whether it is a skin, the name and, if it is, the colours and
/// the layer.
fn read_digest(file: &Path) -> HashMap<String, Option<Face>> {
    let mut known_faces = HashMap::new();
    let data = std::fs::read(file).unwrap_or_default();
    let mut rest = data.strip_prefix(MAGIC).unwrap_or_default();
    while let [length, is_skin, r @ ..] = rest {
        let length = *length as usize;
        let size = if *is_skin == 1 { RECORD_SIZE } else { 0 };
        let Some((current_entry, rest_of_it)) = r.split_at_checked(length + size) else { break };
        let (name, data) = current_entry.split_at(length);
        let face = data.split_at_checked(PIXELS * 3).map(|(colors, layer)| Face {
            colors: std::array::from_fn(|i| std::array::from_fn(|c| colors[i * 3 + c])),
            outer: u64::from_le_bytes(std::array::from_fn(|i| layer[i])),
        });
        known_faces.insert(String::from_utf8_lossy(name).into_owned(), face);
        rest = rest_of_it;
    }
    known_faces
}

fn write_digest(file: &Path, known_faces: &HashMap<String, Option<Face>>) -> std::io::Result<()> {
    let mut data = MAGIC.to_vec();
    for (name, face) in known_faces.iter().filter(|(n, _)| n.len() < 256) {
        data.extend([name.len() as u8, face.is_some() as u8]);
        data.extend(name.as_bytes());
        if let Some(c) = face {
            data.extend(c.colors.as_flattened());
            data.extend(c.outer.to_le_bytes());
        }
    }
    craftshots_core::config::write_atomic(file, &data)
}

#[cfg(test)]
mod tests {
    use crate::head::tests::paint;
    use crate::skin::tests::made_up;
    use super::*;

    #[test]
    fn picks_the_right_skin_among_many() {
        let mut index = SkinIndex::default();
        for n in 1..60 {
            index.add(PathBuf::from(format!("{n}")), Face::from_skin(&made_up(n)).unwrap());
        }
        let mut picture = Picture::new(image::RgbImage::from_pixel(1280, 720, image::Rgb([90; 3])));
        let name = Hit { similarity: 1.0, x: 560.0, y: 200.0, scale: 5.0, width: 36.0 };
        let pose = Pose { camera: 5.0, yaw: -33.0, pitch: 8.0, neck: 1.03, side: 0.0, size: 1.0, fov: 78.0 };
        paint(&mut picture, &name, &index.skins[40].face, &pose);
        let r = index.recognize(&picture, &name).unwrap();
        assert_eq!(r.skin, 40);
        assert!(r.similarity > 0.9 && r.runner_up < 0.6, "{r:?}");
    }

    #[test]
    fn the_digest_reads_back_as_written() {
        let folder = tempfile::tempdir().unwrap();
        let skins = folder.path().join("skins/ab");
        std::fs::create_dir_all(&skins).unwrap();
        made_up(5).save_with_format(skins.join("one"), image::ImageFormat::Png).unwrap();
        std::fs::write(skins.join("broken"), b"nothing").unwrap();
        let (root, digest) = ([folder.path().join("skins")], folder.path().join("digest.bin"));
        let first = SkinIndex::load(&root, &digest);
        assert_eq!(read_digest(&digest).len(), 2);
        let second = SkinIndex::load(&root, &digest);
        assert_eq!((first.skins.len(), second.skins.len()), (1, 1));
        assert_eq!(first.skins[0].face, second.skins[0].face);
    }
}
