//! Core of CraftShots: finds Minecraft's `screenshots` folders and gathers their images in a single
//! folder. It has no interface.

pub mod activity;
pub mod config;
pub mod engine;
pub mod image;
pub mod import;
pub mod ledger;
pub mod library;
pub mod paths;
pub mod processes;
pub mod provenance;
pub mod sources;

pub use config::Config;
pub use engine::{Engine, Progress, Step, UiSource, UiState};
pub use import::{ImportJob, ImportPhase, UiImport};
pub use library::Screenshot;
pub use provenance::{Instance, Provenance};
pub use sources::{Environment, Origin, Source};
