//! Works out which face the head below a name has.
//!
//! The name tells where the head is and how far away. What is missing is which way it looks: poses
//! are tried, the colours each point of the face would have in that pose are read, and they are
//! compared with those of the skin.
//!
//! Only the face is used. The rest of the head is usually plain hair, similar to that of thousands
//! of skins, and what a helmet leaves visible is so little that it fits any of them.

use crate::nametag::Hit;
use crate::picture::Picture;
use crate::skin::{Face, PIXELS, SIDE};

/// Blocks per font pixel and per skin pixel, at the size at which the game draws players.
const BLOCKS_PER_FONT_PIXEL: f32 = 0.025;
const BLOCKS_PER_SKIN_PIXEL: f32 = 0.9375 / 16.0;
/// From the name to the neck, in blocks.
const NAME_TO_NECK: f32 = 2.3 - 24.0 * BLOCKS_PER_SKIN_PIXEL;
/// Below this, the face is turned too far to be recognized.
const FACE_VISIBLE: f32 = 0.35;
/// How far the outer layer sticks out, in skin pixels.
const OUTER_LAYER: f32 = 0.5;

/// The colours read in the picture for each point of the face.
pub type FaceView = [[f32; 3]; PIXELS];

/// How the head is placed relative to the camera. Angles in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// How far down the camera looks.
    pub camera: f32,
    /// Turn of the head: 0 when it looks at the camera, 90 towards the right of the picture.
    pub yaw: f32,
    /// How far down the head looks.
    pub pitch: f32,
    /// Distance from the name to the neck, relative to the usual one (it changes when crouching or
    /// sitting).
    pub neck: f32,
    /// Correction of the position, in skin pixels, and of the size.
    pub side: f32,
    pub size: f32,
    /// The game's field of view: the default is 70 and many people play with 90.
    pub fov: f32,
}

type V3 = [f32; 3];

fn combine(parts: [(f32, V3); 3]) -> V3 {
    std::array::from_fn(|i| parts.iter().map(|(k, v)| k * v[i]).sum())
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The head placed in the scene, seen from the camera.
struct Scene {
    neck: V3,
    /// Axes of the head: the viewer's right, up and front, per skin pixel.
    axes: [V3; 3],
    focal: f32,
    center: (f32, f32),
}

impl Scene {
    fn new(picture: &Picture, name: &Hit, p: &Pose) -> Scene {
        let focal = picture.height as f32 / 2.0 / (p.fov.to_radians() / 2.0).tan();
        let center = (picture.width as f32 / 2.0, picture.height as f32 / 2.0);
        let depth = focal * BLOCKS_PER_FONT_PIXEL / name.scale;
        let anchor = [
            (name.x + name.width * name.scale / 2.0 - center.0) * depth / focal,
            (name.y - center.1) * depth / focal,
            depth,
        ];
        let (cam_sin, cam_cos) = p.camera.to_radians().sin_cos();
        let (up, ahead, right) = ([0.0, -cam_cos, -cam_sin], [0.0, -cam_sin, cam_cos], [1.0, 0.0, 0.0]);
        let (yaw_sin, yaw_cos) = p.yaw.to_radians().sin_cos();
        let (pitch_sin, pitch_cos) = p.pitch.to_radians().sin_cos();
        let gaze = combine([(-yaw_cos, ahead), (yaw_sin, right), (0.0, up)]);
        let side = combine([(yaw_cos, right), (yaw_sin, ahead), (0.0, up)]);
        let k = BLOCKS_PER_SKIN_PIXEL * p.size;
        let axes = [
            side.map(|v| v * k),
            combine([(pitch_sin * k, gaze), (pitch_cos * k, up), (0.0, side)]),
            combine([(pitch_cos * k, gaze), (-pitch_sin * k, up), (0.0, side)]),
        ];
        let neck = combine([(1.0, anchor), (-NAME_TO_NECK * p.neck, up), (p.side * BLOCKS_PER_SKIN_PIXEL, right)]);
        Scene { neck, axes, focal, center }
    }

    /// Position in the scene of a point of the head: right, up from the neck and towards the front.
    fn point(&self, p: V3) -> V3 {
        let q = combine([(p[0], self.axes[0]), (p[1], self.axes[1]), (p[2], self.axes[2])]);
        std::array::from_fn(|i| self.neck[i] + q[i])
    }

    fn project(&self, p: V3) -> Option<(f32, f32)> {
        let q = self.point(p);
        (q[2] > 0.05).then(|| (self.center.0 + q[0] * self.focal / q[2], self.center.1 + q[1] * self.focal / q[2]))
    }

    /// How visible the face is: 1 from the front, 0 from the side.
    fn face_visibility(&self) -> f32 {
        let (center, normal) = (self.point([0.0, 4.0, 4.0]), self.axes[2]);
        -dot(normal, center) / (dot(normal, normal) * dot(center, center)).sqrt()
    }
}

/// Reads in the picture the colours of the face in that pose. `None` if it is not visible or falls
/// outside the picture.
pub fn look(picture: &Picture, name: &Hit, pose: &Pose, face: Option<&Face>) -> Option<FaceView> {
    let scene = Scene::new(picture, name, pose);
    if scene.face_visibility() < FACE_VISIBLE {
        return None;
    }
    let mut view = [[0.0; 3]; PIXELS];
    for (i, color) in view.iter_mut().enumerate() {
        let layer = face.map_or(OUTER_LAYER / 2.0, |c| (c.outer >> i & 1) as f32 * OUTER_LAYER);
        let k = 1.0 + layer / 4.0;
        let (u, v) = ((i % SIDE) as f32 - 3.5, 3.5 - (i / SIDE) as f32);
        let (x, y) = scene.project([u * k, v * k + 4.0, 4.0 * k])?;
        *color = picture.color(x, y)?;
    }
    Some(view)
}

/// Similarity between two faces, from 0 to 1.
///
/// Light changes the brightness, so the pattern is compared and not the brightness. Half of the
/// score removes the mean brightness (the hue counts) and the other half the mean of each channel
/// (only the pattern counts, even under coloured light).
pub fn similarity(a: &FaceView, b: &FaceView) -> f32 {
    let (mut sa, mut sb) = ([0.0f32; 3], [0.0f32; 3]);
    let (mut saa, mut sbb, mut sab) = ([0.0f32; 3], [0.0f32; 3], [0.0f32; 3]);
    for (p, q) in a.iter().zip(b) {
        for c in 0..3 {
            sa[c] += p[c];
            sb[c] += q[c];
            saa[c] += p[c] * p[c];
            sbb[c] += q[c] * q[c];
            sab[c] += p[c] * q[c];
        }
    }
    let n = PIXELS as f32;
    let sum = |v: [f32; 3]| v.iter().sum::<f32>();
    let square = |xy: f32, xx: f32, yy: f32| if xy > 0.0 && xx > 1.0 && yy > 1.0 { xy * xy / (xx * yy) } else { 0.0 };
    let color = square(
        sum(sab) - sum(sa) * sum(sb) / (3.0 * n),
        sum(saa) - sum(sa).powi(2) / (3.0 * n),
        sum(sbb) - sum(sb).powi(2) / (3.0 * n),
    );
    let per_channel = |xy: [f32; 3], x: [f32; 3], y: [f32; 3]| (0..3).map(|c| xy[c] - x[c] * y[c] / n).sum::<f32>();
    let (da, db) = (per_channel(saa, sa, sa), per_channel(sbb, sb, sb));
    // A face without contrast (too dark or too far) says nothing.
    if da < n * 12.0 {
        return 0.0;
    }
    (color + square(per_channel(sab, sa, sb), da, db)) / 2.0
}

/// Starting poses in which the face is visible.
pub fn poses() -> Vec<Pose> {
    let mut list = Vec::new();
    for camera in [-30.0, 0.0, 30.0] {
        for pitch in [-45.0, -30.0, -15.0, 0.0, 15.0, 30.0, 45.0] {
            for g in -7..=7 {
                for (neck, fov) in [(0.95, 75.0), (1.03, 75.0), (1.11, 75.0), (0.95, 92.0), (1.03, 92.0)] {
                    let yaw = g as f32 * 10.0;
                    list.push(Pose { camera, yaw, pitch, neck, side: 0.0, size: 1.0, fov });
                }
            }
        }
    }
    list
}

/// Refines a pose until the skin fits as well as possible.
pub fn refine(picture: &Picture, name: &Hit, face: &Face, from: Pose) -> (f32, Pose) {
    let theirs = face.view();
    let measure = |p: &Pose| look(picture, name, p, Some(face)).map_or(0.0, |v| similarity(&v, &theirs));
    let (mut best, mut pose) = (measure(&from), from);
    let mut step = 1.0;
    while step > 0.12 {
        let before = best;
        for axis in 0..7 {
            for sign in [1.0, -1.0] {
                let mut p = pose;
                let d = sign * step;
                match axis {
                    0 => p.yaw += d * 8.0,
                    1 => p.pitch += d * 8.0,
                    2 => p.camera += d * 8.0,
                    3 => p.neck += d * 0.06,
                    4 => p.side += d * 0.6,
                    5 => p.size += d * 0.04,
                    _ => p.fov += d * 8.0,
                }
                if !(0.85..=1.2).contains(&p.neck)
                    || !(0.93..=1.07).contains(&p.size)
                    || !(65.0..=110.0).contains(&p.fov)
                    || p.side.abs() > 1.5
                    || p.camera.abs() > 75.0
                    || p.pitch.abs() > 75.0
                {
                    continue;
                }
                let v = measure(&p);
                if v > best {
                    (best, pose) = (v, p);
                }
            }
        }
        if best - before < 0.002 {
            step *= 0.5;
        }
    }
    (best, pose)
}

#[cfg(test)]
pub mod tests {
    use crate::skin::tests::made_up;
    use super::*;

    /// Paints a head below where the name would be, seen in that pose.
    pub fn paint(picture: &mut Picture, name: &Hit, face: &Face, pose: &Pose) {
        let scene = Scene::new(picture, name, pose);
        for i in 0..SIDE * SIDE * 400 {
            // Many dots per pixel of the face, so as to leave no gaps.
            let (u, v) = ((i % 160) as f32 / 20.0, (i / 160) as f32 / 20.0);
            let color = face.colors[v as usize * SIDE + u as usize];
            let (x, y) = scene.project([u - 4.0, 8.0 - v, 4.0]).unwrap();
            let k = (y.round() as usize * picture.width + x.round() as usize) * 3;
            for c in 0..3 {
                picture.rgb[k + c] = (color[c] as f32 * 0.6) as u8;
            }
        }
    }

    #[test]
    fn finds_the_pose_of_a_head() {
        let face = Face::from_skin(&made_up(7)).unwrap();
        let mut picture = Picture::new(image::RgbImage::from_pixel(1280, 720, image::Rgb([90; 3])));
        let name = Hit { similarity: 1.0, x: 560.0, y: 200.0, scale: 5.0, width: 36.0 };
        let real = Pose { camera: 8.0, yaw: 24.0, pitch: 12.0, neck: 1.0, side: 0.0, size: 1.0, fov: 78.0 };
        paint(&mut picture, &name, &face, &real);
        let (similarity, _) = poses()
            .into_iter()
            .map(|p| refine(&picture, &name, &face, p))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        assert!(similarity > 0.95, "{similarity}");
        let other = Face::from_skin(&made_up(8)).unwrap();
        assert!(refine(&picture, &name, &other, real).0 < 0.5);
    }
}
