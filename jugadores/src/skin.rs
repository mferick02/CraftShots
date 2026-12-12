//! Las skins: los archivos de Minecraft con la ropa y la cara de un jugador.

use image::RgbaImage;

use crate::cabeza::Vista;

/// Puntos por lado de la cara.
pub const LADO: usize = 8;
pub const PUNTOS: usize = LADO * LADO;
/// Dónde está la cara en el archivo; la capa exterior (pelo, gorro) va 32 puntos a la derecha.
const SITIO: u32 = 8;
const CAPA: u32 = 32;
/// Las caras de verdad pasan de 0,4; un antifaz de lado a lado se queda en 0.
const DIBUJO_MINIMO: f32 = 0.15;

/// La cara de una skin, con la capa exterior ya puesta.
#[derive(Clone, PartialEq, Debug)]
pub struct Cara {
    pub colores: [[u8; 3]; PUNTOS],
    /// Puntos que son de la capa exterior, que sobresale un poco.
    pub sobresale: u64,
}

impl Cara {
    /// `None` si la imagen no es una skin (por ejemplo, una capa).
    pub fn de_skin(skin: &RgbaImage) -> Option<Cara> {
        if !es_skin(skin) {
            return None;
        }
        let mut cara = Cara { colores: [[0; 3]; PUNTOS], sobresale: 0 };
        for i in 0..PUNTOS {
            let (x, y) = (SITIO + (i % LADO) as u32, SITIO + (i / LADO) as u32);
            let (dentro, fuera) = (skin.get_pixel(x, y).0, skin.get_pixel(x + CAPA, y).0);
            let puesto = fuera[3] > 127;
            let [r, g, b, _] = if puesto { fuera } else { dentro };
            cara.colores[i] = [r, g, b];
            cara.sobresale |= (puesto as u64) << i;
        }
        Some(cara)
    }

    /// Los colores, listos para comparar con los que se leen en una foto.
    pub fn vista(&self) -> Vista {
        self.colores.map(|c| c.map(f32::from))
    }

    /// Si tiene dibujo suficiente para reconocerla: una cara lisa, de dos
    /// colores o hecha de franjas encaja con cualquier pared.
    pub fn con_detalle(&self) -> bool {
        let tonos: std::collections::HashSet<[u8; 3]> =
            self.colores.iter().map(|c| c.map(|v| v / 16)).collect();
        tonos.len() >= 6 && self.dibujo() >= DIBUJO_MINIMO
    }

    /// Qué parte del dibujo no son simples franjas, de lado a lado o de arriba
    /// abajo: de 0 (todo franjas) a 1.
    fn dibujo(&self) -> f32 {
        let vista = self.vista();
        // Lo que cambian los colores respecto a la media de su grupo.
        let variacion = |grupo: &dyn Fn(usize) -> usize| {
            let mut medias = [([0.0f32; 3], 0.0f32); LADO];
            for (i, color) in vista.iter().enumerate() {
                let (suma, cuantos) = &mut medias[grupo(i)];
                (0..3).for_each(|c| suma[c] += color[c]);
                *cuantos += 1.0;
            }
            let distancia = |(i, color): (usize, &[f32; 3])| {
                let (suma, cuantos) = medias[grupo(i)];
                (0..3).map(|c| (color[c] - suma[c] / cuantos).powi(2)).sum::<f32>()
            };
            vista.iter().enumerate().map(distancia).sum::<f32>()
        };
        let total = variacion(&|_| 0).max(1.0);
        variacion(&|i| i / LADO).min(variacion(&|i| i % LADO)) / total
    }

    /// Diferencia media de color con otra cara, de 0 a 255.
    pub fn diferencia(&self, otra: &Vista) -> f32 {
        let pares = self.colores.as_flattened().iter().zip(otra.as_flattened());
        pares.map(|(a, b)| (*a as f32 - b).abs()).sum::<f32>() / (PUNTOS * 3) as f32
    }
}

/// Distingue las skins de las capas, que Minecraft guarda en la misma carpeta.
pub fn es_skin(imagen: &RgbaImage) -> bool {
    let (w, h) = imagen.dimensions();
    if w != 64 || (h != 64 && h != 32) {
        return false;
    }
    // Cara y pecho: en una skin son opacos; en una capa, el pecho está vacío.
    let opaco = |x0: u32, y0: u32, x1: u32, y1: u32| {
        (y0..y1).all(|y| (x0..x1).all(|x| imagen.get_pixel(x, y)[3] > 127))
    };
    opaco(8, 8, 16, 16) && opaco(20, 20, 28, 32)
}

#[cfg(test)]
pub mod pruebas {
    use super::*;
    use image::Rgba;

    /// Una skin inventada: cada punto de un color al azar que depende de `semilla`.
    pub fn inventada(semilla: u32) -> RgbaImage {
        let mut azar = semilla.wrapping_mul(2_654_435_761) | 1;
        RgbaImage::from_fn(64, 64, |x, _| {
            azar ^= azar << 13;
            azar ^= azar >> 17;
            azar ^= azar << 5;
            let [a, b, c, _] = azar.to_le_bytes();
            // Sin capa exterior, para que se vea la cabeza tal cual.
            Rgba([a, b, c, if x >= 32 { 0 } else { 255 }])
        })
    }

    #[test]
    fn una_capa_no_es_una_skin() {
        assert!(Cara::de_skin(&inventada(1)).is_some());
        let mut capa = RgbaImage::new(64, 32);
        for (x, y) in (0..22).flat_map(|x| (0..17).map(move |y| (x, y))) {
            capa.put_pixel(x, y, Rgba([9, 9, 9, 255]));
        }
        assert!(Cara::de_skin(&capa).is_none());
        assert!(Cara::de_skin(&RgbaImage::new(128, 128)).is_none());
    }

    #[test]
    fn una_cara_de_franjas_no_sirve_para_reconocer() {
        assert!(Cara::de_skin(&inventada(3)).unwrap().con_detalle());
        let franjas = RgbaImage::from_fn(64, 64, |x, y| if x < 32 { Rgba([(y % 16 * 16) as u8, 9, 9, 255]) } else { Rgba([0; 4]) });
        assert!(!Cara::de_skin(&franjas).unwrap().con_detalle(), "de lado a lado");
        let columnas = RgbaImage::from_fn(64, 64, |x, _| if x < 32 { Rgba([(x % 16 * 16) as u8, 9, 9, 255]) } else { Rgba([0; 4]) });
        assert!(!Cara::de_skin(&columnas).unwrap().con_detalle(), "de arriba abajo");
    }

    #[test]
    fn la_capa_exterior_tapa_la_cara() {
        let mut skin = inventada(2);
        skin.put_pixel(40, 8, Rgba([1, 2, 3, 255]));
        let cara = Cara::de_skin(&skin).unwrap();
        assert_eq!(cara.colores[0], [1, 2, 3]);
        assert_eq!(cara.sobresale, 1);
    }
}
