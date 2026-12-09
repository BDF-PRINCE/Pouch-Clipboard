//! Building blocks shared by the Settings pages: navigation, cards, toggles,
//! buttons, key caps, links and the logo.

use super::*;

// ---------------------------------------------------------------------------
// Widgets

impl SettingsApp {
    pub(super) fn nav(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        ui.add_space(6.0);
        // Profile-like header
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
        let c = Rect::from_center_size(pos2(r.left() + 28.0, r.center().y), vec2(44.0, 44.0));
        ui.painter().circle_filled(c.center(), 22.0, with_alpha(pal.accent, 0.2));
        paint_logo(ui, &self.logo, c.shrink(10.0));
        ui.painter().text(
            pos2(c.right() + 12.0, r.center().y - 9.0),
            Align2::LEFT_CENTER,
            "Pouch Clipboard",
            medium(15.0),
            pal.text,
        );
        ui.painter().text(
            pos2(c.right() + 12.0, r.center().y + 10.0),
            Align2::LEFT_CENTER,
            if self.daemon_ok { "Running" } else { "Service not running" },
            regular(12.0),
            if self.daemon_ok { pal.text2 } else { pal.danger },
        );
        ui.add_space(10.0);
        // The selection is painted under the items once their places are
        // known, so it can glide from one to the next.
        let ctx = ui.ctx().clone();
        let under = ui.painter().add(egui::Shape::Noop);
        let mut picked = None;
        let mut active_rect = None;
        for (page, icon, label) in PAGES {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
            let active = self.page == page;
            if active {
                active_rect = Some(rect);
            }
            let h = motion::hover(&ctx, resp.id.with("hover"), resp.hovered() && !active);
            if h > 0.0 {
                ui.painter().rect_filled(rect, 4, pal.subtle_hover.gamma_multiply(h));
            }
            let press = motion::hover(&ctx, resp.id.with("press"), resp.is_pointer_button_down_on());
            let on = motion::presence(&ctx, resp.id.with("on"), active, motion::NORMAL);
            // Items lean in a little on hover and when chosen.
            let nudge = 3.0 * h.max(on);
            icons::paint(
                ui.painter(),
                Rect::from_center_size(
                    pos2(rect.left() + 22.0 + nudge, rect.center().y),
                    vec2(16.0, 16.0) * (1.0 - 0.12 * press),
                ),
                icon,
                mix(pal.text, pal.accent, on * 0.85),
            );
            ui.painter().text(
                pos2(rect.left() + 44.0 + nudge, rect.center().y),
                Align2::LEFT_CENTER,
                label,
                regular(14.0),
                pal.text,
            );
            if resp.clicked() {
                picked = Some(page);
            }
            ui.add_space(2.0);
        }
        if let Some(r) = active_rect {
            let y = motion::tween(
                &ctx,
                egui::Id::unique("nav-sel-y"),
                r.top(),
                motion::NORMAL + 0.06,
                motion::ease_out_cubic,
            );
            let travel = (y - r.top()).abs();
            let sel = Rect::from_min_size(pos2(r.left(), y), r.size());
            let pill_h = 16.0 + (travel * 0.25).min(22.0);
            let pill = Rect::from_center_size(pos2(sel.left() + 1.5, sel.center().y), vec2(3.0, pill_h));
            // A faint accent light sits behind the chosen item.
            let glow = with_alpha(pal.accent, if pal.dark { 0.12 } else { 0.08 });
            let mut shapes = vec![egui::Shape::rect_filled(sel, 4, pal.card_hover)];
            shapes.extend(motion::glow_shape(
                sel,
                4.0,
                pos2(sel.left(), sel.center().y),
                vec2(180.0, 34.0),
                glow,
            ));
            shapes.push(egui::Shape::rect_filled(pill, 2, pal.accent));
            ui.painter().set(under, egui::Shape::Vec(shapes));
        }
        if let Some(p) = picked {
            self.open_page(p);
        }
    }

    pub(super) fn page_title(&self, ui: &mut Ui, title: &str) {
        ui.add_space(8.0);
        ui.label(egui::RichText::new(title).font(medium(28.0)).color(self.pal.text));
        ui.add_space(14.0);
    }

    pub(super) fn group(&self, ui: &mut Ui, title: &str) {
        ui.add_space(14.0);
        ui.label(egui::RichText::new(title).font(medium(14.0)).color(self.pal.text));
        ui.add_space(4.0);
    }

    /// A Windows 11 settings card: icon, title, description, control on the right.
    pub(super) fn row(
        &self,
        ui: &mut Ui,
        icon: Option<Icon>,
        title: &str,
        desc: &str,
        control: impl FnOnce(&mut Ui),
    ) {
        row_with(&self.pal, ui, icon, title, desc, control);
    }

    pub(super) fn info_card(&self, ui: &mut Ui, icon: Icon, text: &str) {
        let pal = self.pal;
        Frame::NONE
            .fill(with_alpha(pal.accent, 0.10))
            .stroke(Stroke::new(1.0, with_alpha(pal.accent, 0.25)))
            .corner_radius(6)
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    icons::paint(ui.painter(), r, icon, pal.accent);
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(egui::RichText::new(text).size(12.5).color(pal.text)).wrap());
                });
            });
    }
}

pub(super) fn row_with(
    pal: &Palette,
    ui: &mut Ui,
    icon: Option<Icon>,
    title: &str,
    desc: &str,
    control: impl FnOnce(&mut Ui),
) {
    let pal = *pal;
    // Hover brightens the card; the pointer position from last frame drives it
    // (a frame can't know it's hovered before it's laid out).
    let id = ui.scope_id().with(("row", title));
    let was_hovered = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let h = motion::hover(ui.ctx(), id.with("t"), was_hovered);
    let resp = Frame::NONE
        .fill(mix(pal.card, pal.card_hover, h * 0.7))
        .stroke(Stroke::new(1.0, mix(pal.stroke, with_alpha(pal.accent, 0.25), h * 0.6)))
        .corner_radius(6)
        .inner_margin(Margin { left: 16, right: 16, top: 12, bottom: 12 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(42.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().slider_width = 170.0;
                if let Some(icon) = icon {
                    let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    icons::paint(ui.painter(), r, icon, pal.text);
                    ui.add_space(10.0);
                }
                let text_w = (ui.available_width() * 0.5).max(170.0);
                ui.vertical(|ui| {
                    ui.set_max_width(text_w);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(egui::RichText::new(title).size(14.0).color(pal.text));
                    if !desc.is_empty() {
                        ui.add(
                            egui::Label::new(egui::RichText::new(desc).size(12.0).color(pal.text2)).wrap(),
                        );
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| control(ui));
            });
        })
        .response;
    let hovered = resp.contains_pointer();
    if hovered != was_hovered {
        ui.ctx().data_mut(|d| d.insert_temp(id, hovered));
        ui.ctx().request_repaint();
    }
}

/// Fluent toggle switch with an On/Off label.
pub(super) fn toggle(ui: &mut Ui, pal: &Palette, on: &mut bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(40.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let ctx = ui.ctx();
    // The knob slides with a little overshoot, the track cross-fades to the
    // accent, and the knob stretches while pressed (like Windows 11).
    let t = motion::tween(ctx, resp.id.with("pos"), if *on { 1.0 } else { 0.0 }, 0.28, motion::ease_out_back);
    let fill = motion::presence(ctx, resp.id.with("fill"), *on, motion::FAST + 0.04);
    let hover = motion::hover(ctx, resp.id.with("hover"), resp.hovered());
    let press = motion::hover(ctx, resp.id.with("press"), resp.is_pointer_button_down_on());
    let p = ui.painter();
    if fill < 1.0 {
        p.rect_filled(rect, 10, pal.subtle_hover.gamma_multiply(hover * (1.0 - fill)));
        p.rect_stroke(
            rect.shrink(0.5),
            10,
            Stroke::new(1.0, pal.text2.gamma_multiply(1.0 - fill)),
            StrokeKind::Inside,
        );
    }
    if fill > 0.0 {
        let accent = mix(pal.accent, crate::ui::darken(pal.accent, -0.08), hover);
        p.rect_filled(rect, 10, accent.gamma_multiply(fill));
    }
    let knob_r = 6.0 + hover;
    let stretch = 5.0 * press;
    let x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), t);
    let knob = Rect::from_center_size(pos2(x, rect.center().y), vec2(knob_r * 2.0 + stretch, knob_r * 2.0));
    p.rect_filled(knob, knob_r, mix(pal.text2, pal.on_accent, fill));
    ui.add_space(8.0);
    ui.label(egui::RichText::new(if *on { "On" } else { "Off" }).color(pal.text));
    resp
}

pub(super) fn slider<T: egui::emath::Numeric>(
    ui: &mut Ui,
    v: &mut T,
    range: std::ops::RangeInclusive<T>,
    suffix: &str,
) {
    ui.add(egui::Slider::new(v, range).suffix(suffix).trailing_fill(true));
}

pub(super) fn button(ui: &mut Ui, pal: &Palette, label: &str, accent: bool) -> egui::Response {
    let (fill, text) = if accent { (pal.accent, pal.on_accent) } else { (pal.field, pal.text) };
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(text))
            .fill(fill)
            .stroke(Stroke::new(1.0, if accent { Color32::TRANSPARENT } else { pal.stroke }))
            .corner_radius(4)
            .min_size(vec2(96.0, 32.0)),
    )
}

pub(super) fn danger_button(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(Color32::WHITE))
            .fill(Color32::from_rgb(196, 43, 28))
            .corner_radius(4)
            .min_size(vec2(96.0, 32.0)),
    )
}

pub(super) fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    pal: &Palette,
    value: &mut T,
    options: &[(T, &str)],
) {
    let base = ui.scope_id().with(("seg", value as *const T as usize));
    for (v, label) in options.iter().rev() {
        let selected = *value == *v;
        let t = motion::presence(ui.ctx(), base.with(*label), selected, motion::NORMAL);
        let b = egui::Button::new(egui::RichText::new(*label).color(mix(pal.text, pal.on_accent, t)))
            .fill(mix(pal.field, pal.accent, t))
            .stroke(Stroke::new(1.0, pal.stroke.gamma_multiply(1.0 - t)))
            .corner_radius(4)
            .min_size(vec2(72.0, 30.0));
        if ui.add(b).clicked() {
            *value = *v;
        }
    }
}

pub(super) const GITHUB_URL: &str = "https://github.com/BDF-PRINCE";
pub(super) const KOFI_URL: &str = "https://ko-fi.com/bdf_prince";
pub(super) const KOFI_RED: Color32 = Color32::from_rgb(255, 94, 91);

pub(super) fn open_url(url: &str) {
    util::open(url);
}

/// Accent-colored text link with a hover underline.
pub(super) fn link(ui: &mut Ui, pal: &Palette, text: &str) -> egui::Response {
    let g = ui.painter().layout_no_wrap(text.to_string(), medium(14.0), pal.accent);
    let (r, resp) = ui.allocate_exact_size(g.size() + vec2(4.0, 4.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(GITHUB_URL);
    let color = if resp.hovered() { crate::ui::with_alpha(pal.accent, 0.8) } else { pal.accent };
    let pos = r.min + vec2(2.0, 2.0);
    let w = g.size().x;
    let h = g.size().y;
    ui.painter().galley(pos, g, color);
    if resp.hovered() {
        ui.painter()
            .line_segment([pos2(pos.x, pos.y + h), pos2(pos.x + w, pos.y + h)], Stroke::new(1.0, color));
    }
    resp
}

/// Ko-fi style "Buy me a coffee" button.
pub(super) fn kofi_button(ui: &mut Ui) -> egui::Response {
    let label = "Buy me a coffee";
    let g = ui.painter().layout_no_wrap(label.into(), medium(14.0), Color32::WHITE);
    let size = vec2(g.size().x + 56.0, 38.0);
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(KOFI_URL);
    let fill = if resp.is_pointer_button_down_on() {
        crate::ui::darken(KOFI_RED, 0.15)
    } else if resp.hovered() {
        crate::ui::darken(KOFI_RED, 0.07)
    } else {
        KOFI_RED
    };
    let p = ui.painter();
    p.rect_filled(r, 19, fill);
    icons::paint(
        p,
        Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), vec2(20.0, 20.0)),
        Icon::Coffee,
        Color32::WHITE,
    );
    p.galley(pos2(r.left() + 42.0, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
    resp
}

pub(super) fn logo_texture(ctx: &egui::Context, accent: Color32) -> Option<TextureHandle> {
    let img = crate::brand::glyph(128, [accent.r(), accent.g(), accent.b()], 0.0)?;
    Some(crate::ui::texture_from_rgba(ctx, "pouch-logo", &img))
}

pub(super) fn paint_logo(ui: &Ui, logo: &Option<TextureHandle>, rect: Rect) {
    if let Some(t) = logo {
        egui::Image::new((t.id(), rect.size())).paint_at(ui, rect);
    }
}

pub(super) fn keycap(ui: &mut Ui, pal: &Palette, label: &str) {
    let g = ui.painter().layout_no_wrap(label.to_string(), medium(13.0), pal.text);
    let size = vec2(g.size().x + 20.0, 30.0);
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(r, 5, pal.field_hover);
    ui.painter().rect_stroke(r, 5, Stroke::new(1.0, pal.stroke), StrokeKind::Inside);
    ui.painter().line_segment(
        [pos2(r.left() + 3.0, r.bottom() - 0.5), pos2(r.right() - 3.0, r.bottom() - 0.5)],
        Stroke::new(2.0, pal.divider),
    );
    ui.painter().galley(r.center() - g.size() / 2.0, g, pal.text);
}

pub(super) fn key_names() -> Vec<String> {
    let mut keys: Vec<String> = ('A'..='Z').map(|c| c.to_string()).collect();
    keys.extend(('0'..='9').map(|c| c.to_string()));
    keys.extend((1..=12).map(|n| format!("F{n}")));
    keys.extend(
        [
            "SPACE",
            "INSERT",
            "grave",
            "period",
            "comma",
            "semicolon",
            "slash",
            "backslash",
            "TAB",
            "HOME",
            "END",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    keys
}

pub(super) fn position_label(p: PopupPosition) -> &'static str {
    match p {
        PopupPosition::Cursor => "Centered on the pointer",
        PopupPosition::Center => "Center of the screen",
        PopupPosition::BottomRight => "Bottom right",
        PopupPosition::BottomCenter => "Bottom center",
        PopupPosition::TopRight => "Top right",
    }
}

pub(super) fn tab_label(t: Tab) -> &'static str {
    match t {
        Tab::Clipboard => "Clipboard",
        Tab::Secret => "Secret",
        Tab::Emoji => "Emoji",
    }
}

/// Colorful blobs used as a stand-in desktop in the preview.
pub(super) fn sample_wallpaper(w: u32, h: u32) -> image::RgbaImage {
    let blobs = [
        (0.2, 0.25, 0.35, [255u8, 120, 60]),
        (0.8, 0.3, 0.3, [60, 140, 255]),
        (0.4, 0.75, 0.35, [170, 80, 230]),
        (0.85, 0.85, 0.25, [40, 200, 150]),
    ];
    image::RgbaImage::from_fn(w, h, |x, y| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        let mut c = [24.0f32, 26.0, 40.0];
        for (bx, by, r, col) in blobs {
            let d = ((fx - bx).powi(2) + (fy - by).powi(2)).sqrt();
            let k = (1.0 - d / r).clamp(0.0, 1.0).powf(1.5);
            for i in 0..3 {
                c[i] = c[i] * (1.0 - k) + col[i] as f32 * k;
            }
        }
        image::Rgba([c[0] as u8, c[1] as u8, c[2] as u8, 255])
    })
}
