//! Reads the names floating in a screenshot without knowing them beforehand.
//!
//! Letters are small bright pieces on something darker, all of the same height and one font pixel
//! apart. Pieces that could be letters are gathered into words, and each word is read by finding
//! the string of characters of the game's font that best explains its pixels.

use serde::{Deserialize, Serialize};

use crate::extremes::{darkest, lightest};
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
const MIN_INK: u8 = 14;
/// Positions tried per font pixel when reading.
const FINE: usize = 4;
/// Most a word can differ from the letters it is read as, per font pixel, to go on with it.
const MAX_COST: f32 = 0.12;
/// A reading that takes in another one and more is worth as much as it unless it fits this much
/// worse.
const CLOSE: f32 = 0.06;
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
        let pieces = pieces(ink, plane.width, largest);
        for row in words(&pieces, smallest, largest) {
            for (text, place) in read_word(plane, font, &row, smallest * 0.9, largest * 1.1) {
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
        let mut over = kept.iter().enumerate().filter(|(_, o)| overlaps(o)).map(|(i, _)| i);
        match (over.next(), over.next()) {
            (None, _) => kept.push(r),
            // The same place read at two sizes: the one that says more stays.
            (Some(i), None) if better(&r.place, &kept[i].place) => kept[i] = r,
            _ => {}
        }
    }
    // What was read in a smaller copy of the picture is placed again on the picture itself, which
    // is where everything else is measured.
    for r in &mut kept {
        if let Some(bitmap) = font.render(&r.text) {
            let fine = adjust(brightness, &bitmap, r.place);
            r.place = Hit { similarity: fine.similarity.max(r.place.similarity), ..fine };
        }
    }
    join_pieces(brightness, font, &mut kept);
    kept.retain_mut(|r| {
        let floats = font.render(&r.text).is_some_and(|bitmap| floats(brightness, font, &bitmap, &r.place));
        let certainty = floats.then(|| certainty(brightness, font, r)).flatten();
        certainty.inspect(|c| r.certainty = *c).is_some()
    });
    kept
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
    seen.then(|| plane.at(x as usize, y as usize))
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
    let side = |row: f32, inwards: f32| {
        let y = place.y + row * place.scale;
        // Where exactly it ends depends on how well the size of the text was measured.
        let seen = [0.2f32, 0.35, 0.5].map(|d| {
            let d = (d * place.scale).max(0.5);
            let columns = (0..(place.width + 2.0) as usize * 3).map(|i| (i as f32 + 0.5) / 3.0 - 1.0);
            let pairs = columns.filter_map(|c| {
                let x = place.x + c * place.scale;
                Some((pixel(plane, x, y + inwards * d)?, pixel(plane, x, y - inwards * d)?))
            });
            edge(pairs).unwrap_or(0.0)
        });
        seen.into_iter().fold(0.0, f32::max)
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

/// What is brighter than its surroundings and thinner than `size` pixels: 1 where there is ink.
fn ink(plane: &Plane, size: usize) -> Vec<u8> {
    let (w, h) = (plane.width, plane.height);
    // Without anything thinner than that, and what stands out from it.
    let mut tops = lightest(&darkest(&plane.data, w, h, size), w, h, size);
    tops.iter_mut().zip(&plane.data).for_each(|(t, v)| *t = v.saturating_sub(*t));
    let strongest = lightest(&tops, w, h, size * 2 + 1);
    tops.iter_mut().zip(&strongest).for_each(|(t, m)| *t = (*t >= MIN_INK && *t > *m / 2) as u8);
    tops
}

/// Groups of touching pixels with a size that could be that of a letter.
fn pieces(mut ink: Vec<u8>, w: usize, largest: f32) -> Vec<Piece> {
    let (max_w, max_h) = ((7.0 * largest) as usize, (9.0 * largest) as usize);
    let (mut list, mut stack) = (Vec::new(), Vec::new());
    let mut from = 0;
    // Most of the picture is blank: it is skipped eight pixels at a time.
    while let Some(blank) = ink[from..].chunks(8).position(|c| c.iter().any(|v| *v != 0)) {
        let start = from + blank * 8 + ink[from + blank * 8..].iter().position(|v| *v != 0).unwrap_or(0);
        from = start + 1;
        ink[start] = 0;
        stack.push(start);
        let mut piece = Piece { x0: start % w, y0: start / w, x1: start % w + 1, y1: start / w + 1 };
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            piece = piece.join(&Piece { x0: x, y0: y, x1: x + 1, y1: y + 1 });
            for ny in y.saturating_sub(1)..=y + 1 {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = ny * w + nx;
                    if j < ink.len() && ink[j] != 0 {
                        ink[j] = 0;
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

/// The pieces that are in a row and close together, as the letters of a word are, from left to
/// right.
fn words(pieces: &[Piece], smallest: f32, largest: f32) -> Vec<Vec<Piece>> {
    let mut order: Vec<&Piece> = pieces.iter().filter(|p| p.height() >= 4.4 * smallest).collect();
    order.sort_by_key(|p| p.x0);
    // Each row: all of it, its last piece and how many there are.
    let mut rows: Vec<(Piece, Piece, usize)> = Vec::new();
    let mut row_of = Vec::with_capacity(order.len());
    for p in &order {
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
        match rows.iter().rposition(fits) {
            Some(i) => {
                rows[i] = (rows[i].0.join(p), **p, rows[i].2 + 1);
                row_of.push(i);
            }
            None => {
                rows.push((**p, **p, 1));
                row_of.push(rows.len() - 1);
            }
        }
    }
    let plausible = |(whole, _, n): &(Piece, Piece, usize)| {
        *n >= 2 && (1.2..20.0).contains(&(whole.width() / whole.height()))
    };
    let mut words: Vec<Vec<Piece>> = rows.iter().map(|_| Vec::new()).collect();
    for (p, row) in order.into_iter().zip(row_of).filter(|(_, row)| plausible(&rows[*row])) {
        words[row].push(*p);
    }
    words.retain(|w| !w.is_empty());
    words
}

/// The rows of the font that a letter takes up, or several that touch: from the top one to the one
/// after the last. The most usual ones first.
const SHAPES: [(f32, f32); 6] = [(2.0, 7.0), (0.0, 7.0), (2.0, 8.0), (0.0, 8.0), (1.0, 7.0), (1.0, 8.0)];

/// Where the text of a row of pieces may be and how large: the ways of laying the lines of the
/// font over them that explain the most pieces. Something that is not a letter may have got among
/// them, so the row as a whole says little.
fn guesses(row: &[Piece], smallest: f32, largest: f32) -> Vec<Hit> {
    let mut guesses: Vec<(usize, Hit)> = Vec::new();
    let mut extents: Vec<(usize, usize)> = row.iter().map(|p| (p.y0, p.y1)).collect();
    extents.sort_unstable();
    extents.dedup();
    for shape in &SHAPES[..5] {
        for (y0, y1) in &extents {
            let scale = (y1 - y0) as f32 / (shape.1 - shape.0);
            let (by_pitch, sure) = pitch(row, scale).unwrap_or((scale, true));
            if !(smallest..=largest).contains(&scale) {
                continue;
            }
            for scale in [Some(scale).filter(|_| !sure), Some(by_pitch)].into_iter().flatten() {
                let top = (y0 + y1) as f32 / 2.0 - (shape.0 + shape.1) / 2.0 * scale;
                let slack = (0.25 * scale).max(1.0);
                // Large letters do not touch each other: a wider piece is something else.
                let fits = |p: &&Piece| {
                    let at = |edge: usize, line: f32| (edge as f32 - (top + line * scale)).abs() <= slack;
                    let one_letter = scale < 2.0 || p.width() <= 6.6 * scale;
                    one_letter && SHAPES.iter().any(|(first, after)| at(p.y0, *first) && at(p.y1, *after))
                };
                let (Some(start), Some(end)) = (row.iter().find(fits), row.iter().rfind(fits)) else { continue };
                let guess = (row.iter().filter(fits).count(), guess(start.x0, end.x1, top, scale));
                if guess.0 >= 2 && !guesses.iter().any(|g| alike(&g.1, &guess.1)) {
                    guesses.push(guess);
                }
            }
        }
    }
    let most = guesses.iter().map(|g| g.0).max().unwrap_or(0);
    let mut guesses: Vec<Hit> = guesses.into_iter().filter(|g| g.0 == most).map(|g| g.1).collect();
    // Letters that came out in bits, or that touch, say little one by one: the row as a whole is
    // tried too.
    let whole = row.iter().fold(row[0], |whole, p| whole.join(p));
    for shape in &SHAPES[..5] {
        let scale = whole.height() / (shape.1 - shape.0);
        let guess = guess(whole.x0, whole.x1, whole.y0 as f32 - shape.0 * scale, scale);
        if (smallest..=largest).contains(&scale) && !guesses.iter().any(|g| alike(g, &guess)) {
            guesses.push(guess);
        }
    }
    guesses
}

/// Whether a reading is worth more than another one of the same place: it fits better, or nearly
/// as well and it takes in all of the other one and more.
fn better(a: &Hit, than: &Hit) -> bool {
    let b = than;
    let ends = |h: &Hit| (h.x, h.x + h.width * h.scale);
    let ((a0, a1), (b0, b1)) = (ends(a), ends(b));
    let slack = a.scale.max(b.scale);
    let longer = |(l0, l1): (f32, f32), (s0, s1): (f32, f32)| {
        l0 <= s0 + slack && l1 >= s1 - slack && (l1 - l0) - (s1 - s0) >= 3.0 * slack
    };
    if longer((a0, a1), (b0, b1)) && a.similarity >= THRESHOLD {
        a.similarity > b.similarity - CLOSE
    } else if longer((b0, b1), (a0, a1)) && b.similarity >= THRESHOLD {
        a.similarity > b.similarity + CLOSE
    } else {
        a.similarity > b.similarity
    }
}

fn guess(x0: usize, x1: usize, top: f32, scale: f32) -> Hit {
    Hit { similarity: 0.0, x: x0 as f32, y: top, scale, width: (x1 - x0) as f32 / scale }
}

/// Whether two guesses are so close that trying both would give the same.
fn alike(a: &Hit, b: &Hit) -> bool {
    let near = |one: f32, other: f32| (one - other).abs() < 0.3 * a.scale;
    let same_size = (a.scale / b.scale - 1.0).abs() < 0.03;
    same_size && near(a.y, b.y) && near(a.x, b.x) && near(a.width * a.scale, b.width * b.scale)
}

/// The size of the letters going by how far apart they start, which says more than their height
/// when they are small: most are five pixels wide and leave one in between. With whether there
/// are enough of them to be sure; `None` if that tells nothing around that size.
fn pitch(row: &[Piece], scale: f32) -> Option<(f32, bool)> {
    let usual = 6.0 * scale;
    let apart = row.windows(2).map(|p| (p[1].x0 - p[0].x0) as f32).filter(|d| (d / usual - 1.0).abs() <= 0.2);
    let mut apart: Vec<f32> = apart.collect();
    apart.sort_by(f32::total_cmp);
    let middle = *apart.get(apart.len() / 2)?;
    apart.retain(|d| (d - middle).abs() <= (0.06 * middle).max(1.0));
    (apart.len() >= 2).then(|| (apart.iter().sum::<f32>() / apart.len() as f32 / 6.0, apart.len() >= 3))
}

/// What it costs to explain each column of a word, a quarter of a font pixel apart, with nothing
/// or with each of the columns the font can draw. The brightness of every font pixel goes from 0,
/// its background, to 1, its letters.
struct Grid {
    columns: usize,
    blank: Vec<f32>,
    /// `columns` costs per drawing.
    costs: Vec<f32>,
}

impl Grid {
    /// What that drawing costs at each column.
    fn drawing(&self, drawing: u8) -> &[f32] {
        &self.costs[drawing as usize * self.columns..][..self.columns]
    }

    /// What a character costs starting at each column from that one on, into `costs`.
    fn character(&self, c: char, drawing: &[u8], from: usize, costs: &mut [f32]) {
        costs.copy_from_slice(&self.drawing(drawing[0])[from..][..costs.len()]);
        for (x, d) in drawing.iter().enumerate().skip(1) {
            let further = &self.drawing(*d)[from + x * FINE..][..costs.len()];
            costs.iter_mut().zip(further).for_each(|(sum, cost)| *sum += *cost);
        }
        // Names are what is looked for: anything else has to fit clearly better.
        let other = if is_name(c) { 0.0 } else { 0.4 };
        costs.iter_mut().for_each(|sum| *sum += other);
    }
}

fn read_word(plane: &Plane, font: &Font, row: &[Piece], smallest: f32, largest: f32) -> Vec<(String, Hit)> {
    let mut best: Option<(String, Hit)> = None;
    for from in guesses(row, smallest, largest) {
        let Some((text, place)) = settle(plane, font, from) else { continue };
        if best.as_ref().is_none_or(|b| better(&place, &b.1)) {
            best = Some((text, place));
        }
    }
    let Some((text, place)) = best.filter(|b| b.1.similarity >= 0.6) else { return Vec::new() };
    // Names can come after a rank in brackets: each part is read on its own.
    let mut parts: Vec<&str> = text.split(|c| !is_name(c)).filter(|p| p.len() >= 2).collect();
    parts.reverse();
    parts.sort_by_key(|p| std::cmp::Reverse(p.len()));
    let mut names = Vec::new();
    for part in parts.into_iter().take(2) {
        let before = font.render(&text[..part.as_ptr() as usize - text.as_ptr() as usize]).map_or(0, |b| b.width + 1);
        let Some(bitmap) = font.render(part) else { continue };
        let cut = Hit { x: place.x + before as f32 * place.scale, width: bitmap.width as f32, ..place };
        let (text, place) = extend(plane, font, part.to_string(), adjust(plane, &bitmap, cut));
        if (MIN_LETTERS..=MAX_LETTERS).contains(&text.len()) && place.similarity >= THRESHOLD {
            names.push((text, place));
        }
    }
    names
}

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Reads the place and corrects its position and its size until nothing changes.
fn settle(plane: &Plane, font: &Font, mut place: Hit) -> Option<(String, Hit)> {
    let mut text = String::new();
    for _ in 0..3 {
        let Some((read, offset, cost)) = decode(plane, font, &place) else { break };
        if cost > MAX_COST || read == text {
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
    (light - dark >= MIN_INK as f32).then_some((light, dark))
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
/// left edge and how much each font pixel differs on average. `None` if nothing explains them well
/// enough.
fn decode(plane: &Plane, font: &Font, place: &Hit) -> Option<(String, f32, f32)> {
    let grid = Grid::new(plane, font, place)?;
    let columns = grid.columns;
    // The cheapest character of each width from each column on: all that matters to go on.
    let room = |width: usize| (columns + 1).checked_sub((width + 1) * FINE).filter(|n| *n > 0);
    let mut cheapest = vec![f32::INFINITY; (HEIGHT + 1) * columns];
    let mut widths = [false; HEIGHT + 1];
    let mut costs = vec![0.0; columns];
    for (c, drawing) in font.columns() {
        let Some(n) = room(drawing.len()) else { continue };
        grid.character(c, drawing, 0, &mut costs[..n]);
        for (least, cost) in cheapest[drawing.len() * columns..][..n].iter_mut().zip(&costs) {
            if *cost < *least {
                *least = *cost;
            }
        }
        widths[drawing.len()] = true;
    }
    // Best way of explaining everything up to each column: its cost, the previous column and the
    // width of the character in between.
    let mut best: Vec<(f32, u32, u8)> = vec![(f32::INFINITY, 0, 0); columns + 1];
    let blank = |k: usize| grid.blank.get(k).copied().unwrap_or(0.0);
    let before = FINE; // the grid starts one font pixel to the left
    for start in before - FINE / 2..=before + FINE / 2 {
        best[start] = (blank(start.saturating_sub(FINE)), 0, 0);
    }
    // No explanation that costs more than this is of any use, and costs only grow.
    let most = MAX_COST * (HEIGHT + 1) as f32 * columns as f32 / FINE as f32;
    let longest = (widths.iter().rposition(|w| *w).unwrap_or(0) + 1) * FINE + 1;
    let end = columns - FINE;
    for k in before - FINE / 2..end {
        // Every explanation goes through one of the columns right before this one.
        if k % FINE == 0 && k >= before + longest && best[k - longest..k].iter().all(|b| b.0 > most) {
            return None;
        }
        let cost = best[k].0;
        if cost > most {
            continue;
        }
        for width in (0..=HEIGHT).filter(|w| widths[*w]) {
            let next = k + (width + 1) * FINE;
            if next > columns {
                break;
            }
            let sum = cost + blank(next - FINE) + cheapest[width * columns + k];
            // The size is not exact: each letter may be a quarter of a pixel off.
            for (to, extra) in [(next, 0.0), (next - 1, 0.6), (next + 1, 0.6)] {
                if to <= columns && sum + extra < best[to].0 {
                    best[to] = (sum + extra, k as u32, width as u8);
                }
            }
        }
    }
    // The word ends around its right edge, with one blank column more.
    let edge = before + ((place.width + 1.0) * FINE as f32).round() as usize;
    let mut at = (edge.saturating_sub(FINE)..=(edge + FINE).min(columns))
        .filter(|k| best[*k].0.is_finite())
        .min_by(|a, b| best[*a].0.total_cmp(&best[*b].0))?;
    let total = best[at].0;
    let end = at;
    let mut text = Vec::new();
    while best[at].2 != 0 {
        // Which character of that width it was is only worked out for the ones that are left.
        let (from, width) = (best[at].1 as usize, best[at].2 as usize);
        let mut cheapest = (f32::INFINITY, '\0');
        for (c, drawing) in font.columns().filter(|(_, drawing)| drawing.len() == width) {
            let mut cost = [0.0];
            grid.character(c, drawing, from, &mut cost);
            if cost[0] < cheapest.0 {
                cheapest = (cost[0], c);
            }
        }
        text.push(cheapest.1);
        at = from;
    }
    text.reverse();
    let cells = (end - at) as f32 / FINE as f32 * (HEIGHT + 1) as f32;
    Some((text.into_iter().collect(), (at as f32 - before as f32) / FINE as f32, total / cells.max(1.0)))
}

impl Grid {
    fn new(plane: &Plane, font: &Font, place: &Hit) -> Option<Grid> {
        const ROWS: usize = HEIGHT + 1;
        let columns = ((place.width + 4.0) * FINE as f32).ceil() as usize;
        // The pixels in the middle of each font pixel, down and across.
        let down = |y: usize| middle(place.y + y as f32 * place.scale, place.scale, plane.height);
        let rows: Vec<_> = (0..ROWS).map(down).collect::<Option<_>>()?;
        let left = |k: usize| place.x + (k as f32 / FINE as f32 - 1.0) * place.scale;
        let across = |k: usize| middle(left(k), place.scale, plane.width);
        let spans: Vec<_> = (0..columns).map(across).collect::<Option<_>>()?;
        let (left, right) = (spans[0].start, spans[columns - 1].end);
        // Row by row of the font: the sum of every stretch comes from the running sums.
        let mut values = vec![0.0f32; columns * ROWS];
        let mut running = vec![0u32; right - left + 1];
        for (y, row) in rows.iter().enumerate() {
            running.fill(0);
            for line in row.clone() {
                let pixels = &plane.data[line * plane.width..][left..right];
                running[1..].iter_mut().zip(pixels).for_each(|(sum, p)| *sum += *p as u32);
            }
            let mut total = 0;
            for sum in &mut running[1..] {
                total += *sum;
                *sum = total;
            }
            for (k, span) in spans.iter().enumerate() {
                let sum = running[span.end - left] - running[span.start - left];
                values[k * ROWS + y] = sum as f32 / (span.len() * row.len()) as f32;
            }
        }
        let mut sorted = values.clone();
        let (dark, light) = (sorted.len() * 3 / 10, sorted.len() * 93 / 100);
        let dark = *sorted.select_nth_unstable_by(dark, f32::total_cmp).1;
        let light = *sorted.select_nth_unstable_by(light, f32::total_cmp).1;
        if light - dark < MIN_INK as f32 {
            return None;
        }
        values.iter_mut().for_each(|v| *v = ((*v - dark) / (light - dark)).clamp(-0.5, 1.3));

        let drawings = font.drawings();
        let mut grid = Grid { columns, blank: Vec::with_capacity(columns), costs: vec![0.0; columns * drawings.len()] };
        for (k, column) in values.chunks_exact(ROWS).enumerate() {
            // Painting a pixel changes its cost from v² to (v - 1)². Kept in two halves of four
            // rows, the cost of any drawing is a couple of sums.
            let half = |first: usize| -> [f32; 16] {
                std::array::from_fn(|drawing| {
                    (0..4).filter(|y| drawing >> y & 1 == 1).map(|y| 1.0 - 2.0 * column[first + y]).sum()
                })
            };
            let (blank, upper, lower) = (column.iter().map(|v| v * v).sum::<f32>(), half(0), half(4));
            grid.blank.push(blank);
            for (d, drawing) in drawings.iter().enumerate() {
                grid.costs[d * columns + k] = blank + upper[(drawing & 15) as usize] + lower[(drawing >> 4) as usize];
            }
        }
        Some(grid)
    }
}

/// The pixels in the middle of a font pixel that starts at `v`. `None` if it is outside.
fn middle(v: f32, side: f32, to: usize) -> Option<std::ops::Range<usize>> {
    let a = (v + side * 0.2).round();
    let b = (v + side * 0.8).round().max(a + 1.0);
    (a >= 0.0 && b <= to as f32).then_some(a as usize..b as usize)
}

/// Mean brightness of the middle of a font pixel.
fn cell(plane: &Plane, x: f32, y: f32, side: f32) -> Option<f32> {
    let (columns, rows) = (middle(x, side, plane.width)?, middle(y, side, plane.height)?);
    let n = (columns.len() * rows.len()) as f32;
    Some(rows.map(|y| plane.sum(y, columns.clone())).sum::<f32>() / n)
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
        let shade = |i: usize| 120 + ((i % width / 48 * 7 + i / width / 48 * 13) % 5) as u8 * 8;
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
                    *v = 235;
                } else if with_box {
                    *v = (*v as f32 * 0.75) as u8;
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
    fn something_beside_a_name_does_not_spoil_it() {
        let font = made_up();
        let mut plane = scene();
        write(&mut plane, &font, "Anna_77", (500, 100), true);
        // A bright post right before it, taller than the letters: one more piece in the row.
        for y in 88..131 {
            plane.data[y * 960 + 478..][..9].fill(235);
        }
        assert_eq!(names(&plane, &font)[0].0, "Anna_77");
    }

    #[test]
    fn the_rows_of_the_font_are_laid_over_the_letters() {
        // Five letters of five rows at 3 pixels each, 18 apart, and something taller before them.
        let piece = |x0: usize, y0: usize, y1: usize| Piece { x0, y0, x1: x0 + 15, y1 };
        let letters = (0..5).map(|i| piece(100 + 18 * i, 206, 221));
        let row: Vec<Piece> = std::iter::once(piece(70, 196, 226)).chain(letters).collect();
        let first = guesses(&row, 1.8, 4.84)[0];
        assert_eq!((first.x, first.y, first.scale, first.width), (100.0, 200.0, 3.0, 29.0), "without the outsider");
        // How far apart the letters start says their size better than their height does.
        assert_eq!(pitch(&row[1..], 2.6), Some((3.0, true)));
        assert_eq!(pitch(&row[1..], 1.5), None, "nothing is that far apart");
    }

    #[test]
    fn a_longer_reading_that_fits_nearly_as_well_is_worth_more() {
        let reading = |x: f32, width: f32, similarity: f32| Hit { similarity, x, y: 50.0, scale: 3.0, width };
        let (whole, part) = (reading(100.0, 41.0, 0.86), reading(118.0, 35.0, 0.90));
        assert!(better(&whole, &part) && !better(&part, &whole));
        let poor = reading(100.0, 41.0, 0.80);
        assert!(!better(&poor, &part) && better(&part, &poor), "not if it fits much worse");
        let elsewhere = reading(400.0, 60.0, 0.86);
        assert!(!better(&elsewhere, &part), "nor if it is not the same text");
    }

    #[test]
    fn notices_what_is_cut_and_what_has_no_box() {
        let font = made_up();
        let mut plane = scene();
        write(&mut plane, &font, "Christopher", (500, 100), true);
        // Something in front, in the middle of a letter.
        let edge = 500 + font.render("Christ").unwrap().width * 3 + 11;
        for y in 60..160 {
            plane.data[y * 960 + edge..][..200].fill(90);
        }
        write(&mut plane, &font, "Bruno", (430, 300), false);
        let list = names(&plane, &font);
        assert_eq!(list[0], ("Bruno".into(), Certainty::Unframed));
        assert!(list[1].0.starts_with("Christ") && list[1].1 == Certainty::Cut, "{list:?}");
    }
}
