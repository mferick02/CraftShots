//! Looks at the screenshots and notes down who is in them. Can be used from several threads.

use std::path::Path;

use crate::album::{Job, NameTag, Outcome};
use crate::font::Font;
use crate::game_files::GameFiles;
use crate::nametag::Searcher;
use crate::picture::Picture;
use crate::reader::{self, Reading};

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

    /// Carries out a job with the screenshot in that file.
    pub fn look(&self, path: &Path, job: Job) -> Outcome {
        let mut outcome = Outcome { job, ..Outcome::default() };
        if let (Some(font), Some(picture)) = (&self.font, Picture::open(path)) {
            fill(&mut outcome, font, &picture);
        }
        outcome
    }
}

fn fill(outcome: &mut Outcome, font: &Font, picture: &Picture) {
    let tag = |r: Reading, searched: bool| NameTag { text: r.text, certainty: r.certainty, place: r.place, searched };
    let brightness = picture.brightness();
    if outcome.job.read {
        let readings = reader::read(&brightness, font);
        outcome.names.extend(readings.into_iter().map(|r| tag(r, false)));
    }
    if outcome.job.names.is_empty() {
        return;
    }
    let mut searcher = Searcher::new(picture);
    for name in &outcome.job.names {
        let hits = searcher.above_heads(font, name);
        let readings = hits.into_iter().filter_map(|place| reader::judge(&brightness, font, name, place));
        outcome.names.extend(readings.map(|r| tag(r, true)));
    }
}
