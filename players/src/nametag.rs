//! Searches for a name written above a player's head.
//!
//! The game always draws those names facing the camera and with the same font; only the place and
//! the size change. So it is enough to compare the drawn name, at every possible size, with every
//! position of the screenshot, and keep the very close matches.

use rustfft::num_complex::Complex32;
use serde::{Deserialize, Serialize};

use crate::fft::{Transform, smooth_size};
use crate::font::{Bitmap, Font, HEIGHT};
use crate::picture::{Picture, Plane};

/// Least similarity (from 0 to 1) to consider a name found.
pub const THRESHOLD: f32 = 0.67;
/// Times the picture is halved: each time, names twice as large are searched for.
const LEVELS: usize = 4;
/// Sizes tried at each level, from 1 to 2 pixels per font pixel.
const SIZES: usize = 18;
/// Font pixels from one line to the next in the game's texts.
const LINE_PITCH: isize = 9;
/// Below this contrast nothing can be made out.
const MIN_CONTRAST: f32 = 4.0;

/// A name found in a screenshot.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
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

/// The picture at one size, ready to compare boxes with all its positions.
pub(crate) struct Level {
    pub reduction: f32,
    width: usize,
    height: usize,
    transform: Transform,
    spectrum: Vec<Complex32>,
    /// Running sums of the brightness and of its square, for the mean and the contrast of any box.
    sum: Vec<f64>,
    squares: Vec<f64>,
}

/// A screenshot prepared to search for one or several names in it.
pub struct Searcher {
    brightness: Plane,
    pub(crate) levels: Vec<Level>,
    pub(crate) template: Vec<Complex32>,
}

impl Searcher {
    pub fn new(picture: &Picture) -> Searcher {
        let brightness = picture.brightness();
        let mut levels = vec![Level::new(&brightness, 1.0)];
        let mut plane = brightness.half();
        while levels.len() < LEVELS && plane.width >= 32 && plane.height >= 32 {
            levels.push(Level::new(&plane, (1 << levels.len()) as f32));
            plane = plane.half();
        }
        let largest = levels.iter().map(|n| n.spectrum.len()).max().unwrap_or(0);
        Searcher { brightness, levels, template: vec![Complex32::default(); largest] }
    }

    /// The places where that name floats above someone, leaving out the chat and other texts on
    /// screen.
    pub fn above_heads(&mut self, font: &Font, name: &str) -> Vec<Hit> {
        let Some(bitmap) = font.render(name) else { return Vec::new() };
        let mut hits = self.search(font, name);
        hits.retain(|h| floats(&self.brightness, font, &bitmap, h));
        hits
    }

    /// The places in the screenshot where that name is written, from the clearest to the most
    /// doubtful.
    pub fn search(&mut self, font: &Font, name: &str) -> Vec<Hit> {
        let Some(bitmap) = font.render(name) else { return Vec::new() };
        let mut hits = Vec::new();
        for level in &mut self.levels {
            for t in 0..SIZES {
                let scale = 2f32.powf(t as f32 / SIZES as f32);
                level.compare(&bitmap, scale, &mut self.template, &mut hits);
            }
        }
        deduplicate(hits)
    }
}

impl Level {
    fn new(plane: &Plane, reduction: f32) -> Level {
        let mut transform = Transform::new(smooth_size(plane.width), smooth_size(plane.height));
        let mut spectrum = vec![Complex32::default(); transform.spectrum_len()];
        transform.forward(&plane.data, plane.width, &mut spectrum);
        let accumulate = |f: fn(f64) -> f64| {
            let w = plane.width + 1;
            let mut s = vec![0.0; w * (plane.height + 1)];
            for y in 0..plane.height {
                let mut row = 0.0;
                for x in 0..plane.width {
                    row += f(plane.data[y * plane.width + x] as f64);
                    s[(y + 1) * w + x + 1] = s[y * w + x + 1] + row;
                }
            }
            s
        };
        Level {
            reduction,
            width: plane.width,
            height: plane.height,
            spectrum,
            sum: accumulate(|v| v),
            squares: accumulate(|v| v * v),
            transform,
        }
    }

    fn compare(&mut self, bitmap: &Bitmap, scale: f32, work: &mut [Complex32], hits: &mut Vec<Hit>) {
        let (template, w, h) = enlarge(bitmap, scale);
        let reduction = self.reduction;
        self.correlate(template, (w, h), THRESHOLD, work, |similarity, x, y| {
            hits.push(Hit {
                similarity,
                x: (x as f32 + scale) * reduction,
                y: (y as f32 + scale) * reduction,
                scale: scale * reduction,
                width: bitmap.width as f32,
            });
        });
    }

    /// Compares the template with every position of the picture and reports those that are at least
    /// `threshold` similar (from 0 to 1), regardless of brightness.
    pub fn correlate(
        &mut self,
        mut template: Vec<f32>,
        (w, h): (usize, usize),
        threshold: f32,
        work: &mut [Complex32],
        mut on_hit: impl FnMut(f32, usize, usize),
    ) {
        if w >= self.width || h >= self.height {
            return;
        }
        let n = (w * h) as f32;
        let mean = template.iter().sum::<f32>() / n;
        template.iter_mut().for_each(|v| *v -= mean);
        let norm = template.iter().map(|v| v * v).sum::<f32>().sqrt();
        if norm <= 0.0 {
            return;
        }

        let work = &mut work[..self.spectrum.len()];
        self.transform.forward(&template, w, work);
        for (t, e) in work.iter_mut().zip(&self.spectrum) {
            *t = e * t.conj();
        }
        let (useful_x, useful_y) = (self.width - w + 1, self.height - h + 1);
        let total = (self.transform.width * self.transform.height) as f32;
        let step = self.width + 1;
        let (sum, squares) = (&self.sum, &self.squares);
        let minimum = n * MIN_CONTRAST;
        self.transform.inverse(work, useful_y, |y, row| {
            let (a, b) = (y * step, (y + h) * step);
            let box_sum = |s: &[f64], x: usize| s[b + x + w] - s[b + x] - s[a + x + w] + s[a + x];
            for (x, v) in row[..useful_x].iter().enumerate() {
                let v = v / (total * norm);
                // Almost everything is discarded here, without working out the contrast of the
                // area.
                if v < threshold * minimum.sqrt() {
                    continue;
                }
                let s = box_sum(sum, x);
                let variance = (box_sum(squares, x) - s * s / n as f64) as f32;
                let similarity = v / variance.max(minimum).sqrt();
                if similarity >= threshold {
                    on_hit(similarity, x, y);
                }
            }
        });
    }
}

/// Whether a text floats in the world instead of being part of the interface.
pub(crate) fn floats(brightness: &Plane, font: &Font, bitmap: &Bitmap, h: &Hit) -> bool {
    !is_interface(brightness, font, bitmap, h) && !between_lines(brightness, h)
}

/// Tells the name floating above a player from the one written in the chat, the minimap or a list:
/// those have a shadow, or the text goes on at the sides.
fn is_interface(brightness: &Plane, font: &Font, bitmap: &Bitmap, h: &Hit) -> bool {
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
        || in_chat_area && (shadow_ratio.abs() > 0.1 || more_text(width + 1, width + 12) || more_text(-10, -1))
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
            inside.then(|| brightness.data[py as usize * brightness.width + px as usize])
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
    Some(rows.map(|y| brightness.data[y * brightness.width..][columns.clone()].iter().sum::<f32>()).sum::<f32>() / n)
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

/// The bitmap with a margin of one font pixel, at `scale` pixels each: every pixel is worth the
/// part of it covered by the letter.
fn enlarge(bitmap: &Bitmap, scale: f32) -> (Vec<f32>, usize, usize) {
    let (pw, ph) = (bitmap.width + 2, HEIGHT + 2);
    let (w, h) = ((pw as f32 * scale).round() as usize, (ph as f32 * scale).round() as usize);
    let shares = |output: usize, pixels: usize| -> Vec<Vec<(usize, f32)>> {
        let step = pixels as f32 / output as f32;
        (0..output)
            .map(|i| {
                let (a, b) = (i as f32 * step, (i + 1) as f32 * step);
                (a as usize..(b.ceil() as usize).min(pixels))
                    .map(|p| (p, ((p + 1) as f32).min(b) - (p as f32).max(a)))
                    .map(|(p, part)| (p, part / step))
                    .collect()
            })
            .collect()
    };
    let (columns, rows) = (shares(w, pw), shares(h, ph));
    let point = |x: usize, y: usize| {
        let inside = (1..=bitmap.width).contains(&x) && (1..=HEIGHT).contains(&y);
        (inside && bitmap.pixels[(y - 1) * bitmap.width + x - 1]) as u8 as f32
    };
    let mut data = Vec::with_capacity(w * h);
    for row in &rows {
        for column in &columns {
            let v = row.iter().flat_map(|(y, b)| column.iter().map(move |(x, a)| (x, y, a * b)));
            data.push(v.map(|(x, y, part)| point(*x, *y) * part).sum());
        }
    }
    (data, w, h)
}

/// How similar the picture is to that text drawn at that place, from 0 to 1.
pub(crate) fn similarity_at(brightness: &Plane, bitmap: &Bitmap, h: &Hit) -> f32 {
    let (pw, ph) = (bitmap.width as isize + 2, HEIGHT as isize + 2);
    let (x0, y0) = (h.x - h.scale, h.y - h.scale);
    let (left, top) = (x0.round().max(0.0) as usize, y0.round().max(0.0) as usize);
    let right = ((x0 + pw as f32 * h.scale).round() as usize).min(brightness.width);
    let bottom = ((y0 + ph as f32 * h.scale).round() as usize).min(brightness.height);
    let point = |x: isize, y: isize| {
        let inside = (1..=bitmap.width as isize).contains(&x) && (1..=HEIGHT as isize).contains(&y);
        (inside && bitmap.pixels[((y - 1) * bitmap.width as isize + x - 1) as usize]) as u8 as f32
    };
    let (mut n, mut st, mut sv, mut stt, mut svv, mut stv) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for y in top..bottom {
        let v = (y as f32 + 0.5 - y0) / h.scale;
        for x in left..right {
            let u = (x as f32 + 0.5 - x0) / h.scale;
            let (t, b) = (point(u.floor() as isize, v.floor() as isize), brightness.data[y * brightness.width + x]);
            n += 1.0;
            st += t;
            sv += b;
            stt += t * t;
            svv += b * b;
            stv += t * b;
        }
    }
    let (dt, dv) = (stt - st * st / n.max(1.0), svv - sv * sv / n.max(1.0));
    if dt <= 0.0 || dv <= n * MIN_CONTRAST { 0.0 } else { (stv - st * sv / n) / (dt * dv).sqrt() }
}

/// Keeps the best match of each place.
fn deduplicate(mut all_hits: Vec<Hit>) -> Vec<Hit> {
    all_hits.sort_by(|a, b| b.similarity.total_cmp(&a.similarity));
    let mut kept: Vec<Hit> = Vec::new();
    for h in all_hits {
        let is_far = |b: &Hit| {
            let (width, height) = (b.width * b.scale, HEIGHT as f32 * b.scale);
            (h.x - b.x).abs() > width * 0.5 || (h.y - b.y).abs() > height
        };
        if kept.iter().all(is_far) {
            kept.push(h);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grey screenshot with lines of made-up letters starting at `y`, at three pixels per font
    /// pixel.
    fn with_lines(lines: usize) -> (Plane, Hit) {
        let (width, height, scale) = (960, 720, 3);
        let mut plane = Plane { width, height, data: vec![60.0; width * height] };
        let (x0, y0) = (300, 300);
        for n in 0..lines {
            for (x, y) in (0..40).flat_map(|x| (0..7).map(move |y| (x, y))) {
                if (x * 7 + y * 5 + n * 3) % 4 != 0 {
                    continue;
                }
                for (i, j) in (0..scale).flat_map(|i| (0..scale).map(move |j| (i, j))) {
                    let (px, py) = (x0 + x * scale + i, y0 + (y + n * LINE_PITCH as usize) * scale + j);
                    plane.data[py * width + px] = 230.0;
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
