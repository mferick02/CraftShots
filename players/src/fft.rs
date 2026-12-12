//! Fourier transform of an image, to compare a template with every position of the screenshot at
//! once.

use std::sync::Arc;

use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

/// Even size, equal to or larger than `n`, that transforms quickly (only factors 2, 3 and 5).
pub fn smooth_size(n: usize) -> usize {
    let is_smooth = |&m: &usize| {
        let mut r = m;
        for p in [2, 3, 5] {
            while r % p == 0 {
                r /= p;
            }
        }
        r == 1
    };
    (n.max(2).next_multiple_of(2)..).step_by(2).find(is_smooth).unwrap_or(n)
}

/// What is needed to transform images of a fixed size.
///
/// The spectrum is stored transposed (one column after another): that way both passes go through
/// memory in order.
pub struct Transform {
    pub width: usize,
    pub height: usize,
    row: Arc<dyn RealToComplex<f32>>,
    inverse_row: Arc<dyn ComplexToReal<f32>>,
    column: Arc<dyn Fft<f32>>,
    inverse_column: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    rows: Vec<Complex32>,
    line: Vec<f32>,
}

impl Transform {
    pub fn new(width: usize, height: usize) -> Transform {
        let mut real = RealFftPlanner::<f32>::new();
        let mut complex = FftPlanner::<f32>::new();
        let (row, inverse_row) = (real.plan_fft_forward(width), real.plan_fft_inverse(width));
        let (column, inverse_column) = (complex.plan_fft_forward(height), complex.plan_fft_inverse(height));
        let scratch = [
            row.get_scratch_len(),
            inverse_row.get_scratch_len(),
            column.get_inplace_scratch_len(),
            inverse_column.get_inplace_scratch_len(),
        ];
        Transform {
            width,
            height,
            row,
            inverse_row,
            column,
            inverse_column,
            scratch: vec![Complex32::default(); scratch.into_iter().max().unwrap_or(0)],
            rows: vec![Complex32::default(); (width / 2 + 1) * height],
            line: vec![0.0; width],
        }
    }

    pub fn spectrum_len(&self) -> usize {
        (self.width / 2 + 1) * self.height
    }

    /// Transforms an image `w` pixels wide (the rest is filled with zeros).
    pub fn forward(&mut self, data: &[f32], w: usize, spectrum: &mut [Complex32]) {
        let columns = self.width / 2 + 1;
        let h = data.len() / w;
        for (row, output) in data.chunks_exact(w).zip(self.rows.chunks_exact_mut(columns)) {
            self.line[..w].copy_from_slice(row);
            self.line[w..].fill(0.0);
            let _ = self.row.process_with_scratch(&mut self.line, output, &mut self.scratch);
        }
        self.rows[h * columns..].fill(Complex32::default());
        transpose(&self.rows, spectrum, columns, self.height);
        self.column.process_with_scratch(spectrum, &mut self.scratch);
    }

    /// Undoes the transform. Each row of the image is handed to `receive`; the spectrum is used up.
    pub fn inverse(&mut self, spectrum: &mut [Complex32], useful_rows: usize, mut receive: impl FnMut(usize, &[f32])) {
        let columns = self.width / 2 + 1;
        self.inverse_column.process_with_scratch(spectrum, &mut self.scratch);
        transpose(spectrum, &mut self.rows, self.height, columns);
        for (y, row) in self.rows.chunks_exact_mut(columns).take(useful_rows).enumerate() {
            // In a real image these two values have no imaginary part; here there is only rounding
            // error.
            row[0].im = 0.0;
            row[columns - 1].im = 0.0;
            let _ = self.inverse_row.process_with_scratch(row, &mut self.line, &mut self.scratch);
            receive(y, &self.line);
        }
    }
}

/// `origin` has `height` rows of `width`; `destination` ends up with `width` rows of `height`.
fn transpose(origin: &[Complex32], destination: &mut [Complex32], width: usize, height: usize) {
    const BLOCK: usize = 16;
    for by in (0..height).step_by(BLOCK) {
        for bx in (0..width).step_by(BLOCK) {
            for y in by..(by + BLOCK).min(height) {
                for x in bx..(bx + BLOCK).min(width) {
                    destination[x * height + y] = origin[y * width + x];
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_and_inverse_return_the_image() {
        let (w, h) = (30, 18);
        let data: Vec<f32> = (0..w * h).map(|i| ((i * 7919) % 251) as f32).collect();
        let mut t = Transform::new(w, h);
        let mut spectrum = vec![Complex32::default(); t.spectrum_len()];
        t.forward(&data, w, &mut spectrum);
        let mut round_trip = Vec::new();
        t.inverse(&mut spectrum, h, |_, row| round_trip.extend_from_slice(row));
        let n = (w * h) as f32;
        assert!(data.iter().zip(&round_trip).all(|(a, b)| (a - b / n).abs() < 0.01));
    }

    #[test]
    fn smooth_sizes() {
        assert_eq!([1920, 1080, 991, 1081].map(smooth_size), [1920, 1080, 1000, 1152]);
    }
}
