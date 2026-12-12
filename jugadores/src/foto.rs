//! Una captura en memoria, lista para buscar en ella.

use std::path::Path;

use image::RgbImage;

pub struct Foto {
    pub ancho: usize,
    pub alto: usize,
    /// Tres bytes (rojo, verde, azul) por píxel, fila a fila.
    pub rgb: Vec<u8>,
}

impl Foto {
    pub fn abrir(ruta: &Path) -> Option<Foto> {
        let imagen = image::ImageReader::open(ruta).ok()?.with_guessed_format().ok()?.decode().ok()?;
        Some(Foto::nueva(imagen.into_rgb8()))
    }

    pub fn nueva(imagen: RgbImage) -> Foto {
        let (ancho, alto) = (imagen.width() as usize, imagen.height() as usize);
        Foto { ancho, alto, rgb: imagen.into_raw() }
    }

    /// El color de un punto, entre los cuatro píxeles que lo rodean. Fuera de la foto, `None`.
    pub fn color(&self, x: f32, y: f32) -> Option<[f32; 3]> {
        let (x, y) = (x - 0.5, y - 0.5);
        if x < 0.0 || y < 0.0 || x >= (self.ancho - 1) as f32 || y >= (self.alto - 1) as f32 {
            return None;
        }
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let i = (y0 * self.ancho + x0) * 3;
        let j = i + self.ancho * 3;
        let p = &self.rgb;
        Some(std::array::from_fn(|c| {
            let arriba = p[i + c] as f32 * (1.0 - fx) + p[i + 3 + c] as f32 * fx;
            let abajo = p[j + c] as f32 * (1.0 - fx) + p[j + 3 + c] as f32 * fx;
            arriba * (1.0 - fy) + abajo * fy
        }))
    }

    /// Lo clara que es cada zona: el canal más alto de cada píxel, para que
    /// las letras de color cuenten tanto como las blancas.
    pub fn brillo(&self) -> Plano {
        let datos = self.rgb.chunks_exact(3).map(|p| p[0].max(p[1]).max(p[2]) as f32).collect();
        Plano { ancho: self.ancho, alto: self.alto, datos }
    }
}

/// Una imagen de un solo canal.
pub struct Plano {
    pub ancho: usize,
    pub alto: usize,
    pub datos: Vec<f32>,
}

impl Plano {
    /// La mitad de ancho y de alto, con la media de cada cuatro píxeles.
    pub fn mitad(&self) -> Plano {
        let (ancho, alto) = (self.ancho / 2, self.alto / 2);
        let mut datos = Vec::with_capacity(ancho * alto);
        for y in 0..alto {
            let a = &self.datos[2 * y * self.ancho..][..2 * ancho];
            let b = &self.datos[(2 * y + 1) * self.ancho..][..2 * ancho];
            datos.extend(a.chunks_exact(2).zip(b.chunks_exact(2)).map(|(a, b)| (a[0] + a[1] + b[0] + b[1]) * 0.25));
        }
        Plano { ancho, alto, datos }
    }
}
