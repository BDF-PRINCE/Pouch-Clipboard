//! Color emoji: data from the `emojis` crate, glyphs rasterized from the system's
//! Noto Color Emoji font with swash (egui itself only draws monochrome glyphs).

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};

use egui::{ColorImage, TextureHandle, TextureOptions};
use emojis::{Group, SkinTone};
use swash::scale::{image::Content, Render, ScaleContext, Source, StrikeWith};
use swash::shape::ShapeContext;
use swash::zeno::Format;
use swash::FontRef;

const FONT_PATHS: &[&str] = &[
    r"C:\Windows\Fonts\seguiemj.ttf",
    "/usr/share/fonts/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/TTF/NotoColorEmoji.ttf",
    "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/noto-emoji/NotoColorEmoji.ttf",
    "/usr/share/fonts/joypixels/joypixels-android.ttf",
];

const TEX_SIZE: u32 = 72;

/// The color emoji font is ~10 MB: it's read on a thread so opening a window
/// never waits for it.
enum Font {
    Loading(Receiver<Option<Vec<u8>>>),
    Ready(Option<Vec<u8>>),
}

pub struct EmojiRenderer {
    font: Font,
    shape: ShapeContext,
    scale: ScaleContext,
    cache: HashMap<String, Option<TextureHandle>>,
    /// Rasterizations allowed in the current frame (keeps scrolling smooth).
    budget: usize,
}

impl EmojiRenderer {
    pub fn new(ctx: &egui::Context) -> Self {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(FONT_PATHS.iter().find_map(|p| std::fs::read(p).ok()));
            ctx.request_repaint();
        });
        Self {
            font: Font::Loading(rx),
            shape: ShapeContext::new(),
            scale: ScaleContext::new(),
            cache: HashMap::new(),
            budget: 0,
        }
    }

    /// False only once it's known there's no color emoji font (while it
    /// loads, it's assumed there is one).
    pub fn available(&mut self) -> bool {
        self.poll_font();
        !matches!(self.font, Font::Ready(None))
    }

    fn poll_font(&mut self) {
        if let Font::Loading(rx) = &self.font {
            match rx.try_recv() {
                Ok(f) => self.font = Font::Ready(f),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.font = Font::Ready(None),
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    pub fn begin_frame(&mut self) {
        self.budget = 48;
    }

    /// Texture for an emoji, or `None` while it is still queued / if the font
    /// lacks it. Returns `(texture, pending)`.
    pub fn get(&mut self, ctx: &egui::Context, emoji: &str) -> (Option<TextureHandle>, bool) {
        if let Some(t) = self.cache.get(emoji) {
            return (t.clone(), false);
        }
        self.poll_font();
        if matches!(self.font, Font::Loading(_)) {
            return (None, true);
        }
        if self.budget == 0 {
            return (None, true);
        }
        self.budget -= 1;
        let tex = self
            .rasterize(emoji)
            .map(|img| ctx.load_texture(format!("emoji-{emoji}"), img, TextureOptions::LINEAR));
        self.cache.insert(emoji.to_string(), tex.clone());
        (tex, false)
    }

    fn rasterize(&mut self, s: &str) -> Option<ColorImage> {
        let Font::Ready(Some(data)) = &self.font else { return None };
        let font = FontRef::from_index(data, 0)?;
        let px = 109.0; // Noto Color Emoji's native strike

        let mut glyphs = Vec::new();
        let mut shaper = self.shape.builder(font).size(px).build();
        shaper.add_str(s);
        shaper.shape_with(|cluster| {
            for g in cluster.glyphs {
                glyphs.push(g.id);
            }
        });
        let gid = *glyphs.iter().find(|g| **g != 0)?;

        let mut scaler = self.scale.builder(font).size(px).hint(false).build();
        let img = Render::new(&[
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::ColorOutline(0),
            Source::Outline,
        ])
        .format(Format::Alpha)
        .render(&mut scaler, gid)?;

        let (w, h) = (img.placement.width, img.placement.height);
        if w == 0 || h == 0 {
            return None;
        }
        let rgba: Vec<u8> = match img.content {
            Content::Color => img.data.clone(),
            Content::Mask => img.data.iter().flat_map(|a| [255, 255, 255, *a]).collect(),
            Content::SubpixelMask => return None,
        };
        let buf = image::RgbaImage::from_raw(w, h, rgba)?;
        // Fit into a square texture, preserving aspect.
        let scale = TEX_SIZE as f32 / w.max(h) as f32;
        let (nw, nh) =
            (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
        let small = image::imageops::resize(&buf, nw, nh, image::imageops::FilterType::Triangle);
        let mut square = image::RgbaImage::new(TEX_SIZE, TEX_SIZE);
        image::imageops::overlay(
            &mut square,
            &small,
            ((TEX_SIZE - nw) / 2) as i64,
            ((TEX_SIZE - nh) / 2) as i64,
        );
        Some(ColorImage::from_rgba_unmultiplied([TEX_SIZE as usize, TEX_SIZE as usize], square.as_raw()))
    }
}

#[derive(Clone)]
pub struct Category {
    pub group: Group,
    pub label: &'static str,
    pub icon: &'static str,
}

pub fn categories() -> Vec<Category> {
    Group::iter()
        .map(|g| {
            let (label, icon) = match g {
                Group::SmileysAndEmotion => ("Smileys & emotion", "😀"),
                Group::PeopleAndBody => ("People", "👋"),
                Group::AnimalsAndNature => ("Animals & nature", "🐻"),
                Group::FoodAndDrink => ("Food & drink", "🍔"),
                Group::TravelAndPlaces => ("Travel & places", "🚗"),
                Group::Activities => ("Activities", "⚽"),
                Group::Objects => ("Objects", "💡"),
                Group::Symbols => ("Symbols", "❤️"),
                Group::Flags => ("Flags", "🏁"),
            };
            Category { group: g, label, icon }
        })
        .collect()
}

pub const TONES: [SkinTone; 6] = [
    SkinTone::Default,
    SkinTone::Light,
    SkinTone::MediumLight,
    SkinTone::Medium,
    SkinTone::MediumDark,
    SkinTone::Dark,
];

/// The emoji as it should be inserted, with the preferred skin tone applied.
pub fn with_tone(e: &'static emojis::Emoji, tone: usize) -> &'static str {
    if tone == 0 {
        return e.as_str();
    }
    e.with_skin_tone(TONES[tone.min(5)]).map(|x| x.as_str()).unwrap_or(e.as_str())
}

pub fn matches(e: &emojis::Emoji, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    e.name().to_lowercase().contains(&q) || e.shortcodes().any(|s| s.contains(&q))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_matches_names_and_shortcodes() {
        let thumbs = emojis::get("👍").unwrap();
        assert!(matches(thumbs, "thumbs"));
        assert!(matches(thumbs, "  THUMBS up "));
        assert!(matches(thumbs, "+1"));
        assert!(matches(thumbs, ""));
        assert!(!matches(thumbs, "pizza"));
    }

    #[test]
    fn skin_tones_apply_only_where_supported() {
        let hand = emojis::get("✋").unwrap();
        assert_eq!(with_tone(hand, 0), "✋");
        assert_eq!(with_tone(hand, 5), "✋🏿");
        assert_eq!(with_tone(hand, 99), "✋🏿", "out-of-range tones clamp");
        let pizza = emojis::get("🍕").unwrap();
        assert_eq!(with_tone(pizza, 3), "🍕");
    }

    #[test]
    fn every_group_has_a_category() {
        let cats = categories();
        assert_eq!(cats.len(), Group::iter().count());
        assert!(cats.iter().all(|c| !c.label.is_empty() && !c.icon.is_empty()));
    }
}
