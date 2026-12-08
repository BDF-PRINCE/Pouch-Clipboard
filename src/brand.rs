//! Pouch's main icon (assets/pouch-icon.svg), rasterized with resvg.

use resvg::tiny_skia::{self, FillRule, Paint, PathBuilder, Pixmap, Transform};
use resvg::usvg;

const SVG: &str = include_str!("../assets/pouch-icon.svg");

/// Brand blue used for the app-icon tile.
pub const TILE: [u8; 3] = [0x2f, 0x8c, 0xe6];

/// The glyph alone in `color` on a transparent `size`×`size` canvas, with
/// `pad` (0..0.5) empty margin on each side. Returns straight (non-premultiplied) RGBA.
pub fn glyph(size: u32, color: [u8; 3], pad: f32) -> Option<image::RgbaImage> {
    let mut pixmap = Pixmap::new(size, size)?;
    draw_glyph(&mut pixmap, color, pad);
    Some(to_image(pixmap))
}

/// App icon: white glyph on a rounded brand-blue tile (for the AppImage,
/// desktop entry and window icon).
pub fn app_icon(size: u32) -> Option<image::RgbaImage> {
    let mut pixmap = Pixmap::new(size, size)?;
    let s = size as f32;
    let m = s * 0.04;
    if let Some(path) = rounded_rect(m, m, s - 2.0 * m, s - 2.0 * m, s * 0.22) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(TILE[0], TILE[1], TILE[2], 255);
        paint.anti_alias = true;
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
    draw_glyph(&mut pixmap, [255, 255, 255], 0.2);
    Some(to_image(pixmap))
}

fn draw_glyph(pixmap: &mut Pixmap, color: [u8; 3], pad: f32) {
    let hex = format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2]);
    let svg = SVG.replace("currentColor", &hex);
    let Ok(tree) = usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default()) else {
        return;
    };
    let size = pixmap.width() as f32;
    let inner = size * (1.0 - 2.0 * pad);
    let svg_size = tree.size();
    let scale = inner / svg_size.width().max(svg_size.height());
    let off_x = (size - svg_size.width() * scale) / 2.0;
    let off_y = (size - svg_size.height() * scale) / 2.0;
    let transform = Transform::from_scale(scale, scale).post_translate(off_x, off_y);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

fn to_image(pixmap: Pixmap) -> image::RgbaImage {
    let (w, h) = (pixmap.width(), pixmap.height());
    let data: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    image::RgbaImage::from_raw(w, h, data).expect("pixmap size")
}

/// Write a multi-size .ico (PNG-compressed entries) of the app icon.
pub fn write_ico(path: &str) -> Result<(), String> {
    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 128, 256];
    let mut pngs = Vec::new();
    for s in sizes {
        let img = app_icon(s).ok_or("couldn't render the icon")?;
        let mut buf = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        pngs.push((s, buf));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(pngs.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * pngs.len() as u32;
    for (s, data) in &pngs {
        let dim = if *s >= 256 { 0 } else { *s as u8 };
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &pngs {
        out.extend_from_slice(data);
    }
    std::fs::write(path, out).map_err(|e| e.to_string())
}
