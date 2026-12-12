//! Reconoce archivos de imagen y comprueba si ya terminaron de escribirse.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const FIRMA_PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const FIN_PNG: [u8; 12] = [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82];

/// Las capturas de Java son PNG; Bedrock y algunos mods guardan JPEG.
pub fn es_imagen(ruta: &Path) -> bool {
    match ruta.extension().and_then(|e| e.to_str()) {
        Some(ext) => {
            let ext = ext.to_ascii_lowercase();
            ext == "png" || ext == "jpg" || ext == "jpeg"
        }
        None => false,
    }
}

/// Comprueba que el archivo esté entero: que se pueda abrir y que tenga el
/// principio y el final que corresponden a su formato.
pub fn completa(ruta: &Path) -> bool {
    let Ok(mut archivo) = File::open(ruta) else {
        return false;
    };
    let Ok(tam) = archivo.metadata().map(|m| m.len()) else {
        return false;
    };
    let es_png = ruta
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    if es_png {
        if tam < (FIRMA_PNG.len() + FIN_PNG.len()) as u64 {
            return false;
        }
        let mut inicio = [0u8; 8];
        let mut fin = [0u8; 12];
        archivo.read_exact(&mut inicio).is_ok()
            && inicio == FIRMA_PNG
            && archivo.seek(SeekFrom::End(-12)).is_ok()
            && archivo.read_exact(&mut fin).is_ok()
            && fin == FIN_PNG
    } else {
        if tam < 4 {
            return false;
        }
        let mut inicio = [0u8; 2];
        let mut fin = [0u8; 2];
        archivo.read_exact(&mut inicio).is_ok()
            && inicio == [0xFF, 0xD8]
            && archivo.seek(SeekFrom::End(-2)).is_ok()
            && archivo.read_exact(&mut fin).is_ok()
            && fin == [0xFF, 0xD9]
    }
}

/// Bytes de un PNG de 1×1 (un píxel transparente); sirve para las pruebas.
pub fn png_minimo() -> Vec<u8> {
    let mut v = FIRMA_PNG.to_vec();
    // IHDR: 1×1, 8 bits, RGBA
    v.extend_from_slice(&[0, 0, 0, 13, b'I', b'H', b'D', b'R']);
    v.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]);
    v.extend_from_slice(&[0x1F, 0x15, 0xC4, 0x89]);
    // IDAT
    v.extend_from_slice(&[0, 0, 0, 10, b'I', b'D', b'A', b'T']);
    v.extend_from_slice(&[0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01]);
    v.extend_from_slice(&[0x0D, 0x0A, 0x2D, 0xB4]);
    v.extend_from_slice(&FIN_PNG);
    v
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn reconoce_extensiones() {
        assert!(es_imagen(Path::new("2026-12-09_14.32.05.png")));
        assert!(es_imagen(Path::new("a.JPEG")));
        assert!(!es_imagen(Path::new("a.json")));
        assert!(!es_imagen(Path::new("screenshots")));
    }

    #[test]
    fn png_a_medio_escribir_no_esta_completo() {
        let tmp = tempfile::tempdir().unwrap();
        let ruta = tmp.path().join("a.png");
        let bytes = png_minimo();
        std::fs::write(&ruta, &bytes[..bytes.len() - 5]).unwrap();
        assert!(!completa(&ruta));
        std::fs::write(&ruta, &bytes).unwrap();
        assert!(completa(&ruta));
    }

    #[test]
    fn jpeg_completo() {
        let tmp = tempfile::tempdir().unwrap();
        let ruta = tmp.path().join("a.jpeg");
        std::fs::write(&ruta, [0xFF, 0xD8, 1, 2, 3]).unwrap();
        assert!(!completa(&ruta));
        std::fs::write(&ruta, [0xFF, 0xD8, 1, 2, 3, 0xFF, 0xD9]).unwrap();
        assert!(completa(&ruta));
    }
}
