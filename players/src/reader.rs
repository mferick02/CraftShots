//! Reads the names floating in a screenshot without knowing them beforehand.
//!
//! Letters are small bright pieces on something darker, all of the same height and one font pixel
//! apart. Pieces that could be letters are gathered into words, and each word is read by finding
//! the string of characters of the game's font that best explains its pixels.

use serde::{Deserialize, Serialize};

use crate::font::{Bitmap, Font, HEIGHT};
use crate::nametag::{Hit, floats, similarity_at};
use crate::picture::Plane;

/// Least similarity (from 0 to 1) between a word and the same word drawn with the game's font.
const THRESHOLD: f32 = 0.72;
/// Sizes searched for in each reduction of the picture, in pixels per font pixel: the smallest, the
/// largest and how many times the picture is halved.
const BANDS: [(f32, f32, usize); 5] =
    [(1.0, 2.2, 0), (2.0, 4.4, 0), (2.0, 4.4, 1), (2.0, 4.4, 2), (2.0, 4.4, 3)];
/// In pictures up to this high the last band is left out: no name gets that large.
const USUAL_HEIGHT: usize = 1600;
/// Least difference in brightness between a letter and what is behind it.
const MIN_INK: f32 = 14.0;
/// Positions tried per font pixel when reading.
const FINE: usize = 4;
/// Most a word can differ from the letters it is read as, per font pixel, to go on with it.
const MAX_COST: f32 = 0.12;
const MIN_LETTERS: usize = 3;
const MAX_LETTERS: usize = 16;

/// How sure it is that a word is the whole name of someone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Certainty {
    /// Without the dark box the game draws behind names.
    Unframed,
    /// With its box, but something covers one of its ends.
    Cut,
    /// With its box, next to other words: a title before the name, or just a sign.
    InLine,
    /// Alone in its box, or after a rank in brackets.
    Alone,
}

/// A word that floats in the picture.
#[derive(Clone, Debug)]
pub struct Reading {
    pub text: String,
    pub place: Hit,
    pub certainty: Certainty,
}

#[derive(Clone, Copy, Debug)]
struct Piece {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl Piece {
    fn join(&self, o: &Piece) -> Piece {
        Piece { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }

    fn width(&self) -> f32 {
        (self.x1 - self.x0) as f32
    }

    fn height(&self) -> f32 {
        (self.y1 - self.y0) as f32
    }
}

/// Every word floating in the picture that could be a name.
pub fn read(brightness: &Plane, font: &Font) -> Vec<Reading> {
    let mut found: Vec<Reading> = Vec::new();
    let reductions = if brightness.height > USUAL_HEIGHT { 3 } else { 2 };
    let halves = std::iter::successors(Some(brightness.half()), |p| Some(p.half()));
    let halves: Vec<Plane> = halves.take(reductions).collect();
    for (smallest, largest, reduction) in BANDS.into_iter().filter(|b| b.2 <= reductions) {
        let plane = if reduction == 0 { brightness } else { &halves[reduction - 1] };
        if plane.width < 64 || plane.height < 64 {
            continue;
        }
        let ink = ink(plane, (largest * 2.0).ceil() as usize | 1);
        for word in words(&pieces(&ink, plane.width, largest), smallest, largest) {
            if let Some((text, place)) = read_word(plane, font, &word, smallest * 0.9, largest * 1.1) {
                let k = (1 << reduction) as f32;
                let place = Hit { x: place.x * k, y: place.y * k, scale: place.scale * k, ..place };
                found.push(Reading { text, place, certainty: Certainty::Unframed });
            }
        }
    }
    found.sort_by(|a, b| b.place.similarity.total_cmp(&a.place.similarity));
    let mut kept: Vec<Reading> = Vec::new();
    for r in found {
        let overlaps = |o: &Reading| {
            let (a, b) = (&r.place, &o.place);
            (a.y - b.y).abs() < 4.0 * a.scale.max(b.scale)
                && a.x < b.x + b.width * b.scale
                && b.x < a.x + a.width * a.scale
        };
        if !kept.iter().any(overlaps) {
            kept.push(r);
        }
    }
    join_pieces(brightness, font, &mut kept);
    kept.retain_mut(|r| {
        let Some(bitmap) = font.render(&r.text) else { return false };
        if !floats(brightness, font, &bitmap, &r.place) {
            return false;
        }
        let Some(certainty) = certainty(brightness, font, r) else { return false };
        r.certainty = certainty;
        true
    });
    kept
}

/// The same for a name that was searched for instead of read. `None` if it is part of something
/// else.
pub fn judge(brightness: &Plane, font: &Font, name: &str, place: Hit) -> Option<Reading> {
    let reading = Reading { text: name.into(), place, certainty: Certainty::Unframed };
    let certainty = certainty(brightness, font, &reading)?;
    Some(Reading { certainty, ..reading })
}

/// Something in front of a name can leave it read in two pieces, one right after the other.
fn join_pieces(plane: &Plane, font: &Font, readings: &mut Vec<Reading>) {
    let mut i = 0;
    while i < readings.len() {
        let a = &readings[i];
        let right = a.place.x + (a.place.width + 1.0) * a.place.scale;
        let follows = |b: &Reading| {
            let s = a.place.scale;
            (b.place.scale / s - 1.0).abs() < 0.08
                && (b.place.y - a.place.y).abs() < s
                && (b.place.x - right).abs() < s
                && a.text.len() + b.text.len() <= MAX_LETTERS
        };
        let joined = readings.iter().position(follows).and_then(|j| {
            let text = format!("{}{}", a.text, readings[j].text);
            let bitmap = font.render(&text)?;
            let place = adjust(plane, &bitmap, Hit { width: bitmap.width as f32, ..a.place });
            (place.similarity >= THRESHOLD * 0.9).then_some((j, text, place))
        });
        match joined {
            Some((j, text, place)) => {
                readings[i].text = text;
                readings[i].place = place;
                readings.remove(j);
                i = 0;
            }
            None => i += 1,
        }
    }
}

// ───────────────────────── the box ─────────────────────────

/// Behind a name the game draws a box that takes away a quarter of the light.
const BOX: std::ops::Range<f32> = 0.70..0.805;

fn pixel(plane: &Plane, x: f32, y: f32) -> Option<f32> {
    let seen = x >= 0.0 && y >= 0.0 && (x as usize) < plane.width && (y as usize) < plane.height;
    seen.then(|| plane.data[y as usize * plane.width + x as usize])
}

/// Which part of an edge of the box is seen: the brightness falls by a quarter from outside to
/// inside. Takes pairs of brightnesses, the inner one first; `None` if it is too dark to tell.
fn edge(pairs: impl Iterator<Item = (f32, f32)>) -> Option<f32> {
    let (mut matching, mut seen) = (0, 0);
    for (inside, outside) in pairs.filter(|p| p.1 > 12.0) {
        seen += 1;
        matching += BOX.contains(&(inside / outside)) as usize;
    }
    (seen >= 6).then(|| matching as f32 / seen as f32)
}

/// Whether the box is seen above and below a text.
fn framed(plane: &Plane, place: &Hit) -> bool {
    let d = (0.2 * place.scale).max(0.5);
    let side = |row: f32, inwards: f32| {
        let y = place.y + row * place.scale;
        let columns = (0..(place.width + 2.0) as usize * 3).map(|i| (i as f32 + 0.5) / 3.0 - 1.0);
        let pairs = columns.filter_map(|c| {
            let x = place.x + c * place.scale;
            Some((pixel(plane, x, y + inwards * d)?, pixel(plane, x, y - inwards * d)?))
        });
        edge(pairs).unwrap_or(0.0)
    };
    let (above, below) = (side(-1.0, 1.0), side(9.0, -1.0));
    above + below >= 0.5 && above.min(below) >= 0.1
}

/// Whether the box ends right at that side of the text.
fn box_ends(plane: &Plane, place: &Hit, at_end: bool) -> bool {
    let (column, inwards) = if at_end { (place.width + 1.0, -1.0) } else { (-1.0, 1.0) };
    let x = place.x + column * place.scale;
    // Where exactly it ends depends on how well the size of the text was measured.
    let seen = [0.2f32, 0.35, 0.5].map(|d| {
        let d = (d * place.scale).max(0.5);
        let rows = (0..30).map(|i| place.y + ((i as f32 + 0.5) / 3.0 - 1.0) * place.scale);
        edge(rows.filter_map(|y| Some((pixel(plane, x + inwards * d, y)?, pixel(plane, x - inwards * d, y)?))))
    });
    seen.into_iter().flatten().fold(0.0, f32::max) >= 0.25
}

/// Whether there is nothing but the box next to the text, for as long as a space.
fn blank_beside(plane: &Plane, font: &Font, r: &Reading, at_end: bool) -> bool {
    let Some((light, dark)) = font.render(&r.text).and_then(|b| levels(plane, &b, &r.place)) else { return false };
    let inked = |from: f32, to: f32| {
        let (mut ink, mut seen) = (0, 0);
        for i in 0..((to - from) * 2.0) as usize {
            let away = from + 0.25 + i as f32 / 2.0;
            let column = if at_end { r.place.width + away } else { -away };
            for row in 0..HEIGHT * 2 {
                let y = r.place.y + (row as f32 / 2.0 + 0.25) * r.place.scale;
                let Some(v) = pixel(plane, r.place.x + column * r.place.scale, y) else { continue };
                seen += 1;
                ink += ((v - dark) / (light - dark) > 0.5) as usize;
            }
        }
        if seen < 4 { 1.0 } else { ink as f32 / seen as f32 }
    };
    inked(0.0, 1.0) <= 0.06 && inked(0.0, 4.0) <= 0.07
}

/// `None` if it is not a name: a rank in brackets or a piece of a longer text.
fn certainty(plane: &Plane, font: &Font, r: &Reading) -> Option<Certainty> {
    let next_to = |at_end: bool, gap: isize| neighbour(plane, font, &r.text, &r.place, at_end, gap);
    if next_to(true, 0).is_some_and(|c| "])}>+:.,/%-*'!?".contains(c))
        || next_to(false, 0).is_some_and(|c| "[({<+:.,/%-*'".contains(c))
    {
        return None;
    }
    if !framed(plane, &r.place) {
        return Some(Certainty::Unframed);
    }
    let side = |at_end: bool| {
        if box_ends(plane, &r.place, at_end) {
            Certainty::Alone
        } else if !blank_beside(plane, font, r, at_end) {
            Certainty::Cut
        } else if next_to(at_end, 4).is_some_and(|c| c.is_ascii_alphanumeric()) {
            Certainty::InLine
        } else {
            Certainty::Alone
        }
    };
    Some(side(false).min(side(true)))
}

// ───────────────────────── pieces of ink ─────────────────────────

/// What is brighter than its surroundings and thinner than `size` pixels.
fn ink(plane: &Plane, size: usize) -> Vec<bool> {
    let (w, h) = (plane.width, plane.height);
    let least = |a: f32, b: f32| if a < b { a } else { b };
    let most = |a: f32, b: f32| if a > b { a } else { b };
    let opened = slide(&slide(&plane.data, w, h, size, least), w, h, size, most);
    let tops: Vec<f32> = plane.data.iter().zip(&opened).map(|(v, o)| v - o).collect();
    let strongest = slide(&tops, w, h, size * 2 + 1, most);
    tops.iter().zip(&strongest).map(|(t, m)| *t >= MIN_INK && *t > m * 0.5).collect()
}

/// The smallest or the largest value (according to `pick`) of the square around each pixel.
///
/// The rows are cut into stretches as long as the square. Any square then takes the end of one
/// stretch and the beginning of the next, so it costs the same whatever its size.
fn slide(data: &[f32], w: usize, h: usize, size: usize, pick: impl Fn(f32, f32) -> f32 + Copy) -> Vec<f32> {
    let r = size / 2;
    // The first and the last of `n` in the square around `i`, and which of the two running values
    // are needed. At the edges the square is cut and can fit in a single stretch.
    let span = |i: usize, n: usize| {
        let (first, last) = (i.saturating_sub(r), (i + r).min(n - 1));
        let one = first / size == last / size;
        (first, last, !one || first % size != 0, !one || first % size == 0)
    };
    let mut rows = vec![0.0; w * h];
    let (mut ahead, mut behind) = (vec![0.0f32; w], vec![0.0f32; w]);
    for (source, target) in data.chunks_exact(w).zip(rows.chunks_exact_mut(w)) {
        for i in 0..w {
            ahead[i] = if i % size == 0 { source[i] } else { pick(ahead[i - 1], source[i]) };
        }
        for i in (0..w).rev() {
            behind[i] = if i + 1 == w || (i + 1) % size == 0 { source[i] } else { pick(behind[i + 1], source[i]) };
        }
        for i in 0..w {
            target[i] = match span(i, w) {
                (first, last, true, true) => pick(behind[first], ahead[last]),
                (first, _, true, _) => behind[first],
                (_, last, ..) => ahead[last],
            };
        }
    }
    // The same from top to bottom, with whole rows at a time.
    let (mut ahead, mut behind) = (rows.clone(), rows);
    for y in 1..h {
        if y % size != 0 {
            let (above, here) = ahead.split_at_mut(y * w);
            here[..w].iter_mut().zip(&above[(y - 1) * w..]).for_each(|(v, a)| *v = pick(*a, *v));
        }
    }
    for y in (0..h - 1).rev() {
        if (y + 1) % size != 0 {
            let (here, below) = behind.split_at_mut((y + 1) * w);
            here[y * w..].iter_mut().zip(&below[..w]).for_each(|(v, b)| *v = pick(*b, *v));
        }
    }
    let mut result = Vec::with_capacity(w * h);
    for y in 0..h {
        let (first, last, needs_first, needs_last) = span(y, h);
        let (upper, lower) = (&behind[first * w..][..w], &ahead[last * w..][..w]);
        match (needs_first, needs_last) {
            (true, true) => result.extend(upper.iter().zip(lower).map(|(a, b)| pick(*a, *b))),
            (true, _) => result.extend_from_slice(upper),
            _ => result.extend_from_slice(lower),
        }
    }
    result
}

/// Groups of touching pixels with a size that could be that of a letter.
fn pieces(ink: &[bool], w: usize, largest: f32) -> Vec<Piece> {
    let (max_w, max_h) = ((7.0 * largest) as usize, (9.0 * largest) as usize);
    let mut seen = vec![false; ink.len()];
    let (mut list, mut stack) = (Vec::new(), Vec::new());
    for start in 0..ink.len() {
        if !ink[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let mut piece = Piece { x0: start % w, y0: start / w, x1: start % w + 1, y1: start / w + 1 };
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            piece = piece.join(&Piece { x0: x, y0: y, x1: x + 1, y1: y + 1 });
            for ny in y.saturating_sub(1)..=y + 1 {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = ny * w + nx;
                    if j < ink.len() && ink[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        if piece.x1 - piece.x0 <= max_w && piece.y1 - piece.y0 <= max_h {
            list.push(piece);
        }
    }
    list
}

// ───────────────────────── words ─────────────────────────

/// Strings of pieces side by side that could be a word.
fn words(pieces: &[Piece], smallest: f32, largest: f32) -> Vec<Piece> {
    let mut order: Vec<&Piece> = pieces.iter().filter(|p| p.height() >= 4.4 * smallest).collect();
    order.sort_by_key(|p| p.x0);
    let mut lines: Vec<(Piece, Piece, usize)> = Vec::new();
    for p in order {
        // The closest word that ends right before this piece, at the same height.
        let fits = |(whole, last, _): &(Piece, Piece, usize)| {
            let tall = whole.height().max(p.height());
            let gap = p.x0 as f32 - last.x1 as f32;
            let joined = whole.join(p).height();
            let overlap = p.y1.min(last.y1) as f32 - p.y0.max(last.y0) as f32;
            gap >= -0.2 * tall
                && gap <= 0.75 * tall
                && joined <= 1.7 * whole.height().min(p.height())
                && joined <= 8.6 * largest
                && overlap >= 0.55 * p.height().min(last.height())
        };
        match lines.iter_mut().rev().find(|l| fits(l)) {
            Some((whole, last, n)) => {
                *whole = whole.join(p);
                *last = *p;
                *n += 1;
            }
            None => lines.push((*p, *p, 1)),
        }
    }
    let plausible = |(whole, _, n): &(Piece, Piece, usize)| {
        let ratio = whole.width() / whole.height();
        *n >= 2 && (1.2..20.0).contains(&ratio)
    };
    lines.into_iter().filter(plausible).map(|(whole, ..)| whole).collect()
}

// ───────────────────────── reading ─────────────────────────

/// How bright each font pixel of a word is, between its background (0) and its letters (1), in
/// columns a quarter of a font pixel apart.
struct Grid {
    columns: Vec<Column>,
}

/// What it costs to explain a column with each possible drawing. It is kept in two halves of four
/// rows, so that the cost of any of the 256 drawings is a couple of sums.
struct Column {
    blank: f32,
    upper: [f32; 16],
    lower: [f32; 16],
}

impl Column {
    fn cost(&self, drawing: u8) -> f32 {
        self.blank + self.upper[(drawing & 15) as usize] + self.lower[(drawing >> 4) as usize]
    }
}

fn read_word(plane: &Plane, font: &Font, word: &Piece, smallest: f32, largest: f32) -> Option<(String, Hit)> {
    // The rows of the font that the word may take up, from the top one to the one after the last.
    const SPANS: [(f32, f32); 5] = [(0.0, 7.0), (0.0, 8.0), (2.0, 7.0), (2.0, 8.0), (1.0, 7.0)];
    let mut best: Option<(String, Hit)> = None;
    for (top, bottom) in SPANS {
        let scale = word.height() / (bottom - top);
        if !(smallest..=largest).contains(&scale) {
            continue;
        }
        let (x, y) = (word.x0 as f32, word.y0 as f32 - top * scale);
        let from = Hit { similarity: 0.0, x, y, scale, width: word.width() / scale };
        let Some((text, place)) = settle(plane, font, from) else { continue };
        if best.as_ref().is_none_or(|b| place.similarity > b.1.similarity) {
            best = Some((text, place));
        }
    }
    let (text, place) = best.filter(|b| b.1.similarity >= 0.6)?;
    // Names can come after a rank in brackets: each part is read on its own.
    let parts = text.split(|c| !is_name(c)).filter(|p| !p.is_empty());
    let part = parts.max_by_key(|p| p.len())?;
    let before = font.render(&text[..part.as_ptr() as usize - text.as_ptr() as usize]).map_or(0, |b| b.width + 1);
    let bitmap = font.render(part)?;
    let cut = Hit { x: place.x + before as f32 * place.scale, width: bitmap.width as f32, ..place };
    let (text, place) = extend(plane, font, part.to_string(), adjust(plane, &bitmap, cut));
    ((MIN_LETTERS..=MAX_LETTERS).contains(&text.len()) && place.similarity >= THRESHOLD).then_some((text, place))
}

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Reads the place and corrects its position and its size until nothing changes.
fn settle(plane: &Plane, font: &Font, mut place: Hit) -> Option<(String, Hit)> {
    let mut text = String::new();
    for _ in 0..3 {
        let Some((read, offset, cost)) = decode(plane, font, &place) else { break };
        if cost > MAX_COST {
            break;
        }
        if read == text {
            break;
        }
        let Some(bitmap) = font.render(&read) else { break };
        let moved = Hit { x: place.x + offset * place.scale, width: bitmap.width as f32, ..place };
        place = adjust(plane, &bitmap, moved);
        text = read;
    }
    (!text.is_empty()).then_some((text, place))
}

/// Adds the letters missing on both sides: the first ones and the last ones are sometimes lost
/// against a bright background.
fn extend(plane: &Plane, font: &Font, mut text: String, mut place: Hit) -> (String, Hit) {
    for at_end in [true, false] {
        while text.len() <= MAX_LETTERS {
            let Some(next) = neighbour(plane, font, &text, &place, at_end, 0) else { break };
            if !is_name(next) {
                break;
            }
            let longer = if at_end { format!("{text}{next}") } else { format!("{next}{text}") };
            let Some(bitmap) = font.render(&longer) else { break };
            let added = bitmap.width as f32 - place.width;
            let x = if at_end { place.x } else { place.x - added * place.scale };
            let fitted = adjust(plane, &bitmap, Hit { x, width: bitmap.width as f32, ..place });
            if fitted.similarity < place.similarity - 0.06 {
                break;
            }
            (text, place) = (longer, fitted);
        }
    }
    (text, place)
}

fn font_cell(plane: &Plane, place: &Hit, x: isize, y: usize) -> Option<f32> {
    cell(plane, place.x + x as f32 * place.scale, place.y + y as f32 * place.scale, place.scale)
}

/// How bright the letters of a text and their background are.
fn levels(plane: &Plane, bitmap: &Bitmap, place: &Hit) -> Option<(f32, f32)> {
    let (mut ink, mut bare) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
    for y in 0..HEIGHT {
        for x in 0..bitmap.width {
            let v = font_cell(plane, place, x as isize, y)?;
            let sum = if bitmap.pixels[y * bitmap.width + x] { &mut ink } else { &mut bare };
            *sum = (sum.0 + v, sum.1 + 1.0);
        }
    }
    let (light, dark) = (ink.0 / ink.1.max(1.0), bare.0 / bare.1.max(1.0));
    (light - dark >= MIN_INK).then_some((light, dark))
}

/// The character after or before that text, with `gap` font pixels in between, if there is one.
fn neighbour(plane: &Plane, font: &Font, text: &str, place: &Hit, at_end: bool, gap: isize) -> Option<char> {
    /// Most a character can differ from what is seen, per font pixel.
    const TOLERANCE: f32 = 0.10;
    let bitmap = font.render(text)?;
    let (light, dark) = levels(plane, &bitmap, place)?;
    let point = |x: isize, y: usize| font_cell(plane, place, x, y);
    let mut best: Option<(f32, char)> = None;
    for (c, glyph, width) in font.glyphs() {
        let start = if at_end { bitmap.width as isize + 1 + gap } else { -(width as isize) - 1 - gap };
        // The blank column on its other side counts too.
        let columns = if at_end { start..start + width as isize + 1 } else { start - 1..start + width as isize };
        let (mut sum, mut amount, mut missing, mut inked) = (0.0, 0.0, 0.0, 0.0);
        for x in columns {
            for y in 0..HEIGHT {
                let Some(v) = point(x, y) else { continue };
                let inside = (0..width as isize).contains(&(x - start));
                let t = (inside && glyph[y] >> (x - start) & 1 == 1) as u8 as f32;
                let error = ((v - dark) / (light - dark) - t).clamp(-1.5, 1.5).powi(2);
                sum += error;
                amount += 1.0;
                missing += error * t;
                inked += t;
            }
        }
        // An underscore is so little ink that leaving it out would hardly be noticed.
        if inked == 0.0 || missing / inked > 0.2 {
            continue;
        }
        // Of two that fit the same, the wider one explains more.
        let cost = sum / amount - 0.004 * width as f32;
        if best.is_none_or(|b| cost < b.0) {
            best = Some((cost, c));
        }
    }
    best.filter(|b| b.0 <= TOLERANCE).map(|b| b.1)
}

/// The string that best explains the pixels of that place, how many font pixels it starts after its
/// left edge and how much each font pixel differs on average.
fn decode(plane: &Plane, font: &Font, place: &Hit) -> Option<(String, f32, f32)> {
    let grid = Grid::new(plane, place)?;
    let columns = grid.columns.len();
    // Best way of explaining everything up to each column: its cost, the previous column and the
    // character in between.
    let mut best: Vec<Option<(f32, usize, char)>> = vec![None; columns + 1];
    let blank = |k: usize| grid.columns.get(k).map_or(0.0, |c| c.blank);
    let before = FINE; // the grid starts one font pixel to the left
    for start in before - FINE / 2..=before + FINE / 2 {
        best[start] = Some((blank(start.saturating_sub(FINE)), 0, '\0'));
    }
    let end = columns - FINE;
    for k in before - FINE / 2..end {
        let Some((cost, ..)) = best[k] else { continue };
        for (c, drawing) in font.columns() {
            let next = k + (drawing.len() + 1) * FINE;
            if next > columns {
                continue;
            }
            let mut sum = blank(next - FINE) + if is_name(c) { 0.0 } else { 0.4 };
            sum += drawing.iter().enumerate().map(|(x, d)| grid.columns[k + x * FINE].cost(*d)).sum::<f32>();
            // The size is not exact: each letter may be a quarter of a pixel off.
            for (to, extra) in [(next, 0.0), (next - 1, 0.6), (next + 1, 0.6)] {
                if to <= columns && best[to].is_none_or(|b| cost + sum + extra < b.0) {
                    best[to] = Some((cost + sum + extra, k, c));
                }
            }
        }
    }
    // The word ends around its right edge, with one blank column more.
    let edge = before + ((place.width + 1.0) * FINE as f32).round() as usize;
    let mut at = (edge.saturating_sub(FINE)..=(edge + FINE).min(columns))
        .filter(|k| best[*k].is_some())
        .min_by(|a, b| best[*a].unwrap().0.total_cmp(&best[*b].unwrap().0))?;
    let total = best[at]?.0;
    let end = at;
    let mut text = Vec::new();
    while let Some((_, previous, c)) = best[at] {
        if c == '\0' {
            break;
        }
        text.push(c);
        at = previous;
    }
    text.reverse();
    let cells = (end - at) as f32 / FINE as f32 * (HEIGHT + 1) as f32;
    Some((text.into_iter().collect(), (at as f32 - before as f32) / FINE as f32, total / cells.max(1.0)))
}

impl Grid {
    fn new(plane: &Plane, place: &Hit) -> Option<Grid> {
        let columns = ((place.width + 4.0) * FINE as f32).ceil() as usize;
        let mut rows = vec![[0.0; HEIGHT + 1]; columns];
        for (k, column) in rows.iter_mut().enumerate() {
            let x = place.x + (k as f32 / FINE as f32 - 1.0) * place.scale;
            for (y, v) in column.iter_mut().enumerate() {
                *v = cell(plane, x, place.y + y as f32 * place.scale, place.scale)?;
            }
        }
        let mut sorted: Vec<f32> = rows.iter().flatten().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let (dark, light) = (sorted[sorted.len() * 3 / 10], sorted[sorted.len() * 93 / 100]);
        if light - dark < MIN_INK {
            return None;
        }
        for v in rows.iter_mut().flatten() {
            *v = ((*v - dark) / (light - dark)).clamp(-0.5, 1.3);
        }
        let columns = rows.iter().map(|rows| {
            // Painting a pixel changes its cost from v² to (v - 1)².
            let half = |first: usize| {
                std::array::from_fn(|drawing| {
                    (0..4).filter(|y| drawing >> y & 1 == 1).map(|y| 1.0 - 2.0 * rows[first + y]).sum()
                })
            };
            Column { blank: rows.iter().map(|v| v * v).sum(), upper: half(0), lower: half(4) }
        });
        Some(Grid { columns: columns.collect() })
    }
}

/// Mean brightness of the middle of a font pixel.
fn cell(plane: &Plane, x: f32, y: f32, side: f32) -> Option<f32> {
    let slice = |v: f32, to: usize| {
        let a = (v + side * 0.2).round();
        let b = (v + side * 0.8).round().max(a + 1.0);
        (a >= 0.0 && b <= to as f32).then_some(a as usize..b as usize)
    };
    let (columns, rows) = (slice(x, plane.width)?, slice(y, plane.height)?);
    let n = (columns.len() * rows.len()) as f32;
    Some(rows.map(|y| plane.data[y * plane.width..][columns.clone()].iter().sum::<f32>()).sum::<f32>() / n)
}

/// Moves and stretches the place until the drawn word fits as well as possible.
fn adjust(plane: &Plane, bitmap: &Bitmap, from: Hit) -> Hit {
    let measure = |h: &Hit| similarity_at(plane, bitmap, h);
    let mut best = Hit { similarity: measure(&from), ..from };
    let mut step = 1.0f32;
    while step > 0.1 {
        let before = best.similarity;
        for axis in 0..3 {
            for sign in [1.0, -1.0] {
                let mut h = best;
                match axis {
                    0 => h.x += sign * step * 0.5 * h.scale,
                    1 => h.y += sign * step * 0.5 * h.scale,
                    _ => {
                        // Stretched from its centre.
                        let k = 1.0 + sign * step * 1.5 / bitmap.width as f32;
                        h.x -= (k - 1.0) * h.scale * bitmap.width as f32 / 2.0;
                        h.y -= (k - 1.0) * h.scale * HEIGHT as f32 / 2.0;
                        h.scale *= k;
                    }
                }
                h.similarity = measure(&h);
                if h.similarity > best.similarity {
                    best = h;
                }
            }
        }
        if best.similarity - before < 0.003 {
            step *= 0.5;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use crate::font::tests::made_up;
    use super::*;

    /// A scene with some texture, like any wall.
    fn scene() -> Plane {
        let (width, height) = (960, 540);
        let shade = |i: usize| 120.0 + ((i % width / 48 * 7 + i / width / 48 * 13) % 5) as f32 * 8.0;
        Plane { width, height, data: (0..width * height).map(shade).collect() }
    }

    /// Writes a text at three pixels per font pixel, in the dark box the game draws behind names.
    fn write(plane: &mut Plane, font: &Font, text: &str, (x0, y0): (usize, usize), with_box: bool) {
        const SCALE: isize = 3;
        let bitmap = font.render(text).unwrap();
        let (w, h) = (bitmap.width as isize, HEIGHT as isize);
        for y in -SCALE..(h + 1) * SCALE {
            for x in -SCALE..(w + 1) * SCALE {
                let v = &mut plane.data[(y0 as isize + y) as usize * 960 + (x0 as isize + x) as usize];
                let (column, row) = (x.div_euclid(SCALE), y.div_euclid(SCALE));
                let inside = (0..w).contains(&column) && (0..h).contains(&row);
                if inside && bitmap.pixels[(row * w + column) as usize] {
                    *v = 235.0;
                } else if with_box {
                    *v *= 0.75;
                }
            }
        }
    }

    fn names(plane: &Plane, font: &Font) -> Vec<(String, Certainty)> {
        let mut list: Vec<_> = read(plane, font).into_iter().map(|r| (r.text, r.certainty)).collect();
        list.sort();
        list
    }

    #[test]
    fn reads_names_nobody_told_it() {
        let font = made_up();
        let mut plane = scene();
        write(&mut plane, &font, "Anna_77", (600, 100), true);
        write(&mut plane, &font, "Bruno", (430, 300), true);
        assert_eq!(names(&plane, &font), [("Anna_77".into(), Certainty::Alone), ("Bruno".into(), Certainty::Alone)]);
        assert!(names(&scene(), &font).is_empty());
    }

    #[test]
    fn a_rank_in_brackets_is_not_part_of_the_name() {
        let font = made_up();
        let mut plane = scene();
        write(&mut plane, &font, "[KNG] Anna_77", (500, 100), true);
        assert_eq!(names(&plane, &font), [("Anna_77".into(), Certainty::Alone)]);
    }

    #[test]
    fn notices_what_is_cut_and_what_has_no_box() {
        let font = made_up();
        let mut plane = scene();
        write(&mut plane, &font, "Christopher", (500, 100), true);
        // Something in front, in the middle of a letter.
        let edge = 500 + font.render("Christ").unwrap().width * 3 + 11;
        for y in 60..160 {
            plane.data[y * 960 + edge..][..200].fill(90.0);
        }
        write(&mut plane, &font, "Bruno", (430, 300), false);
        let list = names(&plane, &font);
        assert_eq!(list[0], ("Bruno".into(), Certainty::Unframed));
        assert!(list[1].0.starts_with("Christ") && list[1].1 == Certainty::Cut, "{list:?}");
    }

    #[test]
    fn the_extremes_of_each_square_are_right() {
        let (w, h) = (23, 17);
        let data: Vec<f32> = (0..w * h).map(|i| (i * 7919 % 101) as f32).collect();
        for size in [3, 5, 9] {
            let seen = slide(&data, w, h, size, f32::max);
            let r = size / 2;
            for (i, v) in seen.iter().enumerate() {
                let (x, y) = (i % w, i / w);
                let rows = y.saturating_sub(r)..=(y + r).min(h - 1);
                let square = rows.flat_map(|y| (x.saturating_sub(r)..=(x + r).min(w - 1)).map(move |x| (x, y)));
                assert_eq!(*v, square.map(|(x, y)| data[y * w + x]).fold(0.0, f32::max), "{size} at {x}, {y}");
            }
        }
    }
}
