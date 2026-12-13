//! Tells the name floating above a player from the other texts on the screen.
//!
//! The game draws those names facing the camera, with the font of everything else. What sets them
//! apart is where they are and what is around them: no shadow, no other lines of text, and nothing
//! written right beside them.

use crate::font::{Bitmap, Font, HEIGHT};
use crate::picture::Plane;

/// Font pixels from one line to the next in the game's texts.
const LINE_PITCH: isize = 9;
/// Below this contrast nothing can be made out.
const MIN_CONTRAST: f32 = 4.0;

/// How far from a whole number of pixels the letters of the interface are measured.
const WHOLE: f32 = 0.03;

/// Where a text is in a screenshot and how well what is seen there fits it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub similarity: f32,
    /// Top left corner of the text, in pixels of the screenshot.
    pub x: f32,
    pub y: f32,
    /// Pixels of the screenshot per font pixel.
    pub scale: f32,
    /// Width of the text, in font pixels.
    pub width: f32,
}

impl Hit {
    /// Whether its letters are as large as those of the interface, a whole number of pixels: no
    /// text in the world is, but by chance.
    pub(crate) fn of_the_interface(&self) -> bool {
        (self.scale - self.scale.round()).abs() < WHOLE
    }
}

/// Whether a text floats in the world instead of being part of the interface. `framed` says that
/// the box the game draws behind a name is seen above and below it: where many players are
/// together their names are one above another like the lines of a list, each in its box and of
/// its own size.
pub(crate) fn floats(brightness: &Plane, font: &Font, bitmap: &Bitmap, h: &Hit, framed: bool) -> bool {
    let name_in_a_crowd = framed && !h.of_the_interface();
    !is_interface(brightness, font, bitmap, h, framed) && (name_in_a_crowd || !between_lines(brightness, h))
}

/// Tells the name floating above a player from the one written in the chat, the minimap or a list:
/// those have a shadow, or the text goes on at the sides.
fn is_interface(brightness: &Plane, font: &Font, bitmap: &Bitmap, h: &Hit, framed: bool) -> bool {
    let width = bitmap.width as isize;
    let height = HEIGHT as isize;
    let painted = |x: isize, y: isize| {
        (0..width).contains(&x) && (0..height).contains(&y) && bitmap.pixels[(y * width + x) as usize]
    };
    let point = |x: isize, y: isize| {
        font_pixel(brightness, h.x + x as f32 * h.scale, h.y + y as f32 * h.scale, h.scale)
    };

    // Brightness of the letters, of where their shadow would fall and of the background on the
    // other side.
    let (mut letters, mut shadow, mut background) = (Mean::default(), Mean::default(), Mean::default());
    for y in -1..=height {
        for x in -1..=width {
            let Some(v) = point(x, y) else { continue };
            if painted(x, y) {
                letters.add_value(v);
            } else if painted(x - 1, y - 1) {
                shadow.add_value(v);
            } else if painted(x + 1, y - 1) || painted(x - 1, y + 1) {
                background.add_value(v);
            }
        }
    }
    let contrast = (letters.value() - background.value()).max(1.0);
    let shadow_ratio = (shadow.value() - background.value()) / contrast;

    // “<name>”, as in the chat.
    let opens = font.render("<").is_some_and(|sign| {
        let (mut inside, mut outside) = (Mean::default(), Mean::default());
        for y in 0..height {
            for x in 0..sign.width as isize {
                let Some(v) = point(x - sign.width as isize - 1, y) else { continue };
                let part = if sign.pixels[(y * sign.width as isize + x) as usize] { &mut inside } else { &mut outside };
                part.add_value(v);
            }
        }
        (inside.value() - outside.value()) / contrast > 0.5
    });

    let (x, y) = (h.x / brightness.width as f32, h.y / brightness.height as f32);
    let in_chat_area = x < 0.4 && y > 0.45;
    let small_label = h.scale < 1.6 && shadow_ratio > 0.15;
    let far_left = x < 0.1 && y > 0.3;
    let more_text = |from: isize, to: isize| {
        let mut m = Mean::default();
        let cells = (0..height).flat_map(|y| (from..to).map(move |x| (x, y)));
        cells.filter_map(|(x, y)| point(x, y)).for_each(|v| m.add_value(v));
        m.deviation() / contrast > 0.25
    };
    opens || small_label
        || far_left && shadow_ratio.abs() > 0.1
        // A rank before a name is more text too, but in its box.
        || in_chat_area
            && (shadow_ratio.abs() > 0.1 || !framed && (more_text(width + 1, width + 12) || more_text(-10, -1)))
}

/// Whether there are other lines of text right above or below, as in the player list, the
/// scoreboard or the F3 screen. A floating name is on its own.
fn between_lines(brightness: &Plane, h: &Hit) -> bool {
    // The interface is never larger than this; any closer, it is a name.
    let largest = (brightness.width as f32 / 320.0).min(brightness.height as f32 / 240.0).floor().max(1.0);
    if h.scale > largest + 0.2 {
        return false;
    }
    // A single pixel per font pixel: with the mean, edges would look like halftones.
    let row = |y: isize| -> Vec<f32> {
        let (left, py) = (h.x + 0.5 * h.scale, h.y + (y as f32 + 0.5) * h.scale);
        let point = |x: usize| {
            let px = left + x as f32 * h.scale;
            let inside = px >= 0.0 && py >= 0.0 && px < brightness.width as f32 && py < brightness.height as f32;
            inside.then(|| brightness.at(px as usize, py as usize))
        };
        (0..h.width as usize).filter_map(point).collect()
    };
    // The pixels of a line, its background and how much the letters stand out from it.
    let text_line = |n: isize, bright_part: f32| {
        let pixels: Vec<f32> = (0..HEIGHT as isize).flat_map(|y| row(n * LINE_PITCH + y)).collect();
        if pixels.len() < h.width as usize * HEIGHT {
            return None; // it falls outside the screenshot
        }
        let mut sorted = pixels.clone();
        sorted.sort_by(f32::total_cmp);
        let value = |part: f32| sorted[(sorted.len() as f32 * part) as usize];
        Some((pixels, value(0.3), (value(bright_part) - value(0.3)).max(1.0)))
    };
    let Some((.., stands_out)) = text_line(0, 0.9) else { return false };
    let (mut lines, mut separated) = (0, 0);
    for n in [-2, -1, 1, 2] {
        let Some((pixels, background, strength)) = text_line(n, 0.93) else { continue };
        // In a text almost everything is letter or background, without halftones.
        let part = |de: f32, a: f32| {
            let inside = pixels.iter().filter(|v| (de..a).contains(&((*v - background) / strength))).count();
            inside as f32 / pixels.len() as f32
        };
        let is_text = (0.09..0.42).contains(&part(0.6, f32::INFINITY))
            && part(0.3, 0.6) <= 0.04
            && (0.85..1.25).contains(&(strength / stands_out));
        if is_text {
            let gap = row(n * LINE_PITCH - 1).into_iter().fold(f32::MIN, f32::max);
            lines += 1;
            separated += ((gap - background).abs() / strength <= 0.1) as usize;
        }
    }
    separated > 0 || lines > 1
}

/// Brightness of the centre of a font pixel. `None` if it falls outside the screenshot.
fn font_pixel(brightness: &Plane, x: f32, y: f32, side: f32) -> Option<f32> {
    let slice = |v: f32, to: usize| {
        let a = (v + side * 0.2).round();
        let b = (v + side * 0.8).round().max(a + 1.0);
        (a >= 0.0 && b <= to as f32).then_some(a as usize..b as usize)
    };
    let (columns, rows) = (slice(x, brightness.width)?, slice(y, brightness.height)?);
    let n = (columns.len() * rows.len()) as f32;
    Some(rows.map(|y| brightness.sum(y, columns.clone())).sum::<f32>() / n)
}

#[derive(Default)]
struct Mean {
    n: f32,
    sum: f32,
    squares: f32,
}

impl Mean {
    fn add_value(&mut self, v: f32) {
        self.n += 1.0;
        self.sum += v;
        self.squares += v * v;
    }

    fn value(&self) -> f32 {
        self.sum / self.n.max(1.0)
    }

    fn deviation(&self) -> f32 {
        (self.squares / self.n.max(1.0) - self.value().powi(2)).max(0.0).sqrt()
    }
}

/// How similar the picture is to that text drawn at that place, from 0 to 1.
pub(crate) fn similarity_at(brightness: &Plane, bitmap: &Bitmap, h: &Hit) -> f32 {
    let (pw, ph) = (bitmap.width + 2, HEIGHT + 2);
    let (x0, y0) = (h.x - h.scale, h.y - h.scale);
    let (left, top) = (x0.round().max(0.0) as usize, y0.round().max(0.0) as usize);
    let right = ((x0 + pw as f32 * h.scale).round() as usize).min(brightness.width);
    let bottom = ((y0 + ph as f32 * h.scale).round() as usize).min(brightness.height);
    if right <= left || bottom <= top {
        return 0.0;
    }
    // The font pixel each pixel falls on. The margin around the text is one font pixel wide.
    let font_pixel = |at: usize, from: f32| ((at as f32 + 0.5 - from) / h.scale).floor() as isize - 1;
    let columns: Vec<isize> = (left..right).map(|x| font_pixel(x, x0)).collect();
    // The letters as they fall on a row of the picture: it only changes every few rows.
    let mut drawn = vec![0u8; columns.len()];
    let (mut drawn_row, mut inked) = (isize::MIN, 0);
    let (mut st, mut sv, mut svv, mut stv) = (0u64, 0u64, 0u64, 0u64);
    for y in top..bottom {
        let row = font_pixel(y, y0);
        if row != drawn_row {
            let letters = (0..HEIGHT as isize).contains(&row).then(|| &bitmap.pixels[row as usize * bitmap.width..]);
            for (d, column) in drawn.iter_mut().zip(&columns) {
                let inside = (0..bitmap.width as isize).contains(column);
                *d = letters.is_some_and(|l| inside && l[*column as usize]) as u8;
            }
            (drawn_row, inked) = (row, drawn.iter().map(|d| *d as u64).sum());
        }
        let pixels = &brightness.data[y * brightness.width..][left..right];
        let (mut sum, mut squares, mut on_letters) = (0u32, 0u32, 0u32);
        for (p, d) in pixels.iter().zip(&drawn) {
            let p = *p as u32;
            sum += p;
            squares += p * p;
            on_letters += p * *d as u32;
        }
        st += inked;
        sv += sum as u64;
        svv += squares as u64;
        stv += on_letters as u64;
    }
    let n = (columns.len() * (bottom - top)) as f64;
    let (st, sv, svv, stv) = (st as f64, sv as f64, svv as f64, stv as f64);
    let (dt, dv) = (st - st * st / n, svv - sv * sv / n);
    if dt <= 0.0 || dv <= n * MIN_CONTRAST as f64 { 0.0 } else { ((stv - st * sv / n) / (dt * dv).sqrt()) as f32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grey screenshot with lines of made-up letters starting at `y`, at three pixels per font
    /// pixel.
    fn with_lines(lines: usize) -> (Plane, Hit) {
        let (width, height, scale) = (960, 720, 3);
        let mut plane = Plane { width, height, data: vec![60; width * height] };
        let (x0, y0) = (300, 300);
        for n in 0..lines {
            for (x, y) in (0..40).flat_map(|x| (0..7).map(move |y| (x, y))) {
                if (x * 7 + y * 5 + n * 3) % 4 != 0 {
                    continue;
                }
                for (i, j) in (0..scale).flat_map(|i| (0..scale).map(move |j| (i, j))) {
                    let (px, py) = (x0 + x * scale + i, y0 + (y + n * LINE_PITCH as usize) * scale + j);
                    plane.data[py * width + px] = 230;
                }
            }
        }
        (plane, Hit { similarity: 0.9, x: x0 as f32, y: y0 as f32, scale: scale as f32, width: 40.0 })
    }

    #[test]
    fn a_name_in_a_list_floats_over_nobody() {
        let (alone, h) = with_lines(1);
        assert!(!between_lines(&alone, &h));
        let (list, h) = with_lines(4);
        assert!(between_lines(&list, &h), "the first on the list");
        let second = Hit { y: h.y + 27.0, ..h };
        assert!(between_lines(&list, &second));
        // With letters larger than those of the interface it cannot be a list.
        let mut large = with_lines(4).0;
        (large.width, large.height) = (640, 1080);
        assert!(!between_lines(&large, &h));
    }
}
