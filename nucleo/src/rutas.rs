//! Utilidades para comparar y limpiar rutas.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Devuelve la ruta absoluta y resuelta (sin enlaces ni prefijos `\\?\`).
///
/// Si la ruta todavía no existe, resuelve el antepasado más cercano que sí
/// exista y le añade el resto, para que el resultado no cambie el día que
/// la carpeta se cree.
pub fn normalizar(ruta: &Path) -> PathBuf {
    let absoluta = if ruta.is_absolute() {
        ruta.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|d| d.join(ruta))
            .unwrap_or_else(|_| ruta.to_path_buf())
    };
    let mut resto: Vec<OsString> = Vec::new();
    let mut actual: &Path = &absoluta;
    loop {
        if let Ok(resuelta) = dunce::canonicalize(actual) {
            let mut r = resuelta;
            for parte in resto.iter().rev() {
                r.push(parte);
            }
            return r;
        }
        match (actual.parent(), actual.file_name()) {
            (Some(padre), Some(nombre)) => {
                resto.push(nombre.to_os_string());
                actual = padre;
            }
            _ => return absoluta.components().collect(),
        }
    }
}

/// Clave de texto para comparar rutas ya normalizadas.
/// En Windows no distingue mayúsculas de minúsculas.
pub fn clave(ruta: &Path) -> String {
    let texto = ruta.to_string_lossy();
    if cfg!(windows) {
        texto.replace('/', "\\").trim_end_matches('\\').to_lowercase()
    } else {
        texto.trim_end_matches('/').to_string()
    }
}

/// Indica si `ruta` es `base` o está dentro de ella (ambas normalizadas).
pub fn dentro_de(ruta: &Path, base: &Path) -> bool {
    let r = clave(ruta);
    let b = clave(base);
    if r == b {
        return true;
    }
    let sep = if cfg!(windows) { '\\' } else { '/' };
    r.starts_with(&b) && r[b.len()..].starts_with(sep)
}

/// Carpetas de este equipo que OneDrive mantiene sincronizadas con la nube.
pub fn raices_nube() -> Vec<PathBuf> {
    ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
        .iter()
        .filter_map(std::env::var_os)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// Indica si `ruta` está en una carpeta que se sincroniza con la nube.
pub fn en_nube(ruta: &Path) -> bool {
    dentro_de_alguna(ruta, &raices_nube())
}

/// Indica si `ruta` es alguna de las `bases` o está dentro de una de ellas.
pub fn dentro_de_alguna(ruta: &Path, bases: &[PathBuf]) -> bool {
    bases.iter().any(|base| dentro_de(ruta, base))
}

/// Quita de un nombre los caracteres que Windows no admite en archivos.
pub fn nombre_seguro(nombre: &str) -> String {
    let limpio: String = nombre
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let limpio = limpio.trim().trim_end_matches('.').trim();
    let corto: String = limpio.chars().take(48).collect();
    let corto = corto.trim().to_string();
    if corto.is_empty() { "instancia".to_string() } else { corto }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn normaliza_carpetas_que_aun_no_existen() {
        let tmp = tempfile::tempdir().unwrap();
        let base = normalizar(tmp.path());
        let futura = tmp.path().join("juego").join("screenshots");
        assert_eq!(normalizar(&futura), base.join("juego").join("screenshots"));
        std::fs::create_dir_all(&futura).unwrap();
        assert_eq!(normalizar(&futura), base.join("juego").join("screenshots"));
    }

    #[test]
    fn dentro_de_no_confunde_prefijos() {
        let a = Path::new(if cfg!(windows) { "C:\\fotos\\mc" } else { "/fotos/mc" });
        let b = Path::new(if cfg!(windows) { "C:\\fotos\\mc2" } else { "/fotos/mc2" });
        let hijo = a.join("x");
        assert!(dentro_de(&hijo, a));
        assert!(dentro_de(a, a));
        assert!(!dentro_de(b, a));
    }

    #[test]
    fn reconoce_carpetas_dentro_de_la_nube() {
        let raiz = PathBuf::from(if cfg!(windows) { "C:\\Users\\Ana\\OneDrive" } else { "/home/ana/OneDrive" });
        let otra = Path::new(if cfg!(windows) { "C:\\Users\\Ana\\OneDrive viejo\\x" } else { "/home/ana/OneDrive viejo/x" });
        assert!(dentro_de_alguna(&raiz.join("Pictures").join("Minecraft"), std::slice::from_ref(&raiz)));
        assert!(!dentro_de_alguna(otra, std::slice::from_ref(&raiz)));
        assert!(!dentro_de_alguna(&raiz, &[]));
    }

    #[test]
    fn nombre_seguro_limpia_caracteres() {
        assert_eq!(nombre_seguro("Fabric: 1.21/x?"), "Fabric_ 1.21_x_");
        assert_eq!(nombre_seguro("  ..  "), "instancia");
    }
}
