//! Which instance each screenshot in the library folder came from.
//!
//! The ledger keeps where every collected file was. That folder is the one of an instance that is
//! still known or, if the instance is gone, its path often still says what it was called.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::ledger::Ledger;
use crate::sources::Source;

/// Folders in which launchers keep one folder per instance, with its name.
const SHELVES: [&str; 3] = ["instances", "profiles", "modpacks"];

/// An instance of the game, as the user knows it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instance {
    pub name: String,
    /// Empty if the instance is gone: only its folder is known.
    pub launcher: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Provenance {
    /// The instances screenshots were collected from, by name.
    pub instances: Vec<Instance>,
    /// Name of a screenshot in the library folder → place of its instance in `instances`.
    pub screenshots: HashMap<String, usize>,
}

impl Provenance {
    /// `sources` are the folders known now, whether they are being collected from or not.
    pub fn build<'a>(ledger: &Ledger, sources: impl IntoIterator<Item = &'a Source>) -> Provenance {
        let sources: Vec<&Source> = sources.into_iter().collect();
        // Always in the same order: two files may have ended up as one screenshot.
        let mut collected: Vec<(&String, &String)> = ledger.imported.iter().collect();
        collected.sort();
        let mut found: HashMap<&str, (bool, Instance)> = HashMap::new();
        for (key, screenshot) in collected {
            let Some(path) = Ledger::path(key) else { continue };
            let known = sources.iter().filter(|s| is_inside(path, &s.id)).max_by_key(|s| s.id.len());
            let instance = match known {
                Some(source) => Instance { name: source.name.clone(), launcher: source.launcher.clone() },
                None => match name_in(path) {
                    Some(name) => Instance { name, launcher: String::new() },
                    None => continue,
                },
            };
            // An instance that is still there says more than a path.
            let settled = found.get(screenshot.as_str()).is_some_and(|(is_known, _)| *is_known || known.is_none());
            if !settled {
                found.insert(screenshot, (known.is_some(), instance));
            }
        }
        let by_name = |i: &&Instance| (i.name.to_lowercase(), i.launcher.to_lowercase());
        let unique: BTreeSet<&Instance> = found.values().map(|(_, instance)| instance).collect();
        let mut instances: Vec<&Instance> = unique.into_iter().collect();
        instances.sort_by_cached_key(by_name);
        let place = |instance: &Instance| instances.iter().position(|i| *i == instance);
        let screenshots = found.iter().filter_map(|(name, (_, i))| Some((name.to_string(), place(i)?))).collect();
        Provenance { instances: instances.into_iter().cloned().collect(), screenshots }
    }

    /// The instance a screenshot of the library folder came from, if it can be told.
    pub fn of(&self, screenshot: &str) -> Option<&Instance> {
        self.instances.get(*self.screenshots.get(screenshot)?)
    }
}

/// Whether the file of that path is in the folder with that key, at any depth.
fn is_inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.starts_with(['\\', '/']))
}

/// What an instance was called, going by where its screenshots were.
fn name_in(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split(['\\', '/']).collect();
    let screenshots = parts.iter().rposition(|p| p.eq_ignore_ascii_case("screenshots"))?;
    let is_shelf = |part: &&str| SHELVES.iter().any(|shelf| part.eq_ignore_ascii_case(shelf));
    let shelf = parts[..screenshots].iter().rposition(is_shelf)?;
    parts[shelf + 1..screenshots].first().map(|name| name.to_string())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::sources::Origin;

    fn ledger(collected: &[(&str, &str)]) -> Ledger {
        let imported = collected.iter().map(|(from, name)| (format!("{from}|120|1700000000"), name.to_string()));
        Ledger { destination: String::new(), imported: imported.collect() }
    }

    fn source(name: &str, launcher: &str, folder: &str) -> Source {
        Source {
            id: folder.to_string(),
            name: name.to_string(),
            launcher: launcher.to_string(),
            folder: Path::new(folder).to_path_buf(),
            origin: Origin::Launcher,
            recursive: false,
        }
    }

    #[test]
    fn each_screenshot_is_from_the_instance_whose_folder_it_was_in() {
        let ledger = ledger(&[
            (r"c:\prism\instances\one\minecraft\screenshots\a.png", "a.png"),
            (r"c:\prism\instances\one\minecraft\screenshots\b.png", "b (Fabric 26.2).png"),
            (r"c:\games\.minecraft\screenshots\c.png", "c.png"),
            (r"c:\games\.minecraft\screenshotsold\d.png", "d.png"),
        ]);
        let sources = [
            source("Fabric 26.2", "Prism Launcher", r"c:\prism\instances\one\minecraft\screenshots"),
            source("Minecraft", "Official launcher", r"c:\games\.minecraft\screenshots"),
            source("Empty", "Prism Launcher", r"c:\prism\instances\two\minecraft\screenshots"),
        ];
        let p = Provenance::build(&ledger, &sources);
        let names: Vec<&str> = p.instances.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Fabric 26.2", "Minecraft"], "only those with screenshots, by name");
        assert_eq!(p.of("a.png").map(|i| i.launcher.as_str()), Some("Prism Launcher"));
        assert_eq!(p.of("b (Fabric 26.2).png"), p.of("a.png"));
        assert_eq!(p.of("c.png").map(|i| i.name.as_str()), Some("Minecraft"));
        assert_eq!(p.of("d.png"), None, "a folder that only starts the same is another one");
        assert_eq!(p.of("never collected.png"), None);
    }

    #[test]
    fn an_instance_that_is_gone_is_named_after_its_folder() {
        let ledger = ledger(&[
            (r"c:\prism\instances\old world\.minecraft\screenshots\a.png", "a.png"),
            (r"c:\users\me\curseforge\minecraft\instances\big pack\screenshots\b.png", "b.png"),
            ("/home/me/.local/share/ModrinthApp/profiles/Farm/screenshots/c.png", "c.png"),
            (r"c:\copies\screenshots\d.png", "d.png"),
            // The same image, taken from two places: the instance that is still there says more.
            (r"c:\prism\instances\old world\.minecraft\screenshots\e.png", "e.png"),
            (r"c:\prism\instances\one\minecraft\screenshots\e.png", "e.png"),
        ]);
        let sources = [source("Fabric 26.2", "Prism Launcher", r"c:\prism\instances\one\minecraft\screenshots")];
        let p = Provenance::build(&ledger, &sources);
        let gone = |name: &str| Instance { name: name.to_string(), launcher: String::new() };
        assert_eq!(p.of("a.png"), Some(&gone("old world")));
        assert_eq!(p.of("b.png"), Some(&gone("big pack")));
        assert_eq!(p.of("c.png"), Some(&gone("Farm")));
        assert_eq!(p.of("d.png"), None, "a folder of any other kind says nothing");
        assert_eq!(p.of("e.png").map(|i| i.name.as_str()), Some("Fabric 26.2"));
    }
}
