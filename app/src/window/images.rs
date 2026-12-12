//! Loads images in the background: thumbnails for the gallery and full images for the viewer.
//!
//! On every frame the window asks for what it is showing. Whatever is not loaded goes into a queue,
//! and the whole queue is replaced on every frame: when scrolling fast no time is wasted on what
//! has already gone by.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::SystemTime;

use craftshots_core::Screenshot;
use eframe::egui;
use egui::{ColorImage, TextureFilter, TextureHandle, TextureOptions};
use image::imageops::FilterType;
use image::{DynamicImage, ImageReader};

use crate::common::lock;

/// Size of a thumbnail, in pixels.
const THUMBNAIL: (u32, u32) = (480, 270);
/// Thumbnails that are kept even when no longer visible (about 500 KB each).
const THUMBNAILS_KEPT: usize = 200;
/// Size of a crop, in pixels.
const CROP: u32 = 240;
/// Longest side of an image on the graphics card.
const MAX_SIDE: u32 = 8192;

/// Identifies one specific version of a file: if it changes, it is loaded again.
type FileKey = (PathBuf, Option<SystemTime>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Quality {
    Thumbnail,
    /// A square of the screenshot: left, top and side, in pixels.
    Crop([i32; 3]),
    FullImage,
}

/// What the threads are asked for: which version of which file.
type Order = (Quality, FileKey);

#[derive(Default)]
struct Queue {
    /// In order of priority.
    orders: Vec<Order>,
    in_progress: HashSet<Order>,
    close: bool,
}

struct Arrival {
    order: Order,
    image: Option<Decoded>,
}

struct Decoded {
    pixels: ColorImage,
    /// Size of the original file, in pixels.
    original: [u32; 2],
}

/// A full image ready to be drawn.
#[derive(Clone)]
pub struct FullImage {
    pub texture: TextureHandle,
    pub pixels: Arc<ColorImage>,
    pub original: [u32; 2],
}

pub enum State<T> {
    Loading,
    Ready(T),
    /// The file cannot be read or is not a valid image.
    Broken,
}

struct Cached<T> {
    /// `None` if it could not be loaded.
    image: Option<T>,
    last_used: u64,
}

pub struct Images {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    arrivals: Receiver<Arrival>,
    /// Thumbnails and crops.
    thumbnails: HashMap<Order, Cached<TextureHandle>>,
    full_images: HashMap<Order, Cached<FullImage>>,
    /// What was asked for in this frame and is not there yet.
    orders: Vec<Order>,
    frame_no: u64,
}

impl Images {
    pub fn new(ctx: &egui::Context) -> Images {
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let (tx, arrivals) = channel();
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(2, 4);
        for _ in 0..threads {
            let (queue, tx, ctx) = (queue.clone(), tx.clone(), ctx.clone());
            std::thread::spawn(move || run_workers(&queue, &tx, &ctx));
        }
        Images {
            queue,
            arrivals,
            thumbnails: HashMap::new(),
            full_images: HashMap::new(),
            orders: Vec::new(),
            frame_no: 0,
        }
    }

    /// Uploads to the graphics card whatever the threads have finished.
    pub fn begin_frame(&mut self, ctx: &egui::Context) {
        self.frame_no += 1;
        let last_used = self.frame_no;
        while let Ok(Arrival { order, image }) = self.arrivals.try_recv() {
            let name = order.1.0.to_string_lossy().into_owned();
            // With mipmaps the image does not shimmer when shown smaller than it is.
            let options = TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear));
            match order.0 {
                Quality::Thumbnail | Quality::Crop(_) => {
                    let image = image.map(|d| ctx.load_texture(name, d.pixels, options));
                    self.thumbnails.insert(order, Cached { image, last_used });
                }
                Quality::FullImage => {
                    let image = image.map(|d| {
                        let pixels = Arc::new(d.pixels);
                        let texture = ctx.load_texture(name, pixels.clone(), options);
                        FullImage { texture, pixels, original: d.original }
                    });
                    self.full_images.insert(order, Cached { image, last_used });
                }
            }
        }
    }

    pub fn thumbnail(&mut self, screenshot: &Screenshot) -> State<TextureHandle> {
        search(&mut self.thumbnails, &mut self.orders, Quality::Thumbnail, screenshot, self.frame_no)
    }

    /// A square of the screenshot, given by its left, top and side in pixels.
    pub fn crop(&mut self, screenshot: &Screenshot, area: [i32; 3]) -> State<TextureHandle> {
        search(&mut self.thumbnails, &mut self.orders, Quality::Crop(area), screenshot, self.frame_no)
    }

    /// A thumbnail only if it is already loaded.
    pub fn ready_thumbnail(&self, screenshot: &Screenshot) -> Option<&TextureHandle> {
        self.thumbnails.get(&(Quality::Thumbnail, key(screenshot)))?.image.as_ref()
    }

    pub fn full(&mut self, screenshot: &Screenshot) -> State<FullImage> {
        search(&mut self.full_images, &mut self.orders, Quality::FullImage, screenshot, self.frame_no)
    }

    /// Hands the threads what is missing and lets go of what is no longer used.
    pub fn end_frame(&mut self) {
        let (queue, notice) = &*self.queue;
        lock(queue).orders = std::mem::take(&mut self.orders);
        notice.notify_all();

        // Full images are heavy: only those asked for in this frame are kept (the visible one and
        // its neighbours).
        let frame_no = self.frame_no;
        self.full_images.retain(|_, g| g.last_used == frame_no);
        if self.thumbnails.len() > THUMBNAILS_KEPT {
            let mut uses: Vec<u64> = self.thumbnails.values().map(|g| g.last_used).collect();
            uses.sort_unstable_by(|a, b| b.cmp(a));
            let cut = uses[THUMBNAILS_KEPT];
            self.thumbnails.retain(|_, g| g.last_used > cut || g.last_used == frame_no);
        }
    }

    /// Nothing from the last request is still loading.
    pub fn up_to_date(&self) -> bool {
        let queue = lock(&self.queue.0);
        self.orders.is_empty() && queue.orders.is_empty() && queue.in_progress.is_empty()
    }
}

impl Drop for Images {
    fn drop(&mut self) {
        lock(&self.queue.0).close = true;
        self.queue.1.notify_all();
    }
}

fn key(screenshot: &Screenshot) -> FileKey {
    (screenshot.path.clone(), screenshot.modified)
}

fn search<T: Clone>(
    cache: &mut HashMap<Order, Cached<T>>,
    orders: &mut Vec<Order>,
    quality: Quality,
    screenshot: &Screenshot,
    frame_no: u64,
) -> State<T> {
    let order = (quality, key(screenshot));
    match cache.get_mut(&order) {
        Some(g) => {
            g.last_used = frame_no;
            g.image.clone().map_or(State::Broken, State::Ready)
        }
        None => {
            orders.push(order);
            State::Loading
        }
    }
}

// ───────────────────────── threads ─────────────────────────

fn run_workers(queue: &(Mutex<Queue>, Condvar), tx: &Sender<Arrival>, ctx: &egui::Context) {
    let (mutex, notice) = queue;
    loop {
        let order = {
            let mut queue = lock(mutex);
            loop {
                if queue.close {
                    return;
                }
                // While an image is on its way the window keeps asking for it: it must not be
                // loaded twice.
                let free = queue.orders.iter().position(|p| !queue.in_progress.contains(p));
                if let Some(i) = free {
                    let order = queue.orders.remove(i);
                    queue.in_progress.insert(order.clone());
                    break order;
                }
                queue = notice.wait(queue).unwrap_or_else(|e| e.into_inner());
            }
        };
        let image = load(&order.1.0, order.0);
        let sent = tx.send(Arrival { order: order.clone(), image }).is_ok();
        lock(mutex).in_progress.remove(&order);
        if !sent {
            return;
        }
        ctx.request_repaint();
    }
}

fn load(path: &Path, quality: Quality) -> Option<Decoded> {
    let image = ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let original = [image.width(), image.height()];
    let image = match quality {
        Quality::Thumbnail => thumbnail(&image),
        Quality::Crop(area) => crop_square(&image, area),
        Quality::FullImage if original[0].max(original[1]) > MAX_SIDE => image.thumbnail(MAX_SIDE, MAX_SIDE),
        Quality::FullImage => image,
    };
    let rgba = image.into_rgba8();
    let sizes = [rgba.width() as usize, rgba.height() as usize];
    Some(Decoded { pixels: ColorImage::from_rgba_unmultiplied(sizes, rgba.as_raw()), original })
}

/// Crops the centre to 16:9 and shrinks it to the size of a thumbnail.
fn thumbnail(image: &DynamicImage) -> DynamicImage {
    let (width, height) = (image.width(), image.height());
    let crop_width = width.min((height as u64 * 16 / 9) as u32).max(1);
    let crop_height = height.min((width as u64 * 9 / 16) as u32).max(1);
    let crop =
        image.crop_imm((width - crop_width) / 2, (height - crop_height) / 2, crop_width, crop_height);
    if crop_width <= THUMBNAIL.0 { crop } else { crop.thumbnail_exact(THUMBNAIL.0, THUMBNAIL.1) }
}

/// A square of the image. Whatever falls outside it is left black.
fn crop_square(image: &DynamicImage, [x, y, side]: [i32; 3]) -> DynamicImage {
    let side = side.max(1);
    let (x0, y0) = (x.max(0) as u32, y.max(0) as u32);
    let width = (x + side).clamp(0, image.width() as i32) as u32;
    let height = (y + side).clamp(0, image.height() as i32) as u32;
    let mut frame_no = DynamicImage::new_rgb8(side as u32, side as u32);
    if width > x0 && height > y0 {
        let piece = image.crop_imm(x0, y0, width - x0, height - y0);
        image::imageops::replace(&mut frame_no, &piece.to_rgba8(), x0 as i64 - x as i64, y0 as i64 - y as i64);
    }
    // Distant heads are enlarged with visible pixels, as in the game.
    let filter = if (side as u32) < CROP { FilterType::Nearest } else { FilterType::Triangle };
    frame_no.resize_exact(CROP, CROP, filter)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_are_16_9_and_never_enlarged() {
        let sizes = |width, height| {
            let m = thumbnail(&DynamicImage::new_rgb8(width, height));
            (m.width(), m.height())
        };
        assert_eq!(sizes(1920, 1080), THUMBNAIL);
        assert_eq!(sizes(2560, 1080), THUMBNAIL);
        assert_eq!(sizes(1000, 4000), THUMBNAIL);
        assert_eq!(sizes(320, 180), (320, 180));
        assert_eq!(sizes(1, 1), (1, 1));
    }

    #[test]
    fn a_crop_past_the_edge_is_filled() {
        let green = image::Rgb([0, 200, 0]);
        let image = DynamicImage::from(image::RgbImage::from_pixel(100, 50, green));
        let r = crop_square(&image, [-20, -20, 40]).into_rgb8();
        assert_eq!(r.dimensions(), (CROP, CROP));
        assert_eq!(r.get_pixel(2, 2).0, [0, 0, 0], "outside the screenshot");
        assert_eq!(*r.get_pixel(CROP - 3, CROP - 3), green);
        assert_eq!(crop_square(&image, [500, 500, 40]).into_rgb8().get_pixel(9, 9).0, [0, 0, 0]);
    }

    #[test]
    fn a_broken_file_is_not_loaded() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.png");
        std::fs::write(&path, b"this is not a png").unwrap();
        assert!(load(&path, Quality::Thumbnail).is_none());
        assert!(load(&tmp.path().join("missing.png"), Quality::FullImage).is_none());
    }
}
