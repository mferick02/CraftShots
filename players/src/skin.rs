//! Skins: Minecraft's files with the clothes and the face of a player.

use image::RgbaImage;

use crate::head::FaceView;

/// Pixels per side of the face.
pub const SIDE: usize = 8;
pub const PIXELS: usize = SIDE * SIDE;
/// Where the face is in the file; the outer layer (hair, hat) is 32 pixels to the right.
const FACE_ORIGIN: u32 = 8;
const LAYER: u32 = 32;
/// Real faces are above 0.4; a blindfold from side to side stays at 0.
const MIN_PATTERN: f32 = 0.15;

/// The face of a skin, with the outer layer already on.
#[derive(Clone, PartialEq, Debug)]
pub struct Face {
    pub colors: [[u8; 3]; PIXELS],
    /// Pixels that belong to the outer layer, which sticks out a little.
    pub outer: u64,
}

impl Face {
    /// `None` if the image is not a skin (a cape, for example).
    pub fn from_skin(skin: &RgbaImage) -> Option<Face> {
        if !is_skin(skin) {
            return None;
        }
        let mut face = Face { colors: [[0; 3]; PIXELS], outer: 0 };
        for i in 0..PIXELS {
            let (x, y) = (FACE_ORIGIN + (i % SIDE) as u32, FACE_ORIGIN + (i / SIDE) as u32);
            let (inside, outside) = (skin.get_pixel(x, y).0, skin.get_pixel(x + LAYER, y).0);
            let covered = outside[3] > 127;
            let [r, g, b, _] = if covered { outside } else { inside };
            face.colors[i] = [r, g, b];
            face.outer |= (covered as u64) << i;
        }
        Some(face)
    }

    /// The colours, ready to compare with the ones read in a picture.
    pub fn view(&self) -> FaceView {
        self.colors.map(|c| c.map(f32::from))
    }

    /// Whether it has enough of a pattern to be recognized: a face that is plain, two-coloured or
    /// made of stripes fits any wall.
    pub fn has_detail(&self) -> bool {
        let shades: std::collections::HashSet<[u8; 3]> =
            self.colors.iter().map(|c| c.map(|v| v / 16)).collect();
        shades.len() >= 6 && self.pattern() >= MIN_PATTERN
    }

    /// Which part of the pattern is not just stripes, from side to side or from top to bottom: from
    /// 0 (all stripes) to 1.
    fn pattern(&self) -> f32 {
        let view = self.view();
        // How much the colours vary from the mean of their group.
        let variation = |group: &dyn Fn(usize) -> usize| {
            let mut means = [([0.0f32; 3], 0.0f32); SIDE];
            for (i, color) in view.iter().enumerate() {
                let (sum, amount) = &mut means[group(i)];
                (0..3).for_each(|c| sum[c] += color[c]);
                *amount += 1.0;
            }
            let distance = |(i, color): (usize, &[f32; 3])| {
                let (sum, amount) = means[group(i)];
                (0..3).map(|c| (color[c] - sum[c] / amount).powi(2)).sum::<f32>()
            };
            view.iter().enumerate().map(distance).sum::<f32>()
        };
        let total = variation(&|_| 0).max(1.0);
        variation(&|i| i / SIDE).min(variation(&|i| i % SIDE)) / total
    }

    /// Mean colour difference to another face, from 0 to 255.
    pub fn difference(&self, other: &FaceView) -> f32 {
        let pairs = self.colors.as_flattened().iter().zip(other.as_flattened());
        pairs.map(|(a, b)| (*a as f32 - b).abs()).sum::<f32>() / (PIXELS * 3) as f32
    }
}

/// Tells skins from capes, which Minecraft keeps in the same folder.
pub fn is_skin(image: &RgbaImage) -> bool {
    let (w, h) = image.dimensions();
    if w != 64 || (h != 64 && h != 32) {
        return false;
    }
    // Face and chest: in a skin they are opaque; in a cape the chest is empty.
    let opaque = |x0: u32, y0: u32, x1: u32, y1: u32| {
        (y0..y1).all(|y| (x0..x1).all(|x| image.get_pixel(x, y)[3] > 127))
    };
    opaque(8, 8, 16, 16) && opaque(20, 20, 28, 32)
}

#[cfg(test)]
pub mod tests {
    use image::Rgba;
    use super::*;

    /// A made-up skin: each pixel has a random colour that depends on `seed`.
    pub fn made_up(seed: u32) -> RgbaImage {
        let mut random = seed.wrapping_mul(2_654_435_761) | 1;
        RgbaImage::from_fn(64, 64, |x, _| {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            let [a, b, c, _] = random.to_le_bytes();
            // Without the outer layer, so that the head is seen as is.
            Rgba([a, b, c, if x >= 32 { 0 } else { 255 }])
        })
    }

    #[test]
    fn a_cape_is_not_a_skin() {
        assert!(Face::from_skin(&made_up(1)).is_some());
        let mut cape = RgbaImage::new(64, 32);
        for (x, y) in (0..22).flat_map(|x| (0..17).map(move |y| (x, y))) {
            cape.put_pixel(x, y, Rgba([9, 9, 9, 255]));
        }
        assert!(Face::from_skin(&cape).is_none());
        assert!(Face::from_skin(&RgbaImage::new(128, 128)).is_none());
    }

    #[test]
    fn a_striped_face_is_useless_for_recognition() {
        assert!(Face::from_skin(&made_up(3)).unwrap().has_detail());
        let drawn = |x: u32, n: u32| if x < 32 { Rgba([(n % 16 * 16) as u8, 9, 9, 255]) } else { Rgba([0; 4]) };
        let stripes = RgbaImage::from_fn(64, 64, |x, y| drawn(x, y));
        assert!(!Face::from_skin(&stripes).unwrap().has_detail(), "from side to side");
        let columns = RgbaImage::from_fn(64, 64, |x, _| drawn(x, x));
        assert!(!Face::from_skin(&columns).unwrap().has_detail(), "from top to bottom");
    }

    #[test]
    fn the_outer_layer_covers_the_face() {
        let mut skin = made_up(2);
        skin.put_pixel(40, 8, Rgba([1, 2, 3, 255]));
        let face = Face::from_skin(&skin).unwrap();
        assert_eq!(face.colors[0], [1, 2, 3]);
        assert_eq!(face.outer, 1);
    }
}
