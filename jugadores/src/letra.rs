//! La letra de Minecraft. No viene con la app: se lee del juego instalado.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

const EN_EL_JAR: &str = "assets/minecraft/textures/font/ascii.png";
/// Alto de una letra, en sus propios píxeles.
pub const ALTO: usize = 8;

/// El dibujo de cada carácter, por filas: el bit 0 es el píxel de la izquierda.
pub struct Letra {
    dibujos: [[u8; ALTO]; 128],
    anchos: [u8; 128],
}

/// Un texto dibujado, un byte por píxel (0 o 1).
#[derive(Clone)]
pub struct Dibujo {
    pub ancho: usize,
    pub puntos: Vec<bool>,
}

impl Letra {
    /// La letra del primer juego instalado que la tenga.
    pub fn del_juego(jars: &[PathBuf]) -> Option<Letra> {
        jars.iter().find_map(|jar| Letra::de_jar(jar))
    }

    fn de_jar(jar: &Path) -> Option<Letra> {
        let mut zip = zip::ZipArchive::new(File::open(jar).ok()?).ok()?;
        let mut png = Vec::new();
        zip.by_name(EN_EL_JAR).ok()?.read_to_end(&mut png).ok()?;
        Letra::de_png(&png)
    }

    /// De la hoja de 16 × 16 caracteres que trae el juego.
    pub fn de_png(png: &[u8]) -> Option<Letra> {
        let hoja = image::load_from_memory(png).ok()?.into_rgba8();
        let celda = hoja.width() as usize / 16;
        if celda < ALTO || hoja.height() != hoja.width() {
            return None;
        }
        // Un paquete de texturas puede traerla más grande: se mira el centro de cada punto.
        let paso = celda / ALTO;
        let mut letra = Letra { dibujos: [[0; ALTO]; 128], anchos: [0; 128] };
        for c in 33..127 {
            let (cx, cy) = ((c % 16) * celda, (c / 16) * celda);
            for y in 0..ALTO {
                for x in 0..ALTO {
                    let (px, py) = (cx + x * paso + paso / 2, cy + y * paso + paso / 2);
                    if hoja.get_pixel(px as u32, py as u32)[3] > 127 {
                        letra.dibujos[c][y] |= 1 << x;
                        letra.anchos[c] = letra.anchos[c].max(x as u8 + 1);
                    }
                }
            }
        }
        letra.anchos[b' ' as usize] = 3;
        Some(letra)
    }

    /// Escribe un texto en una línea. `None` si algún carácter no está en la letra.
    pub fn escribir(&self, texto: &str) -> Option<Dibujo> {
        let caracteres: Vec<usize> = texto.chars().map(|c| c as usize).collect();
        if caracteres.is_empty() || caracteres.iter().any(|&c| c >= 128 || self.anchos[c] == 0) {
            return None;
        }
        let ancho = caracteres.iter().map(|&c| self.anchos[c] as usize + 1).sum::<usize>() - 1;
        let mut puntos = vec![false; ancho * ALTO];
        let mut x0 = 0;
        for c in caracteres {
            for (y, fila) in self.dibujos[c].iter().enumerate() {
                for x in (0..ALTO).filter(|x| fila >> x & 1 == 1) {
                    puntos[y * ancho + x0 + x] = true;
                }
            }
            x0 += self.anchos[c] as usize + 1;
        }
        Some(Dibujo { ancho, puntos })
    }
}

#[cfg(test)]
pub mod pruebas {
    use super::*;

    /// Una letra inventada para las pruebas: cada carácter es un dibujo distinto de 5 × 7.
    pub fn inventada() -> Letra {
        let mut letra = Letra { dibujos: [[0; ALTO]; 128], anchos: [0; 128] };
        for c in 33..127usize {
            let mut azar = (c as u32).wrapping_mul(2_654_435_761);
            for y in 0..7 {
                azar ^= azar << 13;
                azar ^= azar >> 17;
                azar ^= azar << 5;
                letra.dibujos[c][y] = (azar >> 8) as u8 & 0b11111;
            }
            letra.dibujos[c][0] |= 0b10001;
            letra.anchos[c] = 5;
        }
        letra.anchos[b' ' as usize] = 3;
        letra
    }

    #[test]
    fn un_texto_ocupa_la_suma_de_sus_letras() {
        let letra = inventada();
        let d = letra.escribir("ab").unwrap();
        assert_eq!((d.ancho, d.puntos.len()), (11, 88));
        assert!((0..ALTO).all(|y| !d.puntos[y * 11 + 5]), "entre letras queda un hueco");
        assert!(letra.escribir("ñ").is_none());
        assert!(letra.escribir("").is_none());
    }
}
