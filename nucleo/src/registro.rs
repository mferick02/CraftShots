//! Registro de las capturas ya juntadas.
//!
//! Sirve para no copiar dos veces el mismo archivo y para que una captura
//! que el usuario borró de la carpeta común no vuelva a aparecer.

use std::collections::HashMap;
use std::fs::Metadata;
use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::config::escribir_entero;
use crate::rutas;

#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct Registro {
    /// Carpeta de destino a la que pertenecen estas entradas. Si el usuario
    /// cambia de carpeta, el registro empieza de cero.
    pub destino: String,
    /// Archivo de origen (ruta, tamaño y fecha) → nombre que recibió en el destino.
    pub importadas: HashMap<String, String>,
}

impl Registro {
    pub fn cargar(archivo: &Path) -> Registro {
        std::fs::read_to_string(archivo)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn guardar(&self, archivo: &Path) -> io::Result<()> {
        let texto = serde_json::to_string(self).map_err(io::Error::other)?;
        escribir_entero(archivo, texto.as_bytes())
    }

    /// Identifica un archivo de origen por su ruta, tamaño y fecha de
    /// modificación: si el archivo se reemplaza por otro, cuenta como nuevo.
    pub fn clave(archivo: &Path, meta: &Metadata) -> String {
        format!("{}|{}|{}", rutas::clave(archivo), meta.len(), segundos(meta))
    }
}

/// Fecha de modificación en segundos desde 1970 (0 si no se puede leer).
pub fn segundos(meta: &Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
