//! Bitácora en texto de lo que hace la app, para poder revisar qué pasó.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

const TAM_MAXIMO: u64 = 512 * 1024;

pub struct Actividad {
    archivo: PathBuf,
}

impl Actividad {
    pub fn nueva(archivo: &Path) -> Actividad {
        // Si la bitácora creció demasiado, se queda con la segunda mitad.
        if let Ok(meta) = fs::metadata(archivo) {
            if meta.len() > TAM_MAXIMO {
                if let Ok(bytes) = fs::read(archivo) {
                    let mitad = bytes.len() / 2;
                    let corte = bytes[mitad..]
                        .iter()
                        .position(|b| *b == b'\n')
                        .map(|i| mitad + i + 1)
                        .unwrap_or(0);
                    let _ = fs::write(archivo, &bytes[corte..]);
                }
            }
        }
        Actividad { archivo: archivo.to_path_buf() }
    }

    pub fn anotar(&self, texto: &str) {
        if let Some(padre) = self.archivo.parent() {
            let _ = fs::create_dir_all(padre);
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&self.archivo) {
            let ahora = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
            let _ = writeln!(f, "{ahora}  {texto}");
        }
    }
}
