pub mod emoji;
pub mod icons;
pub mod motion;
pub mod popup;
pub mod settings;

use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, Style, TextStyle,
    Visuals,
};

use crate::config::{Settings, Theme};

/// Colors derived from the settings, Windows 11 Fluent style.
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub panel: Color32,
    pub card: Color32,
    pub card_hover: Color32,
    pub card_press: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub text3: Color32,
    pub stroke: Color32,
    pub divider: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub danger: Color32,
    pub menu: Color32,
    pub field: Color32,
    pub field_hover: Color32,
    pub subtle_hover: Color32,
    pub backdrop: Color32,
}

fn white(a: f32) -> Color32 {
    Color32::from_white_alpha((a.clamp(0.0, 1.0) * 255.0) as u8)
}
fn black(a: f32) -> Color32 {
    Color32::from_black_alpha((a.clamp(0.0, 1.0) * 255.0) as u8)
}

impl Palette {
    pub fn from_settings(s: &Settings) -> Self {
        let accent = s.accent_color();
        let dark = s.theme == Theme::Dark;
        let a = s.panel_opacity;
        let c = s.card_opacity;
        // Pick dark or light text for the accent so buttons stay readable.
        let lum = 0.2126 * accent.r() as f32 + 0.7152 * accent.g() as f32 + 0.0722 * accent.b() as f32;
        let on_accent = if lum > 150.0 { Color32::from_rgb(0, 0, 0) } else { Color32::WHITE };
        if dark {
            Self {
                dark,
                panel: Color32::from_rgba_unmultiplied(32, 32, 32, (a * 255.0) as u8),
                card: white(c),
                card_hover: white(c + 0.045),
                card_press: white((c - 0.02).max(0.02)),
                text: Color32::from_rgb(255, 255, 255),
                text2: Color32::from_rgb(206, 206, 206),
                text3: Color32::from_rgb(157, 157, 157),
                stroke: white(0.08),
                divider: white(0.0837),
                accent,
                on_accent,
                danger: Color32::from_rgb(255, 153, 164),
                menu: Color32::from_rgb(44, 44, 44),
                field: white(0.06),
                field_hover: white(0.083),
                subtle_hover: white(0.06),
                backdrop: black(0.35),
            }
        } else {
            Self {
                dark,
                panel: Color32::from_rgba_unmultiplied(243, 243, 243, (a * 255.0) as u8),
                card: white((c * 9.0).clamp(0.35, 0.95)),
                card_hover: white((c * 9.0 + 0.15).clamp(0.5, 1.0)),
                card_press: white((c * 9.0 - 0.1).clamp(0.3, 0.9)),
                text: Color32::from_rgb(26, 26, 26),
                text2: Color32::from_rgb(93, 93, 93),
                text3: Color32::from_rgb(130, 130, 130),
                stroke: black(0.07),
                divider: black(0.08),
                accent: darken(accent, 0.35),
                on_accent: Color32::WHITE,
                danger: Color32::from_rgb(196, 43, 28),
                menu: Color32::from_rgb(249, 249, 249),
                field: white(0.7),
                field_hover: white(0.9),
                subtle_hover: black(0.04),
                backdrop: black(0.25),
            }
        }
    }
}

impl Palette {
    /// The palette part-way from `a` to `b`, for smooth theme and accent changes.
    pub fn lerp(a: &Palette, b: &Palette, t: f32) -> Palette {
        let m = motion::mix;
        Palette {
            dark: if t < 0.5 { a.dark } else { b.dark },
            panel: m(a.panel, b.panel, t),
            card: m(a.card, b.card, t),
            card_hover: m(a.card_hover, b.card_hover, t),
            card_press: m(a.card_press, b.card_press, t),
            text: m(a.text, b.text, t),
            text2: m(a.text2, b.text2, t),
            text3: m(a.text3, b.text3, t),
            stroke: m(a.stroke, b.stroke, t),
            divider: m(a.divider, b.divider, t),
            accent: m(a.accent, b.accent, t),
            on_accent: m(a.on_accent, b.on_accent, t),
            danger: m(a.danger, b.danger, t),
            menu: m(a.menu, b.menu, t),
            field: m(a.field, b.field, t),
            field_hover: m(a.field_hover, b.field_hover, t),
            subtle_hover: m(a.subtle_hover, b.subtle_hover, t),
            backdrop: m(a.backdrop, b.backdrop, t),
        }
    }
}

pub fn darken(c: Color32, f: f32) -> Color32 {
    let k = 1.0 - f;
    Color32::from_rgb((c.r() as f32 * k) as u8, (c.g() as f32 * k) as u8, (c.b() as f32 * k) as u8)
}

pub fn with_alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0) as u8)
}

const SANS: &[&str] = &[
    r"C:\Windows\Fonts\segoeui.ttf",
    "/usr/share/fonts/TTF/SegoeUI-VF.ttf",
    "/usr/share/fonts/TTF/segoeui.ttf",
    "/usr/share/fonts/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/TTF/NotoSans-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/cantarell/Cantarell-VF.otf",
];
const SANS_MEDIUM: &[&str] = &[
    r"C:\Windows\Fonts\seguisb.ttf",
    "/usr/share/fonts/TTF/seguisb.ttf",
    "/usr/share/fonts/noto/NotoSans-Medium.ttf",
    "/usr/share/fonts/TTF/NotoSans-Medium.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Medium.ttf",
];
const FALLBACKS: &[&str] = &[
    r"C:\Windows\Fonts\seguisym.ttf",
    r"C:\Windows\Fonts\msyh.ttc",
    "/usr/share/fonts/noto/NotoSansSymbols2-Regular.ttf",
    "/usr/share/fonts/noto/NotoSansSymbols-Regular.ttf",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
];

fn load_first(paths: &[&str]) -> Option<Vec<u8>> {
    paths.iter().find_map(|p| std::fs::read(p).ok())
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut prop = Vec::new();
    if let Some(data) = load_first(SANS) {
        fonts.font_data.insert("sans".into(), Arc::new(FontData::from_owned(data)));
        prop.push("sans".to_string());
    }
    let medium = if let Some(data) = load_first(SANS_MEDIUM) {
        fonts.font_data.insert("sans-medium".into(), Arc::new(FontData::from_owned(data)));
        "sans-medium".to_string()
    } else {
        prop.first().cloned().unwrap_or_else(|| "Ubuntu-Light".into())
    };
    let mut fallbacks = Vec::new();
    for (i, p) in FALLBACKS.iter().enumerate() {
        if let Ok(data) = std::fs::read(p) {
            let name = format!("fallback-{i}");
            fonts.font_data.insert(name.clone(), Arc::new(FontData::from_owned(data)));
            fallbacks.push(name);
        }
    }
    let defaults = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut proportional = prop.clone();
    proportional.extend(defaults.iter().cloned());
    proportional.extend(fallbacks.iter().cloned());
    fonts.families.insert(FontFamily::Proportional, proportional);

    let mut med = vec![medium];
    med.extend(prop);
    med.extend(defaults);
    med.extend(fallbacks.iter().cloned());
    fonts.families.insert(FontFamily::Name("medium".into()), med);

    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        mono.extend(fallbacks);
    }
    ctx.set_fonts(fonts);
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Apply the Fluent look to egui's built-in widgets (menus, text fields, sliders...).
pub fn apply_style(ctx: &egui::Context, p: &Palette, s: &Settings) {
    let mut style: Style = (*ctx.global_style()).clone();
    let fs = s.font_scale;
    style.text_styles = [
        (TextStyle::Small, regular(11.0 * fs)),
        (TextStyle::Body, regular(14.0 * fs)),
        (TextStyle::Button, regular(14.0 * fs)),
        (TextStyle::Heading, medium(20.0 * fs)),
        (TextStyle::Monospace, FontId::monospace(13.0 * fs)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.menu_margin = Margin::same(4);
    style.spacing.interact_size.y = 30.0;
    style.spacing.slider_width = 200.0;
    style.spacing.scroll.bar_width = 4.0;
    style.spacing.scroll.floating_allocated_width = 0.0;
    style.spacing.scroll.floating = true;
    // Content melts into the edges of scroll areas instead of being cut off.
    style.spacing.scroll.fade = egui::style::ScrollFadeStyle { strength: 0.9, size: 26.0 };
    style.spacing.scroll.kinetic.rubber_band = s.animations;
    style.interaction.selectable_labels = false;
    // Menus, tooltips and egui's own widgets fade with the same rhythm.
    motion::set_enabled(s.animations);
    style.animation_time = motion::dur(0.14);
    style.scroll_animation = if s.animations {
        egui::style::ScrollAnimation::default()
    } else {
        egui::style::ScrollAnimation::none()
    };

    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    v.window_fill = p.menu;
    v.panel_fill = Color32::TRANSPARENT;
    v.window_stroke = Stroke::new(1.0, p.stroke);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 110 } else { 40 }),
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 100 } else { 35 }),
    };
    v.extreme_bg_color = p.field;
    v.faint_bg_color = p.card;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = with_alpha(p.accent, 0.35);
    v.selection.stroke = Stroke::new(1.5, p.accent);
    v.text_cursor.stroke = Stroke::new(1.5, p.text);

    let r = CornerRadius::same(4);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.card;
    w.noninteractive.weak_bg_fill = p.card;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.divider);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text2);
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = p.field;
    w.inactive.weak_bg_fill = p.field;
    w.inactive.bg_stroke = Stroke::new(1.0, p.stroke);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = r;

    w.hovered.bg_fill = p.field_hover;
    w.hovered.weak_bg_fill = p.field_hover;
    w.hovered.bg_stroke = Stroke::new(1.0, p.stroke);
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = p.field;
    w.active.weak_bg_fill = p.field;
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.0, p.text);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;

    w.open = w.active;
    style.visuals = v;
    ctx.set_global_style(style);
}

/// Load an RGBA image into a texture.
pub fn texture_from_rgba(ctx: &egui::Context, name: &str, img: &image::RgbaImage) -> egui::TextureHandle {
    let ci =
        egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
    ctx.load_texture(name, ci, egui::TextureOptions::LINEAR)
}

/// The app icon for window title bars and task switchers.
pub fn window_icon() -> egui::IconData {
    let img = crate::brand::app_icon(64).unwrap_or_else(|| image::RgbaImage::new(1, 1));
    egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}
