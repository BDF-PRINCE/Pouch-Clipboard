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
    let thumb = if w > 720 || h > 440 { img.resize(720, 440, FilterType::Triangle) } else { img };
    let mut out = Vec::new();
    thumb.to_rgba8().write_to(&mut Cursor::new(&mut out), ImageFormat::Png).ok()?;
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
    let m_ideal =
        (12.0 * sigma * sigma - (n as f32) * (wl * wl) as f32 - 4.0 * n as f32 * wl as f32 - 3.0 * n as f32)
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
pub fn prepare_backdrop(path: &Path, w: u32, h: u32, blur_radius: f32, saturation: f32) -> Option<RgbaImage> {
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
        let ms = num.checked_div(den).map_or(100, |ms| ms.max(20));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255]));
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn thumbnails_fit_the_box_and_keep_the_original_size() {
        let (thumb, w, h) = make_thumbnail(&png(2000, 500)).unwrap();
        assert_eq!((w, h), (2000, 500));
        let t = image::load_from_memory(&thumb).unwrap();
        assert!(t.width() <= 720 && t.height() <= 440);
        assert_eq!(t.width(), 720, "aspect ratio is kept");
        let (small, ..) = make_thumbnail(&png(10, 10)).unwrap();
        assert_eq!(image::load_from_memory(&small).unwrap().width(), 10, "small images aren't upscaled");
        assert!(make_thumbnail(b"not an image").is_none());
    }

    #[test]
    fn blur_keeps_flat_images_flat_and_softens_edges() {
        let mut flat = RgbaImage::from_pixel(40, 30, image::Rgba([200, 100, 50, 255]));
        blur(&mut flat, 12.0);
        assert!(flat.pixels().all(|p| p.0 == [200, 100, 50, 255]));

        let mut edge = RgbaImage::from_fn(40, 1, |x, _| image::Rgba(if x < 20 { [0; 4] } else { [255; 4] }));
        blur(&mut edge, 6.0);
        let mid = edge.get_pixel(20, 0).0[0];
        assert!(mid > 40 && mid < 215, "edge pixel {mid} should be in between");
        let mut one = RgbaImage::from_pixel(1, 1, image::Rgba([9; 4]));
        blur(&mut one, 30.0);
        assert_eq!(one.get_pixel(0, 0).0, [9; 4]);
    }

    #[test]
    fn gaussian_boxes_are_odd_and_grow() {
        for sigma in [0.5f32, 2.0, 8.0, 30.0] {
            let boxes = boxes_for_gauss(sigma, 3);
            assert_eq!(boxes.len(), 3);
            assert!(boxes.iter().all(|b| b % 2 == 1), "{boxes:?}");
        }
        assert!(boxes_for_gauss(30.0, 3)[0] > boxes_for_gauss(2.0, 3)[0]);
    }

    #[test]
    fn saturation_zero_is_grayscale() {
        let mut img = RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 200]));
        saturate(&mut img, 0.0);
        let [r, g, b, a] = img.get_pixel(0, 0).0;
        assert!(r == g && g == b);
        assert_eq!(a, 200);
    }

    #[test]
    fn backdrops_come_out_at_the_requested_size_when_not_blurred() {
        let img = DynamicImage::ImageRgba8(RgbaImage::new(64, 32));
        let out = prepare_backdrop_img(img, 30, 40, 0.0, 1.0);
        assert_eq!(out.dimensions(), (30, 40));
    }

    #[test]
    fn extensions_for_mime_types() {
        assert_eq!(ext_for_mime("image/jpeg"), "jpg");
        assert_eq!(ext_for_mime("image/gif"), "gif");
        assert_eq!(ext_for_mime("image/x-whatever"), "png");
    }
}
