//! Núcleo de CraftShots: encuentra las carpetas `screenshots` de Minecraft
//! y junta sus imágenes en una sola carpeta. No tiene interfaz.

pub mod actividad;
pub mod biblioteca;
pub mod config;
pub mod fuentes;
pub mod imagen;
pub mod motor;
pub mod procesos;
pub mod registro;
pub mod rutas;
pub mod traer;

pub use biblioteca::Captura;
pub use config::Config;
pub use fuentes::{Entorno, Fuente, Origen};
pub use motor::{EstadoUi, FuenteUi, Motor, Paso, Progreso};
pub use traer::{FaseTraer, TraerUi, Traida};
