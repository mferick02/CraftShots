//! Puts together what was read in all the screenshots: which players there are, in which
//! screenshots, with which skins, and what is still worth looking for.
//!
//! A single reading can be wrong or cut by something in front. What makes it trustworthy is the
//! rest: the names read nearby in time, the game logs and how often each one shows up.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, SystemTime};

use crate::album::{Album, Correction, FaceJob, Job, NameTag, ScanRecord, face_is_visible};
use crate::logs::KnownPlayers;
use crate::reader::Certainty;

/// Two screenshots further apart than this belong to different sessions.
const SESSION_GAP: Duration = Duration::from_secs(30 * 60);
/// Least similarity of a name to believe in it without any other clue, if it is in the logs, and
/// if it lacks its box but it was already read somewhere else.
const CLEAR: f32 = 0.80;
const CLEAR_IN_LOGS: f32 = 0.85;
const CLEAR_WITHOUT_BOX: f32 = 0.82;
/// The same for a name that was searched for, with its box.
const SEARCHED: f32 = 0.70;
/// Read like this, a name is not mistaken for another one that looks alike.
const UNMISTAKABLE: f32 = 0.95;
/// A name read in as many screenshots is not a mistake.
const ESTABLISHED: usize = 5;
/// Someone in so many more screenshots than another name may be behind it even on another day.
const FAR_MORE_FREQUENT: usize = 20;
/// A skin seen only once on a player has to fit this well.
const SURE_SKIN: f32 = 0.95;
/// Least similarity to one of their skins to recognize someone whose name cannot be read, and in
/// how many screenshots that skin must have been below their name, unless it was added by hand.
const LOOKALIKE: f32 = 0.85;
const USUAL_SKIN: usize = 2;
/// Players searched for one by one in a screenshot: those who show up the most in that session.
const SEARCHED_NAMES: usize = 8;
const SEARCHED_FACES: usize = 4;
const SKINS_PER_PLAYER: usize = 3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    pub name: String,
    /// Whoever takes the screenshots: the game never draws their name.
    pub is_self: bool,
    pub screenshots: BTreeSet<String>,
    /// From the most to the least worn.
    pub skins: Vec<PlayerSkin>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerSkin {
    pub id: String,
    /// Added from its file, not deduced from any screenshot.
    pub by_hand: bool,
    /// In how many screenshots it was recognized.
    pub screenshots: usize,
}

/// Every player detected, from the one in the most screenshots to the one in the fewest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Registry {
    pub players: Vec<Player>,
    /// Names the user hid.
    pub hidden: Vec<String>,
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
}

impl Registry {
    /// `screenshots` are the ones that exist now, with the time each one was taken.
    pub fn build(album: &Album, known: &KnownPlayers, screenshots: &[(&str, SystemTime)]) -> Registry {
        let sessions = sessions(screenshots);
        let scans = || screenshots.iter().filter_map(|(name, _)| album.screenshots.get_key_value(*name));
        let resolver = Resolver::new(album, known, &sessions, scans());

        let mut drafts: BTreeMap<&str, Draft> = BTreeMap::new();
        for (screenshot, scan) in scans() {
            for tag in &scan.names {
                let Some(name) = resolver.resolve(tag, sessions[screenshot.as_str()]) else { continue };
                let draft = drafts.entry(name).or_default();
                draft.screenshots.insert(screenshot);
                if let Some(skin) = &tag.skin {
                    draft.skins.entry(&skin.id).or_default().add(screenshot, skin.similarity);
                }
            }
        }
        for (name, c) in &album.corrections {
            if !c.hidden && !c.skins.is_empty() {
                drafts.entry(name).or_default();
            }
        }
        keep_trustworthy_skins(&mut drafts, album);
        add_whoever_plays(&mut drafts, album, known, scans());
        // Once it is known which skins are usual, and not while the search itself adds to them.
        let found = scans().flat_map(|(screenshot, scan)| scan.lookalikes.iter().map(move |l| (screenshot, l)));
        let found = found.filter(|(_, l)| {
            let (player, skin) = (l.player.as_str(), l.skin.id.as_str());
            let worn = drafts.get(player).and_then(|d| d.skins.get(skin));
            let by_hand = album.corrections.get(player).is_some_and(|c| c.skins.contains(skin));
            l.skin.similarity >= LOOKALIKE && worn.is_some_and(|w| by_hand || w.screenshots.len() >= USUAL_SKIN)
        });
        for (screenshot, l) in found.collect::<Vec<_>>() {
            let draft = drafts.entry(&l.player).or_default();
            draft.skins.entry(&l.skin.id).or_default().add(screenshot, l.skin.similarity);
            draft.screenshots.insert(screenshot);
        }

        let mut players: Vec<Player> = drafts
            .into_iter()
            .map(|(name, draft)| {
                let is_self = known.account.as_deref() == Some(name);
                draft.finish(name, is_self, album.corrections.get(name))
            })
            .filter(|p| !p.screenshots.is_empty() || p.skins.iter().any(|s| s.by_hand))
            .collect();
        players.sort_by_cached_key(|p| (Reverse(p.screenshots.len()), p.name.to_lowercase()));
        let hidden = album.corrections.iter().filter(|(_, c)| c.hidden).map(|(n, _)| n.clone()).collect();
        Registry { players, hidden }
    }

    pub fn player(&self, name: &str) -> Option<&Player> {
        self.players.iter().find(|p| p.name == name)
    }

    /// What is left to look at, in the order of `screenshots`. Names are read in all of them first,
    /// which says the most; then whoever was around is searched for in the ones left.
    pub fn jobs(&self, album: &Album, screenshots: &[(&str, SystemTime)]) -> Vec<Job> {
        let unread = screenshots.iter().filter(|(name, _)| !album.screenshots.contains_key(*name));
        let jobs: Vec<Job> =
            unread.map(|(name, _)| Job { screenshot: name.to_string(), read: true, ..Job::default() }).collect();
        if !jobs.is_empty() {
            return jobs;
        }
        let sessions = sessions(screenshots);
        let mut around: HashMap<usize, Vec<(usize, &Player)>> = HashMap::new();
        for p in &self.players {
            let mut times: HashMap<usize, usize> = HashMap::new();
            for session in p.screenshots.iter().filter_map(|s| sessions.get(s.as_str())) {
                *times.entry(*session).or_default() += 1;
            }
            for (session, n) in times {
                around.entry(session).or_default().push((n, p));
            }
        }
        around.values_mut().for_each(|list| list.sort_by_key(|(n, p)| (Reverse(*n), p.name.as_str())));
        let job = |name: &str| {
            let scan = &album.screenshots[name];
            let present = around.get(&sessions[name]).map(Vec::as_slice).unwrap_or_default();
            let present: Vec<&Player> = present.iter().map(|(_, p)| *p).collect();
            let job = self.search_job(album, name, scan, &present);
            (!job.names.is_empty() || !job.faces.is_empty()).then_some(job)
        };
        screenshots.iter().filter_map(|(name, _)| job(name)).collect()
    }

    fn search_job(&self, album: &Album, screenshot: &str, scan: &ScanRecord, around: &[&Player]) -> Job {
        let mut job = Job { screenshot: screenshot.into(), ..Job::default() };
        let missing = |p: &&Player| !p.screenshots.contains(screenshot);
        let others = around.iter().copied().filter(missing).filter(|p| !p.is_self);
        let names = others.take(SEARCHED_NAMES).map(|p| &p.name).filter(|n| !scan.searched.contains(*n));
        job.names = names.cloned().collect();
        // Faces are searched for after names: if the name shows up, they are not needed.
        if !job.names.is_empty() {
            return job;
        }
        let by_hand = |p: &Player| album.corrections.get(&p.name).is_some_and(|c| !c.skins.is_empty());
        let everywhere = self.players.iter().filter(|p| p.is_self || by_hand(p));
        let mut seen = HashSet::new();
        for p in around.iter().copied().filter(missing).take(SEARCHED_FACES).chain(everywhere.filter(missing)) {
            if seen.insert(&p.name) {
                let usual = p.skins.iter().filter(|s| s.by_hand || s.screenshots >= USUAL_SKIN);
                let skins = usual.take(SKINS_PER_PLAYER).filter(|s| !scan.faces.contains(&s.id));
                let face = |s: &PlayerSkin| FaceJob { player: p.name.clone(), skin: s.id.clone(), below: None };
                job.faces.extend(skins.map(face));
            }
        }
        // The game may have never seen a skin added by hand: it is compared with theirs.
        for tag in scan.names.iter().filter(|t| face_is_visible(&t.place)) {
            let Some(c) = album.corrections.get(&tag.text) else { continue };
            let skins = c.skins.iter().filter(|s| !scan.faces.contains(*s));
            let face = |s: &String| FaceJob { player: tag.text.clone(), skin: s.clone(), below: Some(tag.place) };
            job.faces.extend(skins.map(face));
        }
        job
    }
}

impl<'a> Resolver<'a> {
    fn new(
        album: &'a Album,
        known: &'a KnownPlayers,
        sessions: &HashMap<&str, usize>,
        scans: impl Iterator<Item = (&'a String, &'a ScanRecord)>,
    ) -> Resolver<'a> {
        let mut r = Resolver { known, traces: HashMap::new(), by_session: HashMap::new(), pieces: HashSet::new() };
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
            for tag in scan.names.iter().filter(|t| t.place.similarity >= CLEAR) {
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
    fn resolve(&self, tag: &'a NameTag, session: usize) -> Option<&'a str> {
        let (text, similarity) = (tag.text.as_str(), tag.place.similarity);
        let own = self.times(text);
        let itself = (own > 0).then_some(text);
        // Neither of these proves that the name exists: it has to have been read somewhere else.
        let enough = match tag.certainty {
            Certainty::Unframed => Some(CLEAR_WITHOUT_BOX),
            _ => tag.searched.then_some(SEARCHED),
        };
        if enough.is_some_and(|enough| own == 0 || similarity < enough) {
            return None;
        }
        if own >= ESTABLISHED || own > 0 && self.known.players.contains(text) {
            return itself;
        }
        let around = self.by_session.get(&session).into_iter().flatten().copied();
        let nearby = around.filter_map(|name| Some((self.confusion(tag, own, name)?, Reverse(self.times(name)), name)));
        if let Some((.., name)) = nearby.min() {
            return Some(name);
        }
        // On another day it has to be a long part of the name or someone who is always there, and
        // there must be no other like it.
        let elsewhere = self.traces.keys().filter_map(|name| {
            let times = self.times(name);
            let wrong = self.confusion(tag, own, name)?;
            (times >= own.max(1) * FAR_MORE_FREQUENT || wrong == 0 && text.len() >= 6).then_some((times, *name))
        });
        let mut elsewhere: Vec<_> = elsewhere.collect();
        elsewhere.sort_unstable_by(|a, b| b.cmp(a));
        match elsewhere[..] {
            [(_, name)] => Some(name),
            [(times, name), (others, _), ..] if times >= others * ESTABLISHED => Some(name),
            // A cut name that was only read in full once was most likely cut that time too.
            _ => itself.filter(|_| tag.certainty != Certainty::Cut || own >= 2),
        }
    }

    /// How many letters are wrong if what was read, in `own` screenshots, is really all or part of
    /// that name. `None` if it cannot be.
    fn confusion(&self, tag: &NameTag, own: usize, name: &str) -> Option<usize> {
        let (text, times) = (tag.text.as_str(), self.times(name));
        if text == name || self.pieces.contains(name) {
            return None;
        }
        let wrong = mistakes(text, name);
        let is_piece = text.len() + 2 <= name.len();
        let allowed = match text.len() {
            0..=4 => 0,
            5 => is_piece as usize,
            6..=8 => 1,
            _ => 2,
        };
        let likelier = match wrong {
            0 if own <= 2 => times >= own,
            0 => times >= own * 3,
            _ => own == 0 || times > own && (is_piece || tag.place.similarity < UNMISTAKABLE),
        };
        (wrong <= allowed && likelier).then_some(wrong)
    }
}

/// Whether that reading is enough to know that someone has that name.
fn speaks_for_itself(tag: &NameTag, known: &KnownPlayers) -> bool {
    let (text, similarity) = (tag.text.as_str(), tag.place.similarity);
    let has_letters = text.bytes().any(|b| b.is_ascii_alphabetic());
    let alone = match tag.certainty {
        Certainty::Alone => similarity >= CLEAR,
        Certainty::InLine => similarity >= CLEAR && tag.skin.is_some(),
        Certainty::Cut | Certainty::Unframed => false,
    };
    !tag.searched && (alone && has_letters || similarity >= CLEAR_IN_LOGS && known.players.contains(text))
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

/// A player while everything about them is being gathered.
#[derive(Default)]
struct Draft<'a> {
    screenshots: BTreeSet<&'a str>,
    skins: BTreeMap<&'a str, Worn<'a>>,
}

#[derive(Default)]
struct Worn<'a> {
    screenshots: BTreeSet<&'a str>,
    best: f32,
}

impl<'a> Worn<'a> {
    fn add(&mut self, screenshot: &'a str, similarity: f32) {
        self.screenshots.insert(screenshot);
        self.best = self.best.max(similarity);
    }
}

impl Draft<'_> {
    fn finish(self, name: &str, is_self: bool, correction: Option<&Correction>) -> Player {
        let wrong = |s: &str| correction.is_some_and(|c| c.not_in.contains(s));
        let by_hand = |id: &str| correction.is_some_and(|c| c.skins.contains(id));
        let skin = |(id, worn): (&str, Worn)| PlayerSkin {
            id: id.into(),
            by_hand: by_hand(id),
            screenshots: worn.screenshots.iter().filter(|s| !wrong(s)).count(),
        };
        let mut skins: Vec<PlayerSkin> = self.skins.into_iter().map(skin).collect();
        skins.retain(|s| s.by_hand || s.screenshots > 0);
        skins.sort_by_key(|s| (Reverse(s.screenshots), !s.by_hand));
        let screenshots = self.screenshots.into_iter().filter(|s| !wrong(s)).map(str::to_string).collect();
        Player { name: name.into(), is_self, screenshots, skins }
    }
}

/// Leaves each player only with the skins that are surely theirs: the ones added by hand, and the
/// ones recognized several times or very well, unless they are usually worn by someone else.
fn keep_trustworthy_skins<'a>(drafts: &mut BTreeMap<&'a str, Draft<'a>>, album: &'a Album) {
    let mut most_worn: HashMap<&str, usize> = HashMap::new();
    for (id, worn) in drafts.values().flat_map(|d| &d.skins) {
        let most = most_worn.entry(id).or_default();
        *most = worn.screenshots.len().max(*most);
    }
    for (name, draft) in drafts {
        let correction = album.corrections.get(*name);
        draft.skins.retain(|id, worn| {
            let times = worn.screenshots.len();
            let sure = times >= 2 || worn.best >= SURE_SKIN;
            sure && times * 4 >= most_worn[id] && !correction.is_some_and(|c| c.not_theirs.contains(*id))
        });
        for id in correction.into_iter().flat_map(|c| &c.skins) {
            draft.skins.entry(id).or_default();
        }
    }
}

/// Whoever plays has no name above, but in the third person view their face is always right in the
/// middle. The logs tell which account it was.
fn add_whoever_plays<'a>(
    drafts: &mut BTreeMap<&'a str, Draft<'a>>,
    album: &'a Album,
    known: &'a KnownPlayers,
    scans: impl Iterator<Item = (&'a String, &'a ScanRecord)>,
) {
    let mut faces: BTreeMap<(&str, &str), Worn> = BTreeMap::new();
    for (screenshot, scan) in scans {
        let account = known.taken_by.get(screenshot).or(known.account.as_ref());
        if let (Some(account), Some(skin)) = (account, &scan.middle) {
            faces.entry((account, &skin.id)).or_default().add(screenshot, skin.similarity);
        }
    }
    faces.retain(|(account, id), worn| {
        let times = worn.screenshots.len();
        let correction = album.corrections.get(*account);
        let usual_of = |(name, d): (&&str, &Draft)| {
            name != account && d.skins.get(id).is_some_and(|w| w.screenshots.len() >= times)
        };
        (times >= 2 || worn.best >= SURE_SKIN)
            && !correction.is_some_and(|c| c.hidden || c.not_theirs.contains(*id))
            && !drafts.iter().any(usual_of)
    });
    for ((account, id), worn) in faces {
        let draft = drafts.entry(account).or_default();
        draft.screenshots.extend(&worn.screenshots);
        let skin = draft.skins.entry(id).or_default();
        skin.best = skin.best.max(worn.best);
        skin.screenshots.extend(worn.screenshots);
    }
}

#[cfg(test)]
mod tests {
    use crate::album::tests::{read, tag};
    use crate::album::{Lookalike, Outcome, WornSkin};
    use super::*;

    const HOUR: u64 = 3600;

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn worn(id: &str, similarity: f32) -> Option<WornSkin> {
        Some(WornSkin { id: id.into(), similarity })
    }

    fn build(album: &Album, screenshots: &[(&str, SystemTime)]) -> Registry {
        Registry::build(album, &KnownPlayers::default(), screenshots)
    }

    fn names(r: &Registry) -> Vec<(&str, usize)> {
        r.players.iter().map(|p| (p.name.as_str(), p.screenshots.len())).collect()
    }

    #[test]
    fn everyone_is_registered_and_sorted_by_screenshots() {
        let mut album = Album::default();
        album.record(read("1", vec![tag("Anna", 0.0, 0.97), tag("Bruno", 300.0, 0.9)]));
        album.record(read("2", vec![tag("Anna", 0.0, 0.97), tag("1234", 300.0, 0.99), tag("Faint", 600.0, 0.75)]));
        album.record(read("gone", vec![tag("Carla", 0.0, 0.97)]));
        let shots = [("2", at(10)), ("1", at(0))];
        let r = build(&album, &shots);
        assert_eq!(names(&r), [("Anna", 2), ("Bruno", 1)], "one screenshot is enough; a number is not a player");

        album.set_hidden("Anna", true);
        let r = build(&album, &shots);
        assert_eq!((names(&r), r.hidden.len()), (vec![("Bruno", 1)], 1));
        album.set_hidden("Anna", false);
        album.remove_screenshot("Anna", "2");
        assert_eq!(names(&build(&album, &shots)), [("Anna", 1), ("Bruno", 1)]);
    }

    #[test]
    fn a_cut_name_belongs_to_whoever_was_around() {
        let cut = |text| NameTag { certainty: Certainty::Cut, ..tag(text, 0.0, 0.9) };
        let mut album = Album::default();
        album.record(read("1", vec![tag("Anna_77", 0.0, 0.97)]));
        album.record(read("2", vec![cut("na_7")]));
        album.record(read("3", vec![cut("na_7")]));
        album.record(read("4", vec![cut("Stranger")]));
        album.record(read("5", vec![tag("Anma_77", 0.0, 0.85)]));
        let shots = [("1", at(0)), ("2", at(60)), ("3", at(5 * HOUR)), ("4", at(90)), ("5", at(100))];
        // The one from another day could be anybody; the one nobody saw in full is not known. In
        // the last one both have been seen once: there is no telling which one is wrong.
        assert_eq!(names(&build(&album, &shots)), [("Anna_77", 2), ("Anma_77", 1)]);
        album.record(read("6", vec![tag("Anna_77", 0.0, 0.97)]));
        let shots = [&shots[..], &[("6", at(120))]].concat();
        assert_eq!(names(&build(&album, &shots)), [("Anna_77", 4)], "now it is clear which one was misread");
    }

    #[test]
    fn searching_for_a_piece_does_not_turn_it_into_someone() {
        let mut album = Album::default();
        for shot in ["1", "2", "3"] {
            album.record(read(shot, vec![tag("Christopher", 0.0, 0.97)]));
        }
        album.record(read("4", vec![tag("stoph", 0.0, 0.97)]));
        let found = NameTag { searched: true, certainty: Certainty::Cut, ..tag("stoph", 0.0, 0.9) };
        album.record(read("5", vec![found]));
        let shots = ["1", "2", "3", "4", "5"].map(|n| (n, at(0)));
        assert_eq!(names(&build(&album, &shots)), [("Christopher", 5)]);
    }

    #[test]
    fn a_long_piece_of_a_name_is_recognized_on_another_day() {
        let mut album = Album::default();
        album.record(read("1", vec![tag("Christopher", 0.0, 0.97)]));
        album.record(read("2", vec![tag("stopher", 0.0, 0.97)]));
        let shots = [("1", at(0)), ("2", at(5 * HOUR)), ("3", at(10 * HOUR))];
        assert_eq!(names(&build(&album, &shots[..2])), [("Christopher", 2)]);
        // Until it could be a piece of two different names.
        album.record(read("3", vec![tag("Stopherson", 0.0, 0.97), tag("MrStopher_stopher", 0.0, 0.97)]));
        assert!(names(&build(&album, &shots)).contains(&("stopher", 1)));
    }

    #[test]
    fn similar_names_read_clearly_are_different_players() {
        let mut album = Album::default();
        album.record(read("1", vec![tag("Player1", 0.0, 0.98), tag("Player2", 300.0, 0.98)]));
        album.record(read("2", vec![tag("Player2", 300.0, 0.98)]));
        assert_eq!(names(&build(&album, &[("1", at(0)), ("2", at(9))])), [("Player2", 2), ("Player1", 1)]);
    }

    #[test]
    fn words_in_a_row_and_without_box_need_more() {
        let odd = |certainty| NameTag { certainty, ..tag("Anna", 0.0, 0.9) };
        let mut album = Album::default();
        album.record(read("1", vec![odd(Certainty::InLine)]));
        album.record(read("2", vec![odd(Certainty::Unframed)]));
        let shots = [("1", at(0)), ("2", at(9))];
        assert!(build(&album, &shots).players.is_empty());
        let known = KnownPlayers { players: HashSet::from(["Anna".to_string()]), ..KnownPlayers::default() };
        assert_eq!(names(&Registry::build(&album, &known, &shots)), [("Anna", 2)], "she is in the logs");
        album.record(read("3", vec![tag("Anna", 0.0, 0.9)]));
        let shots = [("1", at(0)), ("2", at(9)), ("3", at(20))];
        assert_eq!(names(&build(&album, &shots)), [("Anna", 3)], "she was read in full somewhere else");
    }

    #[test]
    fn a_player_gets_every_skin_seen_below_their_name() {
        let dressed = |name, id, similarity| NameTag { skin: worn(id, similarity), ..tag(name, 0.0, 0.97) };
        let mut album = Album::default();
        let seen = [("1", "pink", 0.9), ("2", "pink", 0.9), ("3", "blue", 0.99), ("4", "doubt", 0.9)];
        for (shot, id, similarity) in seen {
            album.record(read(shot, vec![dressed("Anna", id, similarity)]));
        }
        // Someone else's usual skin, recognized once on Anna by mistake.
        for shot in ["5", "6", "7", "8", "9"] {
            album.record(read(shot, vec![dressed("Bruno", "green", 0.97)]));
        }
        album.record(read("10", vec![dressed("Anna", "green", 0.96)]));
        let shots = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"].map(|n| (n, at(0)));
        let ids = |r: &Registry, name| -> Vec<(String, usize)> {
            r.player(name).unwrap().skins.iter().map(|s| (s.id.clone(), s.screenshots)).collect()
        };
        let r = build(&album, &shots);
        assert_eq!(ids(&r, "Anna"), [("pink".to_string(), 2), ("blue".to_string(), 1)]);
        assert_eq!(ids(&r, "Bruno"), [("green".to_string(), 5)]);

        album.remove_skin("Anna", "pink");
        album.add_skin("Anna", "mine");
        let r = build(&album, &shots);
        assert_eq!(ids(&r, "Anna"), [("blue".to_string(), 1), ("mine".to_string(), 0)]);
        assert_eq!(r.player("Anna").unwrap().screenshots.len(), 5, "the name is still theirs");
    }

    #[test]
    fn whoever_plays_is_recognized_in_the_middle() {
        let taken_by = HashMap::from([("5".to_string(), "Sister".to_string())]);
        let known = KnownPlayers { account: Some("My_Self".into()), taken_by, ..KnownPlayers::default() };
        let mut album = Album::default();
        for (shot, id) in [("1", "mine"), ("2", "mine"), ("3", "annas"), ("5", "hers")] {
            album.record(Outcome { middle: worn(id, if shot == "5" { 0.99 } else { 0.94 }), ..read(shot, vec![]) });
        }
        let annas = NameTag { skin: worn("annas", 0.97), ..tag("Anna", 0.0, 0.97) };
        album.record(read("4", vec![annas]));
        let shots = ["1", "2", "3", "4", "5"].map(|n| (n, at(0)));
        let r = Registry::build(&album, &known, &shots);
        assert_eq!(names(&r), [("My_Self", 2), ("Anna", 1), ("Sister", 1)], "each account has its own");
        assert!(r.players[0].is_self && r.players[0].skins[0].id == "mine");
    }

    #[test]
    fn after_reading_everything_those_around_are_searched_for() {
        let mut album = Album::default();
        let shots = [("3", at(5 * HOUR)), ("2", at(60)), ("1", at(0)), ("0", at(9 * HOUR))];
        let jobs = |album: &Album| build(album, &shots).jobs(album, &shots);
        let order: Vec<String> = jobs(&album).into_iter().map(|j| j.screenshot).collect();
        assert_eq!(order, ["3", "2", "1", "0"]);
        let anna = NameTag { skin: worn("pink", 0.97), ..tag("Anna", 0.0, 0.97) };
        album.record(read("1", vec![anna.clone()]));
        assert!(jobs(&album).iter().all(|j| j.read), "nothing else until all of them are read");
        album.record(read("2", vec![]));
        album.record(read("3", vec![]));
        album.record(read("0", vec![]));

        // In the same session by name, and if it is not there, by face.
        let todo = jobs(&album);
        assert_eq!(todo.len(), 1);
        assert_eq!((todo[0].screenshot.as_str(), &todo[0].names[..]), ("2", &["Anna".to_string()][..]));
        album.record(Outcome { job: todo[0].clone(), ..Outcome::default() });
        assert!(jobs(&album).is_empty(), "a skin seen only once is not enough to recognize anyone");
        album.record(read("0", vec![anna]));
        let todo = jobs(&album);
        assert_eq!((todo.len(), todo[0].faces[0].skin.as_str()), (1, "pink"));
        let place = tag("", 0.0, 0.0).place;
        let found = Lookalike { player: "Anna".into(), skin: worn("pink", 0.9).unwrap(), place };
        album.record(Outcome { job: todo[0].clone(), lookalikes: vec![found], ..Outcome::default() });
        assert!(jobs(&album).is_empty());
        let r = build(&album, &shots);
        assert_eq!((names(&r), r.players[0].skins[0].screenshots), (vec![("Anna", 3)], 3));
    }

    #[test]
    fn a_skin_added_by_hand_is_searched_for_everywhere() {
        let mut album = Album::default();
        album.record(read("1", vec![tag("Anna", 0.0, 0.97)]));
        album.record(read("2", vec![]));
        album.add_skin("Anna", "mine");
        let shots = [("1", at(0)), ("2", at(5 * HOUR))];
        let jobs = build(&album, &shots).jobs(&album, &shots);
        assert_eq!(jobs.len(), 2);
        assert!(jobs[0].faces[0].below.is_some(), "where the name is, only what is below is looked at");
        assert!(jobs[1].faces[0].below.is_none());
        for job in jobs {
            album.record(Outcome { job, ..Outcome::default() });
        }
        assert!(build(&album, &shots).jobs(&album, &shots).is_empty());
    }

    #[test]
    fn counts_the_mistakes_inside_a_longer_name() {
        let cases = [("na_7", "Anna_77", 0), ("Anma", "Anna_77", 1), ("nna7", "Anna_77", 1), ("xyz", "ab", 3)];
        for (part, whole, n) in cases {
            assert_eq!(mistakes(part, whole), n, "{part} in {whole}");
        }
    }
}
