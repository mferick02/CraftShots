//! Transformada de Fourier de una imagen, para comparar una plantilla con
//! todas las posiciones de la captura a la vez.

use std::sync::Arc;

use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

/// Medida par, igual o mayor que `n`, que se transforma deprisa (solo factores 2, 3 y 5).
pub fn medida_comoda(n: usize) -> usize {
    let comoda = |&m: &usize| {
        let mut r = m;
        for p in [2, 3, 5] {
            while r % p == 0 {
                r /= p;
            }
        }
        r == 1
    };
    (n.max(2).next_multiple_of(2)..).step_by(2).find(comoda).unwrap_or(n)
}

/// Lo necesario para transformar imágenes de una medida fija.
///
/// El espectro se guarda traspuesto (una columna detrás de otra): así las dos
/// pasadas recorren la memoria en orden.
pub struct Transformada {
    pub ancho: usize,
    pub alto: usize,
    fila: Arc<dyn RealToComplex<f32>>,
    fila_inversa: Arc<dyn ComplexToReal<f32>>,
    columna: Arc<dyn Fft<f32>>,
    columna_inversa: Arc<dyn Fft<f32>>,
    espacio: Vec<Complex32>,
    filas: Vec<Complex32>,
    linea: Vec<f32>,
}

impl Transformada {
    pub fn nueva(ancho: usize, alto: usize) -> Transformada {
        let mut reales = RealFftPlanner::<f32>::new();
        let mut complejas = FftPlanner::<f32>::new();
        let (fila, fila_inversa) = (reales.plan_fft_forward(ancho), reales.plan_fft_inverse(ancho));
        let (columna, columna_inversa) = (complejas.plan_fft_forward(alto), complejas.plan_fft_inverse(alto));
        let espacio = [
            fila.get_scratch_len(),
            fila_inversa.get_scratch_len(),
            columna.get_inplace_scratch_len(),
            columna_inversa.get_inplace_scratch_len(),
        ];
        Transformada {
            ancho,
            alto,
            fila,
            fila_inversa,
            columna,
            columna_inversa,
            espacio: vec![Complex32::default(); espacio.into_iter().max().unwrap_or(0)],
            filas: vec![Complex32::default(); (ancho / 2 + 1) * alto],
            linea: vec![0.0; ancho],
        }
    }

    pub fn medida_espectro(&self) -> usize {
        (self.ancho / 2 + 1) * self.alto
    }

    /// Transforma una imagen de `w` píxeles de ancho (el resto se rellena con ceros).
    pub fn directa(&mut self, datos: &[f32], w: usize, espectro: &mut [Complex32]) {
        let columnas = self.ancho / 2 + 1;
        let h = datos.len() / w;
        for (fila, salida) in datos.chunks_exact(w).zip(self.filas.chunks_exact_mut(columnas)) {
            self.linea[..w].copy_from_slice(fila);
            self.linea[w..].fill(0.0);
            let _ = self.fila.process_with_scratch(&mut self.linea, salida, &mut self.espacio);
        }
        self.filas[h * columnas..].fill(Complex32::default());
        trasponer(&self.filas, espectro, columnas, self.alto);
        self.columna.process_with_scratch(espectro, &mut self.espacio);
    }

    /// Deshace la transformada. Cada fila de la imagen se entrega a `recibir`; el espectro queda gastado.
    pub fn inversa(&mut self, espectro: &mut [Complex32], filas_utiles: usize, mut recibir: impl FnMut(usize, &[f32])) {
        let columnas = self.ancho / 2 + 1;
        self.columna_inversa.process_with_scratch(espectro, &mut self.espacio);
        trasponer(espectro, &mut self.filas, self.alto, columnas);
        for (y, fila) in self.filas.chunks_exact_mut(columnas).take(filas_utiles).enumerate() {
            // En una imagen real estos dos valores no tienen parte imaginaria; aquí solo hay error de redondeo.
            fila[0].im = 0.0;
            fila[columnas - 1].im = 0.0;
            let _ = self.fila_inversa.process_with_scratch(fila, &mut self.linea, &mut self.espacio);
            recibir(y, &self.linea);
        }
    }
}

/// `origen` tiene `alto` filas de `ancho`; `destino` queda con `ancho` filas de `alto`.
fn trasponer(origen: &[Complex32], destino: &mut [Complex32], ancho: usize, alto: usize) {
    const BLOQUE: usize = 16;
    for by in (0..alto).step_by(BLOQUE) {
        for bx in (0..ancho).step_by(BLOQUE) {
            for y in by..(by + BLOQUE).min(alto) {
                for x in bx..(bx + BLOQUE).min(ancho) {
                    destino[x * alto + y] = origen[y * ancho + x];
                }
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn ida_y_vuelta_devuelve_la_imagen() {
        let (w, h) = (30, 18);
        let datos: Vec<f32> = (0..w * h).map(|i| ((i * 7919) % 251) as f32).collect();
        let mut t = Transformada::nueva(w, h);
        let mut espectro = vec![Complex32::default(); t.medida_espectro()];
        t.directa(&datos, w, &mut espectro);
        let mut vuelta = Vec::new();
        t.inversa(&mut espectro, h, |_, fila| vuelta.extend_from_slice(fila));
        let n = (w * h) as f32;
        assert!(datos.iter().zip(&vuelta).all(|(a, b)| (a - b / n).abs() < 0.01));
    }

    #[test]
    fn medidas_comodas() {
        assert_eq!([1920, 1080, 991, 1081].map(medida_comoda), [1920, 1080, 1000, 1152]);
    }
}
