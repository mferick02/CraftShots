//! Puts together what was read in all the screenshots: which players there are, in which
//! screenshots, and where in each of them.
//!
//! A single reading can be wrong or cut by something in front. What makes it trustworthy is the
//! rest: the names read nearby in time, the game logs and how often each one shows up.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, SystemTime};

use crate::album::{Album, Area, NameTag, ScanRecord};
use crate::font::{Font, HEIGHT};
use crate::logs::KnownPlayers;
use crate::reader::Certainty;

/// Two screenshots further apart than this belong to different sessions.
const SESSION_GAP: Duration = Duration::from_secs(30 * 60);
/// Least similarity of a name to believe in it without any other clue, if it is in the logs, and
/// if it lacks its box but it was already read somewhere else.
const CLEAR: f32 = 0.80;
const CLEAR_IN_LOGS: f32 = 0.85;
const CLEAR_WITHOUT_BOX: f32 = 0.82;
/// Letters lower than this many pixels are so few pixels that another word may fit them as well:
/// they have to fit this well and to be this many.
const SMALL: f32 = 10.0;
const CLEAR_IF_SMALL: f32 = 0.90;
const SMALL_NAME: usize = 5;
/// Read like this, a name is not mistaken for another one that looks alike.
const UNMISTAKABLE: f32 = 0.95;
/// The least a wrong letter takes away from how well its own place fits.
const WRONG_LETTER: f32 = 0.25;
/// A name read in as many screenshots is not a mistake.
const ESTABLISHED: usize = 5;
/// Someone in so many more screenshots than another name may be behind it even on another day.
const FAR_MORE_FREQUENT: usize = 20;
/// The least letters that tell who of those the game told about it is: with the box of a name
/// around them and without it.
const TELLING: usize = 4;
const TELLING_WITHOUT_BOX: usize = 5;
/// And of those any log tells about, on any day: a name nearly whole, or a piece this long.
const WHOLE: usize = 6;
const LONG_PIECE: usize = 7;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    pub name: String,
    pub screenshots: BTreeSet<String>,
}

/// A name that was read in a screenshot and says who is in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub player: String,
    /// Where the whole name is, in pixels of the screenshot, even if only a part of it was read:
    /// it may go under whatever covers it, or past the edge of the screenshot.
    pub area: Area,
}

/// Every player detected, from the one in the most screenshots to the one in the fewest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Registry {
    pub players: Vec<Player>,
    /// Names the user hid.
    pub hidden: Vec<String>,
    /// By screenshot.
    marks: HashMap<String, Vec<Mark>>,
}

/// Who a reading can be, with everything that is known.
struct Resolver<'a> {
    known: &'a KnownPlayers,
    /// The screenshots where each name was read without doubt.
    traces: HashMap<&'a str, HashSet<&'a str>>,
    /// The same names, by session.
    by_session: HashMap<usize, BTreeSet<&'a str>>,
    /// Those that are probably part of a longer one: nothing is joined to them.
    pieces: HashSet<&'a str>,
    /// The names in the logs that have each run of three letters.
    with_letters: HashMap<&'a [u8], Vec<&'a str>>,
}

impl Registry {
    /// `screenshots` are the ones that exist now, with the time each one was taken. With the font
    /// of the game, the place of a name that was only read in part is worked out in full.
    pub fn build(
        album: &Album,
        known: &KnownPlayers,
        screenshots: &[(&str, SystemTime)],
        font: Option<&Font>,
    ) -> Registry {
        let sessions = sessions(screenshots);
        let scans = || screenshots.iter().filter_map(|(name, _)| album.screenshots.get_key_value(*name));
        let resolver = Resolver::new(album, known, &sessions, scans());

        let mut drafts: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        let mut marks: HashMap<String, Vec<Mark>> = HashMap::new();
        for (screenshot, scan) in scans() {
            // Each mark with how much was read of it: of two parts of one name, the longer stays.
            let mut found: Vec<(Mark, (usize, f32))> = Vec::new();
            for tag in &scan.names {
                let Some(name) = resolver.resolve(tag, screenshot, sessions[screenshot.as_str()]) else { continue };
                if album.corrections.get(name).is_some_and(|c| c.not_in.contains(screenshot)) {
                    continue;
                }
                drafts.entry(name).or_default().insert(screenshot);
                let area = font.and_then(|font| whole(tag, name, font)).unwrap_or(tag.area);
                let (mark, read) = (Mark { player: name.into(), area }, (tag.text.len(), tag.similarity));
                match found.iter_mut().find(|(m, _)| m.player == mark.player && m.area.overlaps(&mark.area)) {
                    Some(same) if read > same.1 => *same = (mark, read),
                    Some(_) => {}
                    None => found.push((mark, read)),
                }
            }
            if !found.is_empty() {
                marks.insert(screenshot.clone(), found.into_iter().map(|(mark, _)| mark).collect());
            }
        }
        let player = |(name, screenshots): (&str, BTreeSet<&str>)| {
            Player { name: name.into(), screenshots: screenshots.into_iter().map(str::to_string).collect() }
        };
        let mut players: Vec<Player> = drafts.into_iter().map(player).collect();
        players.sort_by_cached_key(|p| (Reverse(p.screenshots.len()), p.name.to_lowercase()));
        let hidden = album.corrections.iter().filter(|(_, c)| c.hidden).map(|(n, _)| n.clone()).collect();
        Registry { players, hidden, marks }
    }

    pub fn player(&self, name: &str) -> Option<&Player> {
        self.players.iter().find(|p| p.name == name)
    }

    /// The names read in that screenshot that say who is in it, each with its place.
    pub fn marks(&self, screenshot: &str) -> &[Mark] {
        self.marks.get(screenshot).map(Vec::as_slice).unwrap_or_default()
    }
}

impl<'a> Resolver<'a> {
    fn new(
        album: &'a Album,
        known: &'a KnownPlayers,
        sessions: &HashMap<&str, usize>,
        scans: impl Iterator<Item = (&'a String, &'a ScanRecord)>,
    ) -> Resolver<'a> {
        let mut r = Resolver {
            known,
            traces: HashMap::new(),
            by_session: HashMap::new(),
            pieces: HashSet::new(),
            with_letters: HashMap::new(),
        };
        for name in &known.players {
            for letters in name.as_bytes().windows(3) {
                r.with_letters.entry(letters).or_default().push(name);
            }
        }
        let scans: Vec<_> = scans.collect();
        for (screenshot, scan) in &scans {
            for tag in scan.names.iter().filter(|t| speaks_for_itself(t, known) && !is_hidden(album, &t.text)) {
                r.traces.entry(&tag.text).or_default().insert(screenshot);
            }
        }
        let is_piece = |name: &&str| {
            let whole = |n: &&str| n.len() > name.len() && n.contains(*name) && r.times(n) >= r.times(name);
            r.times(name) < ESTABLISHED && r.traces.keys().any(whole)
        };
        r.pieces = r.traces.keys().copied().filter(is_piece).collect();
        // Once a name is known, a worse reading is enough to tell who was around.
        for (screenshot, scan) in &scans {
            for tag in scan.names.iter().filter(|t| t.similarity >= CLEAR) {
                if let Some((name, _)) = r.traces.get_key_value(tag.text.as_str()) {
                    r.by_session.entry(sessions[screenshot.as_str()]).or_default().insert(name);
                }
            }
        }
        r
    }

    fn times(&self, name: &str) -> usize {
        self.traces.get(name).map_or(0, HashSet::len)
    }

    /// The player whose name is that one, or `None` if it cannot be told.
    fn resolve(&self, tag: &'a NameTag, screenshot: &str, session: usize) -> Option<&'a str> {
        let (text, similarity) = (tag.text.as_str(), tag.similarity);
        let own = self.times(text);
        let itself = (own > 0).then_some(text);
        let unframed = tag.certainty == Certainty::Unframed;
        if unframed && similarity < CLEAR_WITHOUT_BOX {
            return None;
        }
        if own >= ESTABLISHED || own > 0 && self.known.players.contains(text) {
            return itself;
        }
        // In how many other screenshots it was read clearly like that, if it was in any.
        let read = (own > 0).then(|| own - speaks_for_itself(tag, self.known) as usize);
        let told = self.told_about(tag, read, screenshot);
        // Without its box nothing proves that it is a name: it has to have been read somewhere
        // else, or to be the name of someone the game told about right then.
        if unframed && own == 0 {
            return told.and_then(|(_, name)| name);
        }
        // Nobody fits who has more letters wrong than someone the game told about right then.
        let fits = |name: &'a str| {
            let wrong = self.confusion(tag, own, name)?;
            told.is_none_or(|(fewest, _)| wrong <= fewest).then_some(wrong)
        };
        let around = self.by_session.get(&session).into_iter().flatten().copied();
        let nearby = around.filter_map(|name| Some((fits(name)?, Reverse(self.times(name)), name)));
        if let Some((.., name)) = nearby.min() {
            return Some(name);
        }
        if let Some((_, Some(name))) = told {
            return Some(name);
        }
        // On another day it has to be a long part of the name or someone who is always there, and
        // there must be no other like it.
        let elsewhere = self.traces.keys().filter_map(|name| {
            let times = self.times(name);
            let wrong = fits(name)?;
            // A piece that is cut is of something longer.
            let long = text.len() >= if tag.certainty == Certainty::Cut { 5 } else { 6 };
            (times >= own.max(1) * FAR_MORE_FREQUENT || wrong == 0 && long).then_some((times, *name))
        });
        let mut elsewhere: Vec<_> = elsewhere.collect();
        elsewhere.sort_unstable_by(|a, b| b.cmp(a));
        match elsewhere[..] {
            [(_, name)] => Some(name),
            [(times, name), (others, _), ..] if times >= others * ESTABLISHED => Some(name),
            // A cut name that was only read in full once was most likely cut that time too.
            _ => self.in_some_log(tag, read).or(itself.filter(|_| tag.certainty != Certainty::Cut || own >= 2)),
        }
    }

    /// Who of those the game told about while that screenshot was taken has what was read as all
    /// or part of their name, and with how many letters wrong. Nobody if several are as like it.
    fn told_about(
        &self,
        tag: &NameTag,
        read: Option<usize>,
        screenshot: &str,
    ) -> Option<(usize, Option<&'a str>)> {
        let text = tag.text.as_str();
        let unframed = tag.certainty == Certainty::Unframed;
        let least = if unframed { TELLING_WITHOUT_BOX } else { TELLING };
        if text.len() < least || !text.bytes().any(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        let like = |name: &'a str| {
            let wrong = wrong_letters(text, name)?;
            let nearly_whole = text.len() + 2 > name.len();
            let sure = wrong == 0 || may_be_misread(tag, read, wrong) && (nearly_whole || !unframed);
            sure.then_some((wrong, name))
        };
        only_one(self.known.around(screenshot).into_iter().flatten().filter_map(|name| like(name)))
    }

    /// The only player in the logs whose name is that one but for some letter, or has that long
    /// piece.
    fn in_some_log(&self, tag: &NameTag, read: Option<usize>) -> Option<&'a str> {
        let text = tag.text.as_str();
        if text.len() < WHOLE {
            return None;
        }
        // With so few letters wrong, some run of three is right.
        let mut alike: Vec<&'a str> = Vec::new();
        for letters in text.as_bytes().windows(3) {
            alike.extend(self.with_letters.get(letters).into_iter().flatten());
        }
        alike.sort_unstable();
        alike.dedup();
        let like = |name: &'a str| {
            let wrong = wrong_letters(text, name)?;
            let nearly_whole = text.len() + 2 > name.len();
            let sure = if wrong == 0 { nearly_whole || text.len() >= LONG_PIECE } else { nearly_whole };
            (sure && (wrong == 0 || may_be_misread(tag, read, wrong))).then_some((wrong, name))
        };
        only_one(alike.into_iter().filter_map(like)).and_then(|(_, name)| name)
    }

    /// How many letters are wrong if what was read, in `own` screenshots, is really all or part of
    /// that name. `None` if it cannot be.
    fn confusion(&self, tag: &NameTag, own: usize, name: &str) -> Option<usize> {
        let (text, times) = (tag.text.as_str(), self.times(name));
        if text == name || self.pieces.contains(name) {
            return None;
        }
        let wrong = wrong_letters(text, name).filter(|wrong| misread(tag, *wrong))?;
        let is_piece = text.len() + 2 <= name.len();
        let likelier = match wrong {
            0 if own <= 2 => times >= own,
            0 => times >= own * 3,
            _ => own == 0 || times > own && (is_piece || tag.similarity < UNMISTAKABLE),
        };
        likelier.then_some(wrong)
    }
}

/// How many letters are wrong if what was read is all or part of that name. `None` if they are too
/// many for it to be.
fn wrong_letters(text: &str, name: &str) -> Option<usize> {
    let wrong = mistakes(text, name);
    let is_piece = text.len() + 2 <= name.len();
    let allowed = match text.len() {
        0..=4 => 0,
        5 => is_piece as usize,
        6..=8 => 1,
        _ => 2,
    };
    (wrong <= allowed).then_some(wrong)
}

/// Whether a reading may have that many letters wrong and be a name that was never read. What was
/// read clearly has one letter wrong at most, and was not read like that in `others` screenshots
/// too unless it is small; a few letters have to fit well to be mistaken.
fn may_be_misread(tag: &NameTag, read: Option<usize>, wrong: usize) -> bool {
    let enough = match read {
        None => tag.text.len() >= WHOLE || tag.similarity >= CLEAR_IN_LOGS,
        Some(others) => wrong == 1 && (others == 0 || tag.area.height < SMALL),
    };
    enough && misread(tag, wrong)
}

/// Whether so many letters of a reading may be wrong: each one takes away from how well it fits,
/// the more the fewer letters there are. Letters that small can fit and be wrong all the same.
fn misread(tag: &NameTag, wrong: usize) -> bool {
    let fits_too_well = tag.similarity > 1.0 - WRONG_LETTER * wrong as f32 / tag.text.len() as f32;
    wrong == 0 || !fits_too_well || tag.area.height < SMALL
}

/// The fewest letters wrong among those names, and whose they are if nobody else has as few.
fn only_one<'a>(names: impl Iterator<Item = (usize, &'a str)>) -> Option<(usize, Option<&'a str>)> {
    let mut names: Vec<_> = names.collect();
    names.sort_unstable();
    match names[..] {
        [] => None,
        [(wrong, name)] => Some((wrong, Some(name))),
        [(wrong, name), (next, _), ..] => Some((wrong, (wrong < next).then_some(name))),
    }
}

/// Whether that reading is enough to know that someone has that name.
fn speaks_for_itself(tag: &NameTag, known: &KnownPlayers) -> bool {
    let (text, similarity) = (tag.text.as_str(), tag.similarity);
    let has_letters = text.bytes().any(|b| b.is_ascii_alphabetic());
    let alone = match tag.certainty {
        Certainty::Alone if tag.area.height < SMALL => similarity >= CLEAR_IF_SMALL && text.len() >= SMALL_NAME,
        Certainty::Alone => similarity >= CLEAR,
        // Next to other words it may as well be a sign.
        Certainty::InLine | Certainty::Cut | Certainty::Unframed => false,
    };
    alone && has_letters || similarity >= CLEAR_IN_LOGS && known.players.contains(text)
}

fn is_hidden(album: &Album, name: &str) -> bool {
    album.corrections.get(name).is_some_and(|c| c.hidden)
}

/// Letters that have to change for `part` to be inside `whole`.
fn mistakes(part: &str, whole: &str) -> usize {
    let whole = whole.as_bytes();
    let mut row = vec![0; whole.len() + 1];
    for (i, a) in part.bytes().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, b) in whole.iter().enumerate() {
            let changed = diagonal + (a != *b) as usize;
            diagonal = row[j + 1];
            row[j + 1] = changed.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row.into_iter().min().unwrap_or(0)
}

/// Where the whole name of a player is, going by the part of it that was read: the rest is laid
/// out to both sides with the widths of the font. `None` if it was read whole, or if no letter of
/// what was read tells where it goes in the name.
fn whole(tag: &NameTag, name: &str, font: &Font) -> Option<Area> {
    if tag.text == name {
        return None;
    }
    let (in_text, in_name) = shared_letter(&tag.text, name)?;
    let scale = tag.area.height / HEIGHT as f32;
    let (before, before_in_name) = (font.advance(tag.text.get(..in_text)?)?, font.advance(name.get(..in_name)?)?);
    let x = tag.area.x + (before as f32 - before_in_name as f32) * scale;
    // The last letter has no gap after it.
    let width = font.advance(name)?.saturating_sub(1) as f32 * scale;
    Some(Area { x, width, ..tag.area })
}

/// The first letter of `part` that is where it should be in `whole`, when `part` is laid over it
/// with the fewest changes: its position in each of them.
fn shared_letter(part: &str, whole: &str) -> Option<(usize, usize)> {
    let (part, whole) = (part.as_bytes(), whole.as_bytes());
    let same = |i: usize, j: usize| part[i - 1] == whole[j - 1];
    // Fewest changes for the first `i` letters of `part` to end at letter `j` of `whole`.
    let mut cost = vec![vec![0; whole.len() + 1]; part.len() + 1];
    for i in 1..=part.len() {
        cost[i][0] = i;
        for j in 1..=whole.len() {
            let changed = cost[i - 1][j - 1] + !same(i, j) as usize;
            cost[i][j] = changed.min(cost[i - 1][j] + 1).min(cost[i][j - 1] + 1);
        }
    }
    // Back from where it ends best to its first letter, noting each one that fits.
    let (mut i, mut j) = (part.len(), (0..=whole.len()).min_by_key(|j| cost[part.len()][*j])?);
    let mut first = None;
    while i > 0 {
        if j > 0 && cost[i][j] == cost[i - 1][j - 1] + !same(i, j) as usize {
            if same(i, j) {
                first = Some((i - 1, j - 1));
            }
            (i, j) = (i - 1, j - 1);
        } else if cost[i][j] == cost[i - 1][j] + 1 {
            // A letter that was read and is not in the name.
            i -= 1;
        } else {
            // A letter of the name that was not read.
            j -= 1;
        }
    }
    first
}

/// The session each screenshot belongs to.
fn sessions<'a>(screenshots: &[(&'a str, SystemTime)]) -> HashMap<&'a str, usize> {
    let mut order: Vec<_> = screenshots.iter().collect();
    order.sort_by_key(|(_, taken_at)| *taken_at);
    let (mut session, mut last) = (0, None);
    let mut sessions = HashMap::new();
    for (name, taken_at) in order {
        let gap = last.and_then(|l| taken_at.duration_since(l).ok()).unwrap_or_default();
        session += (gap > SESSION_GAP) as usize;
        last = Some(*taken_at);
        sessions.insert(*name, session);
    }
    sessions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::album::tests::tag;

    const HOUR: u64 = 3600;

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn build(album: &Album, screenshots: &[(&str, SystemTime)]) -> Registry {
        Registry::build(album, &KnownPlayers::default(), screenshots, None)
    }

    fn names(r: &Registry) -> Vec<(&str, usize)> {
        r.players.iter().map(|p| (p.name.as_str(), p.screenshots.len())).collect()
    }

    #[test]
    fn a_part_of_a_name_marks_the_whole_of_it() {
        // Letters three pixels per pixel of the font, each six of those apart: 18 from one to the next.
        let font = crate::font::tests::made_up();
        let cut = |text: &str, letters_in: f32| {
            NameTag { certainty: Certainty::Cut, ..tag(text, 100.0 + 18.0 * letters_in, 0.9) }
        };
        let mut album = Album::default();
        album.record("1", vec![tag("Christopher", 100.0, 0.95)]);
        album.record("2", vec![cut("stopher", 4.0)]);
        album.record("3", vec![cut("Chris", 0.0), cut("opher", 6.0), tag("Christopher", 100.0 + 400.0, 0.95)]);
        // Read with a letter too many at the start and a wrong one after it.
        album.record("4", vec![cut("xriztopher", 1.0)]);
        let shots = [("1", at(0)), ("2", at(60)), ("3", at(120)), ("4", at(180))];
        let places = |r: &Registry, shot| r.marks(shot).iter().map(|m| (m.area.x, m.area.width)).collect::<Vec<_>>();
        let whole = (11.0 * 6.0 - 1.0) * 3.0;

        let r = Registry::build(&album, &KnownPlayers::default(), &shots, Some(&font));
        assert_eq!(names(&r), [("Christopher", 4)]);
        assert_eq!(places(&r, "2"), [(100.0, whole)], "the letters that were not read count too");
        // The one further right was read whole: it stays as it was read.
        assert_eq!(places(&r, "3"), [(100.0, whole), (500.0, 198.0)], "two parts of it are one name");
        assert_eq!(places(&r, "4"), [(100.0, whole)], "it goes by the first letter that fits");
        assert_eq!(r.marks("2")[0].area.height, 24.0);

        // Without the font there is no telling how wide the rest is.
        let r = build(&album, &shots);
        assert_eq!(places(&r, "2"), [(172.0, 126.0)]);
    }

    #[test]
    fn a_part_is_placed_by_a_letter_it_shares_with_the_name() {
        assert_eq!(shared_letter("bono", "anonobono"), Some((0, 5)));
        assert_eq!(shared_letter("anonoboro", "anonobono"), Some((0, 0)));
        assert_eq!(shared_letter("_Christop", "Christopher"), Some((1, 0)), "a letter too many at the start");
        assert_eq!(shared_letter("Chrstoph", "Christopher_12"), Some((0, 0)), "one missing in the middle");
        assert_eq!(shared_letter("xyz", "Anna"), None);
    }

    #[test]
    fn everyone_is_registered_and_sorted_by_screenshots() {
        let mut album = Album::default();
        album.record("1", vec![tag("Anna", 0.0, 0.97), tag("Bruno", 300.0, 0.9)]);
        album.record("2", vec![tag("Anna", 0.0, 0.97), tag("1234", 300.0, 0.99), tag("Faint", 600.0, 0.75)]);
        album.record("gone", vec![tag("Carla", 0.0, 0.97)]);
        let shots = [("2", at(10)), ("1", at(0))];
        let r = build(&album, &shots);
        assert_eq!(names(&r), [("Anna", 2), ("Bruno", 1)], "one screenshot is enough; a number is not a player");
        // Where each name was read is what tells why someone is in a screenshot.
        let marks = |r: &Registry, shot| r.marks(shot).iter().map(|m| (m.player.clone(), m.area.x)).collect::<Vec<_>>();
        assert_eq!(marks(&r, "1"), [("Anna".to_string(), 0.0), ("Bruno".to_string(), 300.0)]);
        assert_eq!(marks(&r, "2"), [("Anna".to_string(), 0.0)], "what is nobody's name is not marked");
        assert!(r.marks("gone").is_empty());

        album.set_hidden("Anna", true);
        let r = build(&album, &shots);
        assert_eq!((names(&r), r.hidden.len()), (vec![("Bruno", 1)], 1));
        album.set_hidden("Anna", false);
        album.remove_screenshot("Anna", "2");
        let r = build(&album, &shots);
        assert_eq!(names(&r), [("Anna", 1), ("Bruno", 1)]);
        assert!(r.marks("2").is_empty() && r.marks("1").len() == 2);
    }

    #[test]
    fn a_cut_name_belongs_to_whoever_was_around() {
        let cut = |text| NameTag { certainty: Certainty::Cut, ..tag(text, 0.0, 0.9) };
        let mut album = Album::default();
        album.record("1", vec![tag("Anna_77", 0.0, 0.97)]);
        album.record("2", vec![cut("na_7")]);
        album.record("3", vec![cut("na_7")]);
        album.record("4", vec![cut("Stranger")]);
        album.record("5", vec![tag("Anma_77", 0.0, 0.85)]);
        let shots = [("1", at(0)), ("2", at(60)), ("3", at(5 * HOUR)), ("4", at(90)), ("5", at(100))];
        // The one from another day could be anybody; the one nobody saw in full is not known. In
        // the last one both have been seen once: there is no telling which one is wrong.
        assert_eq!(names(&build(&album, &shots)), [("Anna_77", 2), ("Anma_77", 1)]);
        album.record("6", vec![tag("Anna_77", 0.0, 0.97)]);
        let shots = [&shots[..], &[("6", at(120))]].concat();
        assert_eq!(names(&build(&album, &shots)), [("Anna_77", 4)], "now it is clear which one was misread");
    }

    #[test]
    fn a_piece_read_twice_does_not_turn_into_someone() {
        let mut album = Album::default();
        for shot in ["1", "2", "3"] {
            album.record(shot, vec![tag("Christopher", 0.0, 0.97)]);
        }
        album.record("4", vec![tag("stoph", 0.0, 0.97)]);
        let found = NameTag { certainty: Certainty::Cut, ..tag("stoph", 0.0, 0.9) };
        album.record("5", vec![found]);
        let shots = ["1", "2", "3", "4", "5"].map(|n| (n, at(0)));
        assert_eq!(names(&build(&album, &shots)), [("Christopher", 5)]);
    }

    #[test]
    fn a_long_piece_of_a_name_is_recognized_on_another_day() {
        let mut album = Album::default();
        album.record("1", vec![tag("Christopher", 0.0, 0.97)]);
        album.record("2", vec![tag("stopher", 0.0, 0.97)]);
        let shots = [("1", at(0)), ("2", at(5 * HOUR)), ("3", at(10 * HOUR))];
        assert_eq!(names(&build(&album, &shots[..2])), [("Christopher", 2)]);
        // Until it could be a piece of two different names.
        album.record("3", vec![tag("Stopherson", 0.0, 0.97), tag("MrStopher_stopher", 0.0, 0.97)]);
        assert!(names(&build(&album, &shots)).contains(&("stopher", 1)));
    }

    #[test]
    fn similar_names_read_clearly_are_different_players() {
        let mut album = Album::default();
        album.record("1", vec![tag("Player1", 0.0, 0.98), tag("Player2", 300.0, 0.98)]);
        album.record("2", vec![tag("Player2", 300.0, 0.98)]);
        assert_eq!(names(&build(&album, &[("1", at(0)), ("2", at(9))])), [("Player2", 2), ("Player1", 1)]);
    }

    #[test]
    fn words_in_a_row_and_without_box_need_more() {
        let odd = |certainty| NameTag { certainty, ..tag("Anna", 0.0, 0.9) };
        let mut album = Album::default();
        album.record("1", vec![odd(Certainty::InLine)]);
        album.record("2", vec![odd(Certainty::Unframed)]);
        let shots = [("1", at(0)), ("2", at(9))];
        assert!(build(&album, &shots).players.is_empty());
        let known = KnownPlayers { players: HashSet::from(["Anna".to_string()]), ..KnownPlayers::default() };
        assert_eq!(names(&Registry::build(&album, &known, &shots, None)), [("Anna", 2)], "she is in the logs");
        album.record("3", vec![tag("Anna", 0.0, 0.9)]);
        let shots = [("1", at(0)), ("2", at(9)), ("3", at(20))];
        assert_eq!(names(&build(&album, &shots)), [("Anna", 3)], "she was read in full somewhere else");
    }

    /// What the logs tell: about those players, while those screenshots were taken.
    fn told(players: &[&str], screenshots: &[&str]) -> KnownPlayers {
        let players: HashSet<String> = players.iter().map(|p| p.to_string()).collect();
        let taken_in = screenshots.iter().map(|s| (s.to_string(), 0)).collect();
        KnownPlayers { players: players.clone(), sessions: vec![players], taken_in, ..KnownPlayers::default() }
    }

    #[test]
    fn a_piece_is_of_whoever_the_game_told_about_then() {
        let piece = |text: &str, certainty, similarity| NameTag { certainty, ..tag(text, 0.0, similarity) };
        let mut album = Album::default();
        // Nobody ever read the whole name: only the logs know it.
        album.record("1", vec![piece("opher", Certainty::Cut, 0.9)]);
        album.record("2", vec![piece("opher", Certainty::Cut, 0.9)]);
        album.record("3", vec![piece("opher", Certainty::Unframed, 0.9)]);
        album.record("4", vec![piece("ophar", Certainty::Cut, 0.9)]);
        album.record("5", vec![piece("ophar", Certainty::Cut, 0.97)]);
        album.record("6", vec![piece("Chri", Certainty::Unframed, 0.9)]);
        let shots = [("1", at(0)), ("2", at(9)), ("3", at(20)), ("4", at(30)), ("5", at(40)), ("6", at(50))];
        let who = |known: &KnownPlayers| -> Vec<String> {
            let r = Registry::build(&album, known, &shots, None);
            r.players.iter().flat_map(|p| p.screenshots.iter().map(move |s| format!("{} in {s}", p.name))).collect()
        };
        let while_taking = |screenshots| told(&["Christopher", "Dora"], screenshots);
        assert_eq!(who(&while_taking(&["1"])), ["Christopher in 1"], "the log of another day tells nothing");
        assert_eq!(who(&while_taking(&["3", "6"])), ["Christopher in 3"], "without a box, five letters are needed");
        assert_eq!(who(&while_taking(&["4", "5"])), ["Christopher in 4"], "what fits so well has no letter wrong");
        let two_alike = told(&["Christopher", "Gopher_22"], &["1", "2"]);
        assert!(who(&two_alike).is_empty(), "it could be either");
    }

    #[test]
    fn a_name_in_the_logs_corrects_a_letter_read_wrong() {
        let known = told(&["Christopher"], &[]);
        let players = |album: &Album, shots: &[(&str, SystemTime)]| {
            let r = Registry::build(album, &known, shots, None);
            r.players.iter().map(|p| (p.name.clone(), p.screenshots.len())).collect::<Vec<_>>()
        };
        let mut album = Album::default();
        album.record("1", vec![tag("Christophar", 0.0, 0.9)]);
        assert_eq!(players(&album, &[("1", at(0))]), [("Christopher".to_string(), 1)]);
        // A long piece of a name is enough on any day; a short one is not.
        album.record("2", vec![NameTag { certainty: Certainty::Cut, ..tag("stopher", 0.0, 0.9) }]);
        album.record("3", vec![NameTag { certainty: Certainty::Cut, ..tag("opher", 0.0, 0.9) }]);
        let shots = [("1", at(0)), ("2", at(9 * HOUR)), ("3", at(18 * HOUR))];
        assert_eq!(players(&album, &shots), [("Christopher".to_string(), 2)]);

        // Read like that twice, or so well, it is another name.
        let mut album = Album::default();
        album.record("1", vec![tag("Christophar", 0.0, 0.9)]);
        album.record("2", vec![tag("Christophar", 0.0, 0.9)]);
        assert_eq!(players(&album, &[("1", at(0)), ("2", at(9 * HOUR))]), [("Christophar".to_string(), 2)]);
        let mut album = Album::default();
        album.record("1", vec![tag("Christophar", 0.0, 0.99)]);
        assert_eq!(players(&album, &[("1", at(0))]), [("Christophar".to_string(), 1)]);
    }

    #[test]
    fn small_letters_need_more_to_be_a_name() {
        let small = |text: &str, similarity| {
            let area = Area { height: 8.0, ..tag(text, 0.0, similarity).area };
            NameTag { area, ..tag(text, 0.0, similarity) }
        };
        let mut album = Album::default();
        album.record("1", vec![small("You", 0.95), small("Bruno", 0.85), small("Carla", 0.95)]);
        assert_eq!(names(&build(&album, &[("1", at(0))])), [("Carla", 1)]);
    }

    #[test]
    fn counts_the_mistakes_inside_a_longer_name() {
        let cases = [("na_7", "Anna_77", 0), ("Anma", "Anna_77", 1), ("nna7", "Anna_77", 1), ("xyz", "ab", 3)];
        for (part, whole, n) in cases {
            assert_eq!(mistakes(part, whole), n, "{part} in {whole}");
        }
    }
}
