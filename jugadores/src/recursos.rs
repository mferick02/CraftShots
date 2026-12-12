//! Lo que Minecraft ya tiene guardado en el equipo y sirve para reconocer
//! jugadores: su letra, las skins que ha visto y los registros de partida.

use std::path::{Path, PathBuf};

use craftshots_core::Entorno;
use craftshots_core::fuentes::descubrir;

#[derive(Default, Debug)]
pub struct Recursos {
    /// Archivos `.jar` del juego, donde está la letra.
    pub jars: Vec<PathBuf>,
    /// Carpetas `assets/skins`.
    pub skins: Vec<PathBuf>,
    /// Carpetas `logs` de cada instancia.
    pub registros: Vec<PathBuf>,
}

impl Recursos {
    pub fn buscar(env: &Entorno) -> Recursos {
        let mut r = Recursos::default();
        for raiz in raices(env) {
            let skins = raiz.join("assets/skins");
            if skins.is_dir() {
                r.skins.push(skins);
            }
            for (dir, sub) in [("versions", ""), ("libraries/com/mojang/minecraft", "client")] {
                for version in carpetas_en(&raiz.join(dir)) {
                    let jars = archivos_en(&version).filter(|p| {
                        let nombre = p.file_name().unwrap_or_default().to_string_lossy();
                        nombre.ends_with(".jar") && nombre.contains(sub)
                    });
                    r.jars.extend(jars);
                }
            }
        }
        for fuente in descubrir(env) {
            if let Some(logs) = fuente.carpeta.parent().map(|juego| juego.join("logs")).filter(|d| d.is_dir()) {
                r.registros.push(logs);
            }
        }
        r
    }
}

/// Carpetas donde los launchers guardan lo que comparten todas sus instancias.
fn raices(env: &Entorno) -> Vec<PathBuf> {
    let mut lista = Vec::new();
    if let Some(d) = &env.appdata {
        let propias = [
            ".minecraft",
            "PrismLauncher",
            "PolyMC",
            "ModrinthApp/meta",
            "com.modrinth.theseus/meta",
            "ATLauncher",
            "gdlauncher_next/datastore",
        ];
        lista.extend(propias.iter().map(|s| d.join(s)));
    }
    if let Some(d) = &env.home {
        let propias = [
            ".minecraft",
            ".lunarclient/shared",
            "curseforge/minecraft/Install",
            ".local/share/PrismLauncher",
            ".local/share/PolyMC",
            ".local/share/ModrinthApp/meta",
            "Library/Application Support/minecraft",
            "Library/Application Support/PrismLauncher",
            "Library/Application Support/ModrinthApp/meta",
        ];
        lista.extend(propias.iter().map(|s| d.join(s)));
    }
    lista.retain(|d| d.is_dir());
    lista
}

pub(crate) fn carpetas_en(dir: &Path) -> Vec<PathBuf> {
    let Ok(entradas) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut lista: Vec<PathBuf> = entradas.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    lista.sort();
    lista
}

pub(crate) fn archivos_en(dir: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file())
}
