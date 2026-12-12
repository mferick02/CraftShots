//! Preferencias del usuario, guardadas como JSON.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fuentes::Origen;
use crate::motor::{ARCHIVO_ACTIVIDAD, ARCHIVO_CONFIG, ARCHIVO_REGISTRO};

/// Una carpeta de capturas que no sale del escaneo de launchers: la añadió
/// el usuario a mano o se detectó con el juego en marcha.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FuenteGuardada {
    pub carpeta: PathBuf,
    pub nombre: String,
    pub launcher: String,
    pub origen: Origen,
    #[serde(default)]
    pub recursiva: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Carpeta donde se juntan las capturas. Sin ella la app no copia nada.
    pub destino: Option<PathBuf>,
    /// Mover las capturas nuevas en vez de copiarlas.
    pub mover: bool,
    /// Añadir el nombre de la instancia al nombre del archivo.
    pub sufijo_instancia: bool,
    pub fuentes_extra: Vec<FuenteGuardada>,
    /// Identificadores de las carpetas que el usuario desactivó.
    pub desactivadas: Vec<String>,
}

impl Config {
    pub fn cargar(archivo: &Path) -> Config {
        fs::read_to_string(archivo)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn guardar(&self, archivo: &Path) -> io::Result<()> {
        let texto = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        escribir_entero(archivo, texto.as_bytes())
    }
}

/// Trae la configuración de cuando la app tenía otro nombre, para no volver a
/// pedir la carpeta ni olvidar lo ya juntado. Solo la primera vez: si la nueva
/// ya existe no hace nada. La carpeta anterior se queda como estaba.
pub fn heredar(anterior: &Path, nueva: &Path) -> io::Result<bool> {
    if nueva.join(ARCHIVO_CONFIG).exists() || !anterior.join(ARCHIVO_CONFIG).is_file() {
        return Ok(false);
    }
    // La configuración va al final: es la que indica que la herencia está completa.
    for nombre in [ARCHIVO_REGISTRO, ARCHIVO_ACTIVIDAD, ARCHIVO_CONFIG] {
        match fs::read(anterior.join(nombre)) {
            Ok(datos) => escribir_entero(&nueva.join(nombre), &datos)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

/// Escribe primero en un archivo temporal y luego lo renombra, para no dejar
/// un archivo a medias si la app se cierra durante la escritura.
pub fn escribir_entero(archivo: &Path, datos: &[u8]) -> io::Result<()> {
    if let Some(padre) = archivo.parent() {
        fs::create_dir_all(padre)?;
    }
    let mut temporal = archivo.as_os_str().to_os_string();
    temporal.push(".tmp");
    let temporal = PathBuf::from(temporal);
    fs::write(&temporal, datos)?;
    fs::rename(&temporal, archivo)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn guarda_y_carga() {
        let tmp = tempfile::tempdir().unwrap();
        let archivo = tmp.path().join("sub").join("config.json");
        let mut c = Config::default();
        c.destino = Some(tmp.path().join("fotos"));
        c.mover = true;
        c.desactivadas.push("x".into());
        c.guardar(&archivo).unwrap();
        assert_eq!(Config::cargar(&archivo), c);
    }

    #[test]
    fn hereda_la_configuracion_del_nombre_anterior_una_sola_vez() {
        let tmp = tempfile::tempdir().unwrap();
        let (anterior, nueva) = (tmp.path().join("CapturasMC"), tmp.path().join("CraftShots"));
        assert!(!heredar(&anterior, &nueva).unwrap(), "sin nada que heredar");
        assert!(!nueva.exists());

        let c = Config { destino: Some(tmp.path().join("fotos")), mover: true, ..Config::default() };
        c.guardar(&anterior.join(ARCHIVO_CONFIG)).unwrap();
        fs::write(anterior.join(ARCHIVO_REGISTRO), "{}").unwrap();
        assert!(heredar(&anterior, &nueva).unwrap());
        assert_eq!(Config::cargar(&nueva.join(ARCHIVO_CONFIG)), c);
        assert!(nueva.join(ARCHIVO_REGISTRO).exists());
        assert!(anterior.join(ARCHIVO_CONFIG).exists(), "la anterior se queda como estaba");

        Config::default().guardar(&nueva.join(ARCHIVO_CONFIG)).unwrap();
        assert!(!heredar(&anterior, &nueva).unwrap(), "no pisa lo que ya hay");
        assert_eq!(Config::cargar(&nueva.join(ARCHIVO_CONFIG)), Config::default());
    }

    #[test]
    fn archivo_roto_da_valores_por_defecto() {
        let tmp = tempfile::tempdir().unwrap();
        let archivo = tmp.path().join("config.json");
        std::fs::write(&archivo, "{ esto no es json").unwrap();
        assert_eq!(Config::cargar(&archivo), Config::default());
    }
}
