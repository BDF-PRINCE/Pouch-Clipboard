//! Image helpers: thumbnails, fast blur, background preparation, GIF frames.

use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use image::{imageops::FilterType, AnimationDecoder, DynamicImage, ImageFormat, RgbaImage};

/// Decode an image and make a PNG preview no larger than 720x440.
/// Returns (png bytes, original width, original height).
pub fn make_thumbnail(data: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(data).ok()?;
    let (w, h) = (img.width(), img.height());
    let thumb = if w > 720 || h > 440 {
        img.resize(720, 440, FilterType::Triangle)
    } else {
        img
    };
    let mut out = Vec::new();
    thumb
        .to_rgba8()
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .ok()?;
    Some((out, w, h))
}

pub fn ext_for_mime(mime: &str) -> &'static str {
    match mime {
        "image/gif" => "gif",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        _ => "png",
    }
}

/// Three box-blur passes approximate a gaussian blur of the given radius.
pub fn blur(img: &mut RgbaImage, radius: f32) {
    if radius < 0.5 {
        return;
    }
    let sigma = radius / 2.0;
    for b in boxes_for_gauss(sigma, 3) {
        let r = ((b - 1) / 2) as usize;
        if r == 0 {
            continue;
        }
        box_blur_h(img, r);
        box_blur_v(img, r);
    }
}

fn boxes_for_gauss(sigma: f32, n: usize) -> Vec<i32> {
    let w_ideal = ((12.0 * sigma * sigma / n as f32) + 1.0).sqrt();
    let mut wl = w_ideal.floor() as i32;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wu = wl + 2;
    let m_ideal = (12.0 * sigma * sigma
        - (n as f32) * (wl * wl) as f32
        - 4.0 * n as f32 * wl as f32
        - 3.0 * n as f32)
        / (-4.0 * wl as f32 - 4.0);
    let m = m_ideal.round() as i32;
    (0..n as i32).map(|i| if i < m { wl } else { wu }).collect()
}

fn box_blur_h(img: &mut RgbaImage, r: usize) {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let src = img.as_raw().clone();
    let dst: &mut [u8] = img;
    let div = (2 * r + 1) as u32;
    for y in 0..h {
        let row = y * w * 4;
        let mut acc = [0u32; 4];
        for i in 0..=(2 * r) {
            let x = i.saturating_sub(r).min(w - 1);
            for c in 0..4 {
                acc[c] += src[row + x * 4 + c] as u32;
            }
        }
        for x in 0..w {
            for c in 0..4 {
                dst[row + x * 4 + c] = (acc[c] / div) as u8;
            }
            let out_x = x.saturating_sub(r).min(w - 1);
            let in_x = (x + r + 1).min(w - 1);
            for c in 0..4 {
                acc[c] = acc[c] + src[row + in_x * 4 + c] as u32 - src[row + out_x * 4 + c] as u32;
            }
        }
    }
}

fn box_blur_v(img: &mut RgbaImage, r: usize) {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let src = img.as_raw().clone();
    let dst: &mut [u8] = img;
    let div = (2 * r + 1) as u32;
    for x in 0..w {
        let mut acc = [0u32; 4];
        for i in 0..=(2 * r) {
            let y = i.saturating_sub(r).min(h - 1);
            for c in 0..4 {
                acc[c] += src[(y * w + x) * 4 + c] as u32;
            }
        }
        for y in 0..h {
            for c in 0..4 {
                dst[(y * w + x) * 4 + c] = (acc[c] / div) as u8;
            }
            let out_y = y.saturating_sub(r).min(h - 1);
            let in_y = (y + r + 1).min(h - 1);
            for c in 0..4 {
                acc[c] = acc[c] + src[(in_y * w + x) * 4 + c] as u32 - src[(out_y * w + x) * 4 + c] as u32;
            }
        }
    }
}

fn saturate(img: &mut RgbaImage, amount: f32) {
    if (amount - 1.0).abs() < 0.01 {
        return;
    }
    for p in img.pixels_mut() {
        let [r, g, b, a] = p.0;
        let l = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
        let f = |c: u8| (l + (c as f32 - l) * amount).clamp(0.0, 255.0) as u8;
        p.0 = [f(r), f(g), f(b), a];
    }
}

/// Load an image, crop it to fill `w`x`h` (pixels), blur it and adjust saturation.
/// Large blurs are done on a downscaled copy (the GPU scales it back up), which
/// looks the same and is much faster.
pub fn prepare_backdrop(
    path: &Path,
    w: u32,
    h: u32,
    blur_radius: f32,
    saturation: f32,
) -> Option<RgbaImage> {
    let img = image::open(path).ok()?;
    Some(prepare_backdrop_img(img, w, h, blur_radius, saturation))
}

pub fn prepare_backdrop_img(
    img: DynamicImage,
    w: u32,
    h: u32,
    blur_radius: f32,
    saturation: f32,
) -> RgbaImage {
    let down = (blur_radius / 6.0).max(1.0);
    let tw = ((w as f32 / down).round() as u32).max(1);
    let th = ((h as f32 / down).round() as u32).max(1);
    let mut out = img.resize_to_fill(tw, th, FilterType::Triangle).to_rgba8();
    blur(&mut out, blur_radius / down);
    saturate(&mut out, saturation);
    out
}

pub struct GifFrames {
    pub frames: Vec<(RgbaImage, Duration)>,
}

/// Decode an animated GIF for the popup (max 150 frames, downscaled to fit 480x300).
pub fn decode_gif(path: &Path) -> Option<GifFrames> {
    let file = std::fs::File::open(path).ok()?;
    let decoder = image::codecs::gif::GifDecoder::new(std::io::BufReader::new(file)).ok()?;
    let mut frames = Vec::new();
    for frame in decoder.into_frames().take(150) {
        let frame = frame.ok()?;
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = if den == 0 { 100 } else { (num / den).max(20) };
        let buf = frame.into_buffer();
        let img = DynamicImage::ImageRgba8(buf);
        let img = if img.width() > 480 || img.height() > 300 {
            img.resize(480, 300, FilterType::Triangle)
        } else {
            img
        };
        frames.push((img.to_rgba8(), Duration::from_millis(ms as u64)));
    }
    if frames.is_empty() {
        None
    } else {
        Some(GifFrames { frames })
    }
}
