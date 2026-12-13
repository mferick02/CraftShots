//! CraftShots: gathers the screenshots of all your Minecraft instances in a single folder.
//!
//! The same program has several modes:
//!
//! - no arguments (or `--hidden`): background process with a tray icon;
//! - `--window`: the window, which the background process opens when needed;
//! - `--diagnose [file]`: writes which folders it finds and exits;
//! - `--check <folder>`: writes how many screenshots of that folder are missing from the library
//!   folder, without copying anything.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod background;
mod common;
mod protocol;
mod single_instance;
mod window;

use std::path::Path;
use std::time::Duration;

use craftshots_core::Environment;
use craftshots_core::engine::list_images;
use craftshots_core::processes::Detector;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| {
        args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).filter(|v| !v.starts_with("--")).cloned()
    };

    if has("--diagnose") {
        diagnose(value("--diagnose"));
    } else if has("--check") {
        check(value("--check"));
    } else if has("--window") {
        window::run(window::TestOptions {
            state: value("--state"),
            screenshot: value("--screenshot"),
            theme: value("--theme"),
            tab: value("--tab"),
            viewer: value("--viewer"),
            album: value("--album"),
            player: value("--player"),
            provenance: value("--provenance"),
            instance: value("--instance"),
        });
    } else {
        background::run(has("--hidden"));
    }
}

/// Compares a folder of hand-saved screenshots with the library folder and writes how many are
/// missing. Copies and changes nothing.
fn check(folder: Option<String>) {
    let env = Environment::from_system();
    let config = craftshots_core::Config::load(&env.config_dir().join(craftshots_core::engine::CONFIG_FILE));
    let (Some(folder), Some(destination)) = (folder, config.destination) else {
        eprintln!("Usage: craftshots --check <folder>  (with the library folder already chosen in the app)");
        return;
    };
    match craftshots_core::ImportJob::new(Path::new(&folder), &destination) {
        Ok(mut import_job) => {
            // Without a confirmation, the import stops once the check is done.
            while import_job.advance(Duration::from_millis(200)) {}
            println!("{}", serde_json::to_string_pretty(&import_job.state()).unwrap_or_default());
        }
        Err(e) => eprintln!("{e}"),
    }
}

/// Writes as JSON what the app sees on this computer, without copying or changing anything.
fn diagnose(file: Option<String>) {
    let env = Environment::from_system();
    let sources = craftshots_core::sources::discover(&env);
    let mut total = 0;
    let folders: Vec<serde_json::Value> = sources
        .iter()
        .map(|f| {
            let n = list_images(&f.folder, f.recursive).len();
            total += n;
            serde_json::json!({
                "launcher": f.launcher,
                "instance": f.name,
                "folder": f.folder,
                "exists": f.folder.is_dir(),
                "screenshots": n,
            })
        })
        .collect();
    let running = Detector::new().map(|mut d| d.poll()).unwrap_or_default();
    let report = serde_json::json!({
        "config": env.config_dir(),
        "suggested_destination": env.suggested_destination(),
        "folders": folders,
        "total_screenshots": total,
        "minecraft_running": running,
    });
    let text = serde_json::to_string_pretty(&report).unwrap_or_default();
    match file {
        Some(path) => {
            if let Err(e) = std::fs::write(&path, text) {
                eprintln!("Could not write {path}: {e}");
            }
        }
        None => println!("{text}"),
    }
}
