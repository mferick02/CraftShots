//! Reconoce a los jugadores que salen en las capturas.
//!
//! Hay dos pistas. El nombre que flota sobre la cabeza siempre se dibuja con
//! la misma letra, así que se busca como un dibujo conocido ([`etiqueta`]). La
//! skin se compara con las que Minecraft ya guarda en el equipo ([`cabeza`]).
//! Todo se hace aquí mismo: ninguna captura sale del equipo.

pub mod album;
pub mod analisis;
pub mod cabeza;
pub mod etiqueta;
pub mod fft;
pub mod foto;
pub mod indice;
pub mod letra;
pub mod recursos;
pub mod registros;
pub mod rostro;
pub mod skin;

pub use foto::Foto;
pub use indice::Indice;
pub use letra::Letra;
