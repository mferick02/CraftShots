//! Recognizes the players in the screenshots by the name floating above their head.
//!
//! The game always draws those names with the same font, so they can be read without knowing them
//! ([`reader`]) and told from the other texts on screen ([`nametag`]). Putting together what is
//! seen in all the screenshots tells who is who ([`registry`]). Everything is done right here: no
//! screenshot leaves the computer.

pub mod album;
pub mod analysis;
mod extremes;
pub mod font;
pub mod game_files;
pub mod logs;
pub mod nametag;
pub mod picture;
pub mod reader;
pub mod registry;

pub use font::Font;
pub use picture::Picture;
