//! The album of players: the people, their skins and which screenshots each one is in. A person can
//! have as many skins as needed.
//!
//! No image is looked at here: this only keeps what was found, decides what is left to look at and
//! what has to be asked.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::nametag::Hit;

pub const FILE: &str = "players.json";
/// Folder with the skins of each person, next to the album.
pub const SKINS_FOLDER: &str = "skins";
/// How much better a skin has to fit to be preferred over another one already known to belong to
/// that person.
pub const IMPROVEMENT: f32 = 0.02;
/// Smallest name size at which a face can be made out below it (about 24 pixels).
const MIN_FACE_SCALE: f32 = 1.3;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Album {
    pub people: Vec<Person>,
    /// What is known about each screenshot, by file name.
    pub screenshots: BTreeMap<String, ScanRecord>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Person {
    /// As it reads above their head.
    pub name: String,
    /// The one who takes the screenshots: the game never draws their name.
    pub is_self: bool,
    pub skins: Vec<Skin>,
    /// Skins that were asked about and were not theirs.
    pub rejected: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Skin {
    /// Name of the file in the skins folder, without `.png`.
    pub id: String,
    /// Added from its file, not deduced from any screenshot.
    pub by_hand: bool,
}

/// What has been searched for and found in a screenshot.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanRecord {
    /// Names already searched for.
    pub names: BTreeSet<String>,
    /// Skins whose face was already searched for.
    pub faces: BTreeSet<String>,
    pub sightings: Vec<Sighting>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Via {
    /// Their name can be read above their head.
    Name,
    /// They look like one of their skins, but the name cannot be read.
    Face,
}

/// A place in a screenshot where a person is, or seems to be.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sighting {
    pub person: String,
    pub via: Via,
    pub place: Hit,
    /// The skin they wear, if it was recognized.
    pub skin: Option<String>,
    /// How similar it is to that skin, from 0 to 1.
    pub similarity: f32,
    /// How many skins the person had the last time they were compared.
    pub compared: usize,
    /// What the user answered: whether it is that person or not.
    pub answer: Option<bool>,
}

impl Sighting {
    /// Whether the screenshot counts as theirs. The name is enough; a likeness has to be confirmed.
    pub fn counts(&self) -> bool {
        self.answer.unwrap_or(self.via == Via::Name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// Their name is above, but with a skin that was not known: is this skin theirs too?
    NewSkin,
    /// They wear one of their skins, but the name cannot be read: is it that person?
    Nameless,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub doubt: Doubt,
    pub person: String,
    pub skin: String,
    /// Screenshots where it happens and where in them, clearest first.
    pub cases: Vec<(String, Hit)>,
}

/// What is left to look at in a screenshot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    pub screenshot: String,
    /// Names to search for.
    pub names: Vec<String>,
    /// Places where the name was read that have to be compared with the new skins of that person.
    pub recheck: Vec<(String, Hit)>,
    /// People and skins whose face has to be searched for.
    pub faces: Vec<(String, String)>,
    /// The skins known for each person in `names` and `recheck`.
    pub skins: BTreeMap<String, Vec<String>>,
}

/// What was found when carrying out a job.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub job: Job,
    pub sightings: Vec<Sighting>,
}

impl Album {
    /// A file that is missing or broken gives an empty album.
    pub fn load(file: &Path) -> Album {
        std::fs::read(file).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        craftshots_core::config::write_atomic(file, &serde_json::to_vec(self)?)
    }

    pub fn person(&self, name: &str) -> Option<&Person> {
        self.people.iter().find(|p| p.name == name)
    }

    fn person_mut(&mut self, name: &str) -> Option<&mut Person> {
        self.people.iter_mut().find(|p| p.name == name)
    }

    /// Returns `false` if they were there already. In Minecraft, two names that only differ in case
    /// are the same player.
    pub fn add_person(&mut self, name: &str, is_self: bool) -> bool {
        if self.people.iter().any(|p| p.name.eq_ignore_ascii_case(name)) {
            return false;
        }
        self.people.push(Person { name: name.into(), is_self, ..Person::default() });
        true
    }

    pub fn remove_person(&mut self, name: &str) {
        let Some(i) = self.people.iter().position(|p| p.name == name) else { return };
        let skins: HashSet<String> = self.people.remove(i).skins.into_iter().map(|s| s.id).collect();
        for scan in self.screenshots.values_mut() {
            scan.names.remove(name);
            scan.sightings.retain(|s| s.person != name);
            scan.faces.retain(|id| !skins.contains(id));
        }
    }

    /// Returns `false` if the person already had that skin.
    pub fn add_skin(&mut self, person: &str, id: &str, by_hand: bool) -> bool {
        let Some(p) = self.person_mut(person) else { return false };
        if p.skins.iter().any(|s| s.id == id) {
            return false;
        }
        p.rejected.retain(|a| a != id);
        p.skins.push(Skin { id: id.into(), by_hand });
        true
    }

    /// The skin stops being that person's, and they are not asked about it again.
    pub fn remove_skin(&mut self, person: &str, id: &str) {
        let Some(p) = self.person_mut(person) else { return };
        p.skins.retain(|s| s.id != id);
        if !p.rejected.iter().any(|a| a == id) {
            p.rejected.push(id.into());
        }
        for scan in self.screenshots.values_mut() {
            scan.faces.remove(id);
            scan.sightings.retain(|s| !(s.person == person && s.via == Via::Face && s.skin.as_deref() == Some(id)));
            for sighting in scan.sightings.iter_mut().filter(|s| s.person == person) {
                sighting.compared = 0;
                if sighting.skin.as_deref() == Some(id) {
                    sighting.skin = None;
                }
            }
        }
    }

    /// Names of the screenshots that person is in.
    pub fn screenshots_of(&self, person: &str) -> HashSet<&str> {
        let appears = |m: &ScanRecord| m.sightings.iter().any(|s| s.person == person && s.counts());
        self.screenshots.iter().filter(|(_, m)| appears(m)).map(|(n, _)| n.as_str()).collect()
    }

    /// In how many screenshots that skin was recognized on that person.
    pub fn screenshots_with_skin(&self, person: &str, skin: &str) -> usize {
        let con = |s: &Sighting| s.person == person && s.counts() && s.skin.as_deref() == Some(skin);
        self.screenshots.values().filter(|m| m.sightings.iter().any(con)).count()
    }

    /// What is worth asking, starting with what affects the most screenshots.
    pub fn questions(&self) -> Vec<Question> {
        let mut groups: BTreeMap<(&str, &str, bool), Vec<(f32, &String, Hit)>> = BTreeMap::new();
        for (screenshot, scan) in &self.screenshots {
            for sighting in scan.sightings.iter().filter(|s| s.answer.is_none()) {
                let (Some(skin), Some(person)) = (&sighting.skin, self.person(&sighting.person)) else { continue };
                let theirs = person.skins.iter().any(|s| s.id == *skin);
                let by_name = sighting.via == Via::Name;
                if theirs == by_name || person.rejected.contains(skin) {
                    continue;
                }
                let group = groups.entry((&person.name, skin, by_name)).or_default();
                group.push((sighting.similarity, screenshot, sighting.place));
            }
        }
        let mut questions: Vec<Question> = groups
            .into_iter()
            .map(|((person, skin, by_name), mut cases)| {
                cases.sort_by(|a, b| b.0.total_cmp(&a.0));
                Question {
                    doubt: if by_name { Doubt::NewSkin } else { Doubt::Nameless },
                    person: person.into(),
                    skin: skin.into(),
                    cases: cases.into_iter().map(|(_, screenshot, place)| (screenshot.clone(), place)).collect(),
                }
            })
            .collect();
        questions.sort_by_key(|p| (p.doubt == Doubt::Nameless, std::cmp::Reverse(p.cases.len())));
        questions
    }

    /// Answer to a question. `except` holds the screenshots where the answer is the opposite.
    pub fn answer(&mut self, question: &Question, yes: bool, except: &HashSet<String>) {
        match question.doubt {
            Doubt::NewSkin if yes => {
                self.add_skin(&question.person, &question.skin, false);
            }
            Doubt::NewSkin => {
                // As if it were taken away from them: wherever they seemed to wear it has to be
                // looked at again.
                self.remove_skin(&question.person, &question.skin);
            }
            Doubt::Nameless => {
                for (screenshot, place) in &question.cases {
                    let sightings = self.screenshots.get_mut(screenshot).map(|m| &mut m.sightings);
                    for sighting in sightings.into_iter().flatten() {
                        if sighting.person == question.person && sighting.via == Via::Face && sighting.place == *place {
                            sighting.answer = Some(yes != except.contains(screenshot));
                        }
                    }
                }
            }
        }
    }

    /// The user says that person is not in that screenshot.
    pub fn remove_screenshot(&mut self, person: &str, screenshot: &str) {
        let sightings = self.screenshots.get_mut(screenshot).map(|m| &mut m.sightings);
        for sighting in sightings.into_iter().flatten().filter(|s| s.person == person) {
            sighting.answer = Some(false);
        }
    }

    // ───────────────────────── what is left ─────────────────────────

    /// What is left to look at in that screenshot, or `None` if it is up to date.
    pub fn pending(&self, screenshot: &str) -> Option<Job> {
        let empty = ScanRecord::default();
        let scan = self.screenshots.get(screenshot).unwrap_or(&empty);
        let mut e = Job { screenshot: screenshot.into(), ..Job::default() };
        for p in &self.people {
            if !p.is_self && !scan.names.contains(&p.name) {
                e.names.push(p.name.clone());
            }
        }
        // Faces are searched for after names: if the name can be read, they are not needed.
        if e.names.is_empty() {
            for p in &self.people {
                let named_spots = || scan.sightings.iter().filter(|s| s.person == p.name && s.via == Via::Name);
                // Also where one was already recognized: the new one may fit better.
                let recheck = named_spots().filter(|s| face_is_visible(&s.place) && s.compared < p.skins.len());
                e.recheck.extend(recheck.map(|s| (p.name.clone(), s.place)));
                if named_spots().all(|s| s.answer == Some(false)) {
                    let missing = p.skins.iter().filter(|s| !scan.faces.contains(&s.id));
                    e.faces.extend(missing.map(|s| (p.name.clone(), s.id.clone())));
                }
            }
        }
        let de = |name: &String| {
            let skins = self.person(name).map(|p| p.skins.iter().map(|s| s.id.clone()).collect());
            (name.clone(), skins.unwrap_or_default())
        };
        e.skins = e.names.iter().chain(e.recheck.iter().map(|(n, _)| n)).map(de).collect();
        (!e.names.is_empty() || !e.recheck.is_empty() || !e.faces.is_empty()).then_some(e)
    }

    /// Stores what was found. Whatever the user changed in the meantime wins.
    pub fn record(&mut self, r: Outcome) {
        let people: HashSet<String> = self.people.iter().map(|p| p.name.clone()).collect();
        let skins: HashSet<String> = self.people.iter().flat_map(|p| &p.skins).map(|s| s.id.clone()).collect();
        let scan = self.screenshots.entry(r.job.screenshot).or_default();
        scan.names.extend(r.job.names.into_iter().filter(|n| people.contains(n)));
        scan.faces.extend(r.job.faces.into_iter().map(|(_, id)| id).filter(|id| skins.contains(id)));
        // What was rechecked stays rechecked even if the screenshot could not be opened: otherwise
        // it would be tried over and over.
        for (person, place) in &r.job.recheck {
            let compared = r.job.skins.get(person).map_or(0, Vec::len);
            for sighting in scan.sightings.iter_mut().filter(|s| s.person == *person && s.place == *place) {
                sighting.compared = compared;
            }
        }
        for fresh in r.sightings.into_iter().filter(|s| people.contains(&s.person)) {
            let same_place = |s: &Sighting| s.person == fresh.person && s.via == fresh.via && s.place == fresh.place;
            // A person can only be in one place: if two of their skins show up in the same
            // screenshot, the closest one stays.
            let rival = |s: &Sighting| fresh.via == Via::Face && s.via == Via::Face && s.person == fresh.person;
            match scan.sightings.iter_mut().find(|s| same_place(s) || rival(s)) {
                None => scan.sightings.push(fresh),
                // If none of theirs fits as well, the proposed one still stands.
                Some(old)
                    if same_place(old)
                        && old.skin.is_some()
                        && (fresh.skin.is_none() || fresh.similarity + IMPROVEMENT < old.similarity) => {}
                Some(old) if same_place(old) => *old = Sighting { answer: old.answer, ..fresh },
                Some(old) if old.answer.is_none() && old.similarity < fresh.similarity => *old = fresh,
                Some(_) => {}
            }
        }
    }
}

/// Whether the face below the name can be made out.
pub fn face_is_visible(place: &Hit) -> bool {
    place.scale >= MIN_FACE_SCALE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(x: f32) -> Hit {
        Hit { similarity: 0.9, x, y: 50.0, scale: 3.0, width: 40.0 }
    }

    fn sighting(person: &str, via: Via, x: f32, skin: Option<&str>) -> Sighting {
        let skin = skin.map(str::to_string);
        Sighting { person: person.into(), via, place: place(x), skin, similarity: 0.95, compared: 0, answer: None }
    }

    /// An album with Anna, whose name was read in `one.png` with the skin `pink`.
    fn with_anna() -> Album {
        let mut album = Album::default();
        assert!(album.add_person("Anna", false));
        let job = album.pending("one.png").unwrap();
        assert_eq!(job.names, ["Anna"]);
        album.record(Outcome { job, sightings: vec![sighting("Anna", Via::Name, 10.0, Some("pink"))] });
        album
    }

    #[test]
    fn another_skin_under_the_same_name_is_asked_and_joined() {
        let mut album = with_anna();
        assert!(album.screenshots_of("Anna").contains("one.png"), "the name is enough to group the screenshot");
        let questions = album.questions();
        assert_eq!(questions.len(), 1);
        assert_eq!((questions[0].doubt, questions[0].skin.as_str()), (Doubt::NewSkin, "pink"));
        album.answer(&questions[0], true, &HashSet::new());

        // A second skin: it is asked about too and both end up on the same person.
        let job = album.pending("two.png").unwrap();
        assert_eq!(job.skins["Anna"], ["pink"]);
        album.record(Outcome { job, sightings: vec![sighting("Anna", Via::Name, 10.0, Some("blue"))] });
        let questions = album.questions();
        assert_eq!(questions.len(), 1);
        album.answer(&questions[0], true, &HashSet::new());
        let skins: Vec<&str> = album.person("Anna").unwrap().skins.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(skins, ["pink", "blue"]);
        assert!(album.questions().is_empty());
        assert_eq!(album.screenshots_of("Anna").len(), 2);
    }

    #[test]
    fn what_is_not_theirs_is_never_asked_again() {
        let mut album = with_anna();
        let question = album.questions().remove(0);
        album.answer(&question, false, &HashSet::new());
        assert!(album.questions().is_empty());
        assert!(album.person("Anna").unwrap().skins.is_empty());
        assert!(album.screenshots_of("Anna").contains("one.png"), "the name is still theirs");
        // If it is added by hand later, the last word wins.
        assert!(album.add_skin("Anna", "pink", true));
        assert!(album.person("Anna").unwrap().rejected.is_empty());
    }

    #[test]
    fn a_nameless_face_does_not_count_until_confirmed() {
        let mut album = with_anna();
        album.add_skin("Anna", "pink", true);
        let faces = album.pending("one.png").unwrap().faces;
        assert!(faces.is_empty(), "their name was read there: no need to search for their face");
        for (screenshot, x) in [("two.png", 1.0), ("three.png", 2.0)] {
            let job = album.pending(screenshot).unwrap();
            album.record(Outcome { job, sightings: vec![] });
            let job = album.pending(screenshot).unwrap();
            assert_eq!(job.faces, [("Anna".to_string(), "pink".to_string())]);
            album.record(Outcome { job, sightings: vec![sighting("Anna", Via::Face, x, Some("pink"))] });
            assert_eq!(album.pending(screenshot), None);
        }
        assert_eq!(album.screenshots_of("Anna").len(), 1);
        let question = album.questions().remove(0);
        assert_eq!((question.doubt, question.cases.len()), (Doubt::Nameless, 2));
        album.answer(&question, true, &HashSet::from(["three.png".to_string()]));
        assert_eq!(album.screenshots_of("Anna"), HashSet::from(["one.png", "two.png"]));
        assert!(album.questions().is_empty());
        album.remove_screenshot("Anna", "one.png");
        assert_eq!(album.screenshots_of("Anna"), HashSet::from(["two.png"]));
    }

    #[test]
    fn of_two_skins_of_one_person_the_closest_wins() {
        let mut album = Album::default();
        album.add_person("Me_1", true);
        album.add_skin("Me_1", "a", true);
        album.add_skin("Me_1", "b", true);
        let job = album.pending("one.png").unwrap();
        let best = Sighting { similarity: 0.99, ..sighting("Me_1", Via::Face, 5.0, Some("b")) };
        album.record(Outcome { job, sightings: vec![sighting("Me_1", Via::Face, 4.0, Some("a")), best] });
        let questions = album.questions();
        assert_eq!(questions.len(), 1);
        assert_eq!(questions[0].skin, "b");
    }

    #[test]
    fn a_new_skin_is_compared_with_what_was_left_unrecognized() {
        let mut album = Album::default();
        album.add_person("Anna", false);
        let job = album.pending("one.png").unwrap();
        album.record(Outcome { job, sightings: vec![sighting("Anna", Via::Name, 10.0, None)] });
        assert_eq!(album.pending("one.png"), None);
        album.add_skin("Anna", "green", true);
        let job = album.pending("one.png").unwrap();
        assert_eq!((job.names.len(), job.faces.len()), (0, 0));
        assert_eq!(job.recheck, [("Anna".to_string(), place(10.0))]);
        let recognized = Sighting { compared: 1, ..sighting("Anna", Via::Name, 10.0, Some("green")) };
        album.record(Outcome { job, sightings: vec![recognized] });
        assert_eq!(album.screenshots["one.png"].sightings.len(), 1);
        assert_eq!(album.screenshots_with_skin("Anna", "green"), 1);
        assert_eq!(album.pending("one.png"), None);

        album.remove_skin("Anna", "green");
        assert_eq!(album.screenshots_with_skin("Anna", "green"), 0);
        assert!(album.screenshots_of("Anna").contains("one.png"));
    }

    #[test]
    fn after_a_no_it_is_compared_with_skins_added_later() {
        let mut album = with_anna();
        album.answer(&album.questions()[0].clone(), false, &HashSet::new());
        album.add_skin("Anna", "green", true);
        let job = album.pending("one.png").unwrap();
        assert_eq!(job.recheck.len(), 1);
        // The screenshot could not be opened: no point in insisting.
        album.record(Outcome { job, sightings: vec![] });
        assert_eq!(album.pending("one.png"), None);
    }

    #[test]
    fn a_proposal_stands_even_if_another_skin_is_added() {
        let mut album = with_anna();
        album.add_skin("Anna", "green", true);
        let job = album.pending("one.png").unwrap();
        let not_green = Sighting { compared: 1, ..sighting("Anna", Via::Name, 10.0, None) };
        album.record(Outcome { job, sightings: vec![not_green] });
        assert_eq!(album.pending("one.png"), None);
        assert_eq!(album.questions()[0].skin, "pink");
    }

    #[test]
    fn adding_another_skin_keeps_the_best_fit() {
        let mut album = with_anna();
        album.add_skin("Anna", "pink", true);
        for (skin, similarity, stays) in [("edited", 0.999, "edited"), ("other", 0.9, "edited")] {
            album.add_skin("Anna", skin, true);
            let job = album.pending("one.png").unwrap();
            let compared = album.people[0].skins.len();
            let seen_at = Sighting { similarity, compared, ..sighting("Anna", Via::Name, 10.0, Some(skin)) };
            album.record(Outcome { job, sightings: vec![seen_at] });
            assert_eq!(album.screenshots_with_skin("Anna", stays), 1);
            assert_eq!(album.pending("one.png"), None);
        }
    }

    #[test]
    fn whoever_takes_the_screenshots_is_only_searched_by_face() {
        let mut album = Album::default();
        album.add_person("Me_1", true);
        assert!(!album.add_person("me_1", false), "the same name in another case");
        assert_eq!(album.pending("one.png"), None);
        album.add_skin("Me_1", "mine", true);
        assert_eq!(album.pending("one.png").unwrap().faces.len(), 1);
    }

    #[test]
    fn saves_and_reads_back_the_same() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(FILE);
        let mut album = with_anna();
        album.add_skin("Anna", "pink", false);
        album.save(&file).unwrap();
        assert_eq!(Album::load(&file), album);
        album.remove_person("Anna");
        assert!(album.people.is_empty() && album.screenshots["one.png"].sightings.is_empty());
        std::fs::write(&file, "{broken").unwrap();
        assert_eq!(Album::load(&file), Album::default());
    }
}
