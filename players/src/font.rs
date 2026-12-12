//! Minecraft's font. It does not come with the app: it is read from the installed game.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

const PATH_IN_JAR: &str = "assets/minecraft/textures/font/ascii.png";
/// Height of a letter, in its own pixels.
pub const HEIGHT: usize = 8;

/// The drawing of each character, by rows: bit 0 is the pixel on the left.
pub struct Font {
    glyphs: [[u8; HEIGHT]; 128],
    widths: [u8; 128],
    /// Every different column there is in the drawings: bit 0 is the pixel at the top.
    drawings: Vec<u8>,
    /// Each character as a row of those columns, by their position in `drawings`.
    columns: Vec<(char, Vec<u8>)>,
}

/// A drawn text, one value per pixel.
#[derive(Clone)]
pub struct Bitmap {
    pub width: usize,
    pub pixels: Vec<bool>,
}

impl Font {
    /// The font of the first installed game that has it.
    pub fn from_game(jars: &[PathBuf]) -> Option<Font> {
        jars.iter().find_map(|jar| Font::from_jar(jar))
    }

    fn from_jar(jar: &Path) -> Option<Font> {
        let mut zip = zip::ZipArchive::new(File::open(jar).ok()?).ok()?;
        let mut png = Vec::new();
        zip.by_name(PATH_IN_JAR).ok()?.read_to_end(&mut png).ok()?;
        Font::from_png(&png)
    }

    /// From the sheet of 16 × 16 characters that comes with the game.
    pub fn from_png(png: &[u8]) -> Option<Font> {
        let sheet = image::load_from_memory(png).ok()?.into_rgba8();
        let cell = sheet.width() as usize / 16;
        if cell < HEIGHT || sheet.height() != sheet.width() {
            return None;
        }
        // A resource pack may have it larger: the centre of each pixel is looked at.
        let step = cell / HEIGHT;
        let mut font = Font { glyphs: [[0; HEIGHT]; 128], widths: [0; 128], drawings: Vec::new(), columns: Vec::new() };
        for c in 33..127 {
            let (cx, cy) = ((c % 16) * cell, (c / 16) * cell);
            for y in 0..HEIGHT {
                for x in 0..HEIGHT {
                    let (px, py) = (cx + x * step + step / 2, cy + y * step + step / 2);
                    if sheet.get_pixel(px as u32, py as u32)[3] > 127 {
                        font.glyphs[c][y] |= 1 << x;
                        font.widths[c] = font.widths[c].max(x as u8 + 1);
                    }
                }
            }
        }
        font.widths[b' ' as usize] = 3;
        font.split_in_columns();
        Some(font)
    }

    fn split_in_columns(&mut self) {
        let column = |glyph: &[u8; HEIGHT], x: usize| -> u8 {
            glyph.iter().enumerate().map(|(y, row)| (row >> x & 1) << y).sum()
        };
        let glyphs: Vec<(char, Vec<u8>)> =
            self.glyphs().map(|(c, glyph, width)| (c, (0..width).map(|x| column(glyph, x)).collect())).collect();
        let mut drawings: Vec<u8> = glyphs.iter().flat_map(|(_, columns)| columns.iter().copied()).collect();
        drawings.sort_unstable();
        drawings.dedup();
        let position = |d: &u8| drawings.binary_search(d).unwrap_or(0) as u8;
        self.columns = glyphs.iter().map(|(c, columns)| (*c, columns.iter().map(position).collect())).collect();
        self.drawings = drawings;
    }

    /// Every different column in the font: bit 0 is the pixel at the top.
    pub fn drawings(&self) -> &[u8] {
        &self.drawings
    }

    /// Every character as its columns, each one by its position in [`Font::drawings`].
    pub fn columns(&self) -> impl Iterator<Item = (char, &[u8])> {
        self.columns.iter().map(|(c, drawing)| (*c, drawing.as_slice()))
    }

    /// Every character, with its rows and its width.
    pub fn glyphs(&self) -> impl Iterator<Item = (char, &[u8; HEIGHT], usize)> {
        let glyph = |c: char| (c, &self.glyphs[c as usize], self.widths[c as usize] as usize);
        (33..127u8).map(char::from).map(glyph).filter(|g| g.2 > 0)
    }

    /// How many pixels of the font a text takes, up to where the next letter would start. `None` if
    /// some character is not in the font.
    pub fn advance(&self, text: &str) -> Option<usize> {
        let step = |c: char| self.widths.get(c as usize).filter(|width| **width > 0).map(|w| *w as usize + 1);
        text.chars().map(step).sum()
    }

    /// Writes a text on one line. `None` if some character is not in the font.
    pub fn render(&self, text: &str) -> Option<Bitmap> {
        let characters: Vec<usize> = text.chars().map(|c| c as usize).collect();
        if characters.is_empty() || characters.iter().any(|&c| c >= 128 || self.widths[c] == 0) {
            return None;
        }
        let width = characters.iter().map(|&c| self.widths[c] as usize + 1).sum::<usize>() - 1;
        let mut pixels = vec![false; width * HEIGHT];
        let mut x0 = 0;
        for c in characters {
            for (y, row) in self.glyphs[c].iter().enumerate() {
                for x in (0..HEIGHT).filter(|x| row >> x & 1 == 1) {
                    pixels[y * width + x0 + x] = true;
                }
            }
            x0 += self.widths[c] as usize + 1;
        }
        Some(Bitmap { width, pixels })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A made-up font for the tests: each character is a different 5 × 7 drawing.
    pub fn made_up() -> Font {
        let mut font = Font { glyphs: [[0; HEIGHT]; 128], widths: [0; 128], drawings: Vec::new(), columns: Vec::new() };
        for c in 33..127usize {
            let mut random = (c as u32).wrapping_mul(2_654_435_761);
            for y in 0..7 {
                random ^= random << 13;
                random ^= random >> 17;
                random ^= random << 5;
                font.glyphs[c][y] = (random >> 8) as u8 & 0b11111;
            }
            font.glyphs[c][0] |= 0b10001;
            font.widths[c] = 5;
        }
        font.widths[b' ' as usize] = 3;
        font.split_in_columns();
        font
    }

    #[test]
    fn a_text_is_as_wide_as_its_letters() {
        let font = made_up();
        let d = font.render("ab").unwrap();
        assert_eq!((d.width, d.pixels.len()), (11, 88));
        assert!((0..HEIGHT).all(|y| !d.pixels[y * 11 + 5]), "there is a gap between letters");
        assert!(font.render("ñ").is_none());
        assert!(font.render("").is_none());
        assert_eq!((font.advance("ab"), font.advance(""), font.advance("ñ")), (Some(12), Some(0), None));
    }
}
