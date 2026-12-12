//! Trabajo con archivos que no debe frenar la ventana: listar la carpeta
//! común y mandar capturas a la papelera o sacarlas de ella.
//!
//! Lo hace todo un solo hilo, en orden: así una lista pedida después de
//! borrar nunca trae de vuelta la captura borrada.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use craftshots_core::{Captura, biblioteca};
use eframe::egui;

#[derive(Debug, PartialEq)]
pub enum Tarea {
    Listar(PathBuf),
    Eliminar(PathBuf),
    Restaurar(PathBuf),
}

#[derive(Debug)]
pub enum Hecho {
    /// Carpeta listada y sus capturas.
    Lista(PathBuf, Vec<Captura>),
    Eliminada(PathBuf, Result<(), String>),
    Restaurada(PathBuf, Result<(), String>),
}

pub fn arrancar(ctx: egui::Context) -> (Sender<Tarea>, Receiver<Hecho>) {
    let (pedir, pedidos) = channel();
    let (contar, hechos) = channel();
    std::thread::spawn(move || {
        for tarea in pedidos {
            let hecho = match tarea {
                Tarea::Listar(carpeta) => {
                    let lista = biblioteca::listar(&carpeta);
                    Hecho::Lista(carpeta, lista)
                }
                Tarea::Eliminar(ruta) => {
                    let resultado = eliminar(&ruta);
                    Hecho::Eliminada(ruta, resultado)
                }
                Tarea::Restaurar(ruta) => {
                    let resultado = restaurar(&ruta);
                    Hecho::Restaurada(ruta, resultado)
                }
            };
            if contar.send(hecho).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    (pedir, hechos)
}

/// Manda una captura a la papelera de reciclaje.
fn eliminar(ruta: &Path) -> Result<(), String> {
    if !ruta.exists() {
        return Ok(()); // ya la borraron por otro lado
    }
    trash::delete(ruta).map_err(|e| e.to_string())
}

/// Devuelve a su sitio la captura que se borró de esa ruta.
#[cfg(windows)]
fn restaurar(ruta: &Path) -> Result<(), String> {
    use craftshots_core::rutas;
    let clave = rutas::clave(ruta);
    let borrada = trash::os_limited::list()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|item| rutas::clave(&item.original_path()) == clave)
        .max_by_key(|item| item.time_deleted)
        .ok_or("ya no está en la papelera")?;
    trash::os_limited::restore_all([borrada]).map_err(|e| e.to_string())?;
    if ruta.exists() { Ok(()) } else { Err("Windows no la devolvió a su carpeta".into()) }
}

#[cfg(not(windows))]
fn restaurar(_ruta: &Path) -> Result<(), String> {
    Err("solo disponible en Windows".into())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Usa la papelera de verdad (y la deja como estaba), así que hay que pedirla:
    /// `cargo test -p craftshots -- --ignored`
    #[test]
    #[ignore]
    fn la_papelera_guarda_y_devuelve_una_captura() {
        let tmp = tempfile::tempdir().unwrap();
        let ruta = craftshots_core::rutas::normalizar(tmp.path()).join("2026-12-09_14.32.05 (prueba ñ).png");
        std::fs::write(&ruta, b"contenido").unwrap();
        eliminar(&ruta).unwrap();
        assert!(!ruta.exists());
        restaurar(&ruta).unwrap();
        assert_eq!(std::fs::read(&ruta).unwrap(), b"contenido");
        assert!(restaurar(&ruta).is_err(), "ya no queda nada que recuperar");
    }
}
