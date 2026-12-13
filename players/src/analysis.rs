//! Looks at the screenshots and notes down the names in them. Can be used from several threads.

use std::path::Path;

use crate::album::NameTag;
use crate::font::Font;
use crate::game_files::GameFiles;
use crate::picture::Picture;
use crate::reader;

/// Everything needed to recognize players.
pub struct Analyzer {
    font: Option<Font>,
}

impl Analyzer {
    /// Takes the font from what Minecraft has stored.
    pub fn prepare(game_files: &GameFiles) -> Analyzer {
        Analyzer { font: Font::from_game(&game_files.jars) }
    }

    /// Without the game's font names cannot be read.
    pub fn can_read(&self) -> bool {
        self.font.is_some()
    }

    /// The font of the game, which also says how much room a name takes.
    pub fn font(&self) -> Option<&Font> {
        self.font.as_ref()
    }

    /// The names floating in the screenshot of that file, each with its place.
    pub fn look(&self, path: &Path) -> Vec<NameTag> {
        let (Some(font), Some(picture)) = (&self.font, Picture::open(path)) else { return Vec::new() };
        let views = [&picture.brightness(), &picture.whiteness()];
        reader::read(&views, font).into_iter().map(NameTag::from).collect()
    }
}
