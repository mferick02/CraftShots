//! Recognizes the players in the screenshots.
//!
//! There are two clues. The name floating above the head is always drawn with the same font, so it
//! can be read without knowing it ([`reader`]) and searched for where it is hard to make out
//! ([`nametag`]). The skin is compared with the ones Minecraft already stores on the computer
//! ([`head`]). Putting together what is seen in all the screenshots tells who is who
//! ([`registry`]). Everything is done right here: no screenshot leaves the computer.

pub mod album;
pub mod analysis;
pub mod face_search;
pub mod fft;
pub mod font;
pub mod game_files;
pub mod head;
pub mod index;
pub mod logs;
pub mod nametag;
pub mod picture;
pub mod reader;
pub mod registry;
pub mod skin;

pub use font::Font;
pub use index::SkinIndex;
pub use picture::Picture;
