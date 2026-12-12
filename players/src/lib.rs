//! Recognizes the players in the screenshots.
//!
//! There are two clues. The name floating above the head is always drawn with the same font, so it
//! is searched for as a known drawing ([`nametag`]). The skin is compared with the ones Minecraft
//! already stores on the computer ([`head`]). Everything is done right here: no screenshot leaves
//! the computer.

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
pub mod skin;

pub use font::Font;
pub use index::SkinIndex;
pub use picture::Picture;
