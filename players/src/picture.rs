//! A screenshot in memory, ready to be searched.

use std::path::Path;

use image::RgbImage;

pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Three bytes (red, green, blue) per pixel, row by row.
    pub rgb: Vec<u8>,
}

impl Picture {
    pub fn open(path: &Path) -> Option<Picture> {
        let image = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?;
        Some(Picture::new(image.into_rgb8()))
    }

    pub fn new(image: RgbImage) -> Picture {
        let (width, height) = (image.width() as usize, image.height() as usize);
        Picture { width, height, rgb: image.into_raw() }
    }

    /// The colour of a point, between the four pixels around it. Outside the picture, `None`.
    pub fn color(&self, x: f32, y: f32) -> Option<[f32; 3]> {
        let (x, y) = (x - 0.5, y - 0.5);
        if x < 0.0 || y < 0.0 || x >= (self.width - 1) as f32 || y >= (self.height - 1) as f32 {
            return None;
        }
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let i = (y0 * self.width + x0) * 3;
        let j = i + self.width * 3;
        let p = &self.rgb;
        Some(std::array::from_fn(|c| {
            let upper = p[i + c] as f32 * (1.0 - fx) + p[i + 3 + c] as f32 * fx;
            let lower = p[j + c] as f32 * (1.0 - fx) + p[j + 3 + c] as f32 * fx;
            upper * (1.0 - fy) + lower * fy
        }))
    }

    /// How light each area is: the highest channel of each pixel, so that coloured letters count as
    /// much as white ones.
    pub fn brightness(&self) -> Plane {
        let data = self.rgb.chunks_exact(3).map(|p| p[0].max(p[1]).max(p[2])).collect();
        Plane { width: self.width, height: self.height, data }
    }
}

impl Picture {
    /// How white each area is: the lowest channel of each pixel. Whatever has a strong colour is
    /// dark here, and white letters stand out over it even when they are faint.
    pub fn whiteness(&self) -> Plane {
        let data = self.rgb.chunks_exact(3).map(|p| p[0].min(p[1]).min(p[2])).collect();
        Plane { width: self.width, height: self.height, data }
    }
}

/// An image with a single channel.
pub struct Plane {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Plane {
    /// The brightness of a pixel.
    pub fn at(&self, x: usize, y: usize) -> f32 {
        self.data[y * self.width + x] as f32
    }

    /// The sum of a stretch of a row.
    pub fn sum(&self, y: usize, columns: std::ops::Range<usize>) -> f32 {
        self.data[y * self.width..][columns].iter().map(|v| *v as u32).sum::<u32>() as f32
    }

    /// Half as wide and half as high, with the mean of every four pixels.
    pub fn half(&self) -> Plane {
        let (width, height) = (self.width / 2, self.height / 2);
        let mut data = Vec::with_capacity(width * height);
        for y in 0..height {
            let a = &self.data[2 * y * self.width..][..2 * width];
            let b = &self.data[(2 * y + 1) * self.width..][..2 * width];
            let mean = |(a, b): (&[u8], &[u8])| ((a[0] as u16 + a[1] as u16 + b[0] as u16 + b[1] as u16 + 2) / 4) as u8;
            data.extend(a.chunks_exact(2).zip(b.chunks_exact(2)).map(mean));
        }
        Plane { width, height, data }
    }
}
