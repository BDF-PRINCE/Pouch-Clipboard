//! The bigger Settings window, laid out like Windows 11 Settings.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align, Align2, Color32, CornerRadius, Frame, Margin, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui};

use crate::config::{BackgroundMode, BlurEngine, CustomBackground, PopupPosition, Settings, Tab, Theme};
use crate::ipc::{self, Request};
use crate::store::{History, Vault};
use crate::ui::emoji::EmojiRenderer;
use crate::ui::icons::{self, Icon};
use crate::ui::{medium, regular, with_alpha, Palette};
use crate::{hypr, imaging, paths, util};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Appearance,
    Background,
    Clipboard,
    Secret,
    Emoji,
    Shortcuts,
    Startup,
    About,
}

const PAGES: [(Page, Icon, &str); 8] = [
    (Page::Appearance, Icon::Palette, "Appearance"),
    (Page::Background, Icon::Blur, "Background & blur"),
    (Page::Clipboard, Icon::Clipboard, "Clipboard"),
    (Page::Secret, Icon::Lock, "Secret vault"),
    (Page::Emoji, Icon::Smiley, "Emoji"),
    (Page::Shortcuts, Icon::Keyboard, "Shortcuts"),
    (Page::Startup, Icon::Rocket, "Startup & data"),
    (Page::About, Icon::Info, "About"),
];

const ACCENTS: [[u8; 3]; 12] = [
    [76, 194, 255],
    [0, 120, 212],
    [107, 105, 214],
    [177, 70, 194],
    [234, 0, 94],
    [232, 17, 35],
    [255, 140, 0],
    [255, 185, 0],
    [16, 137, 62],
    [0, 178, 148],
    [0, 204, 106],
    [118, 118, 118],
];

pub fn run() -> eframe::Result {
    let _ = util::atomic_write(&paths::settings_pid_file(), std::process::id().to_string().as_bytes());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id(hypr::SETTINGS_CLASS)
            .with_title("Pouch Settings")
            .with_inner_size([1000.0, 700.0])
            .with_min_inner_size([760.0, 520.0])
            .with_icon(window_icon())
            .with_decorations(false)
            .with_transparent(true),
        renderer: eframe::Renderer::Glow,
        centered: cfg!(windows),
        ..Default::default()
    };
    let r = eframe::run_native(
        "pouch-settings",
        options,
        Box::new(|cc| Ok(Box::new(SettingsApp::new(cc)))),
    );
    let _ = std::fs::remove_file(paths::settings_pid_file());
    r
}

struct SettingsApp {
    s: Settings,
    saved: Settings,
    page: Page,
    pal: Palette,
    dirty_since: Option<Instant>,
    status: Option<(String, Instant)>,
    bg_thumbs: HashMap<String, Option<TextureHandle>>,
    preview: Option<(String, TextureHandle)>,
    sample_wall: Option<image::RgbaImage>,
    file_rx: Option<Receiver<Option<PathBuf>>>,
    export_rx: Option<Receiver<Option<PathBuf>>>,
    conflicts: (String, Vec<String>),
    daemon_ok: bool,
    last_check: Instant,
    confirm_clear: Option<Instant>,
    emoji: EmojiRenderer,
    hyprland: bool,
    /// The Pouch icon (assets/pouch-icon.svg) in the accent color.
    logo: Option<TextureHandle>,
}

impl SettingsApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::ui::install_fonts(&cc.egui_ctx);
        let s = Settings::load();
        let pal = Palette::from_settings(&s);
        let s_accent = pal.accent;
        crate::ui::apply_style(&cc.egui_ctx, &pal, &s);
        Self {
            saved: s.clone(),
            s,
            page: std::env::args()
                .nth(2)
                .and_then(|a| PAGES.iter().find(|(_, _, l)| l.to_lowercase().starts_with(&a.to_lowercase())))
                .map(|(p, _, _)| *p)
                .unwrap_or(Page::Appearance),
            pal,
            dirty_since: None,
            status: None,
            bg_thumbs: HashMap::new(),
            preview: None,
            sample_wall: None,
            file_rx: None,
            export_rx: None,
            conflicts: (String::new(), Vec::new()),
            daemon_ok: ipc::daemon_running(),
            last_check: Instant::now(),
            confirm_clear: None,
            emoji: EmojiRenderer::new(),
            hyprland: hypr::available(),
            logo: logo_texture(&cc.egui_ctx, s_accent),
        }
    }

    fn save_now(&mut self) {
        self.s.sanitize();
        match self.s.save() {
            Ok(()) => {
                let _ = ipc::send(&Request::Reload);
                self.status = Some(("Saved".into(), Instant::now()));
            }
            Err(e) => self.status = Some((format!("Couldn't save: {e}"), Instant::now())),
        }
        self.saved = self.s.clone();
        self.dirty_since = None;
    }
}

impl eframe::App for SettingsApp {
    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.s != self.saved {
            let style_changed = self.s.theme != self.saved.theme
                || self.s.accent != self.saved.accent
                || self.s.card_opacity != self.saved.card_opacity
                || self.s.panel_opacity != self.saved.panel_opacity
                || self.s.font_scale != self.saved.font_scale;
            if style_changed {
                self.logo = logo_texture(ctx, Palette::from_settings(&self.s).accent);
                self.pal = Palette::from_settings(&self.s);
                crate::ui::apply_style(ctx, &self.pal, &self.s);
            }
            if self.dirty_since.is_none() {
                self.dirty_since = Some(Instant::now());
            }
        }
        if let Some(t) = self.dirty_since {
            if t.elapsed() > Duration::from_millis(400) {
                self.save_now();
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if self.last_check.elapsed() > Duration::from_secs(2) {
            self.last_check = Instant::now();
            self.daemon_ok = ipc::daemon_running();
        }
        if let Some(rx) = &self.file_rx {
            if let Ok(res) = rx.try_recv() {
                self.file_rx = None;
                if let Some(path) = res {
                    self.add_background(&path);
                }
            }
        }
        if let Some(rx) = &self.export_rx {
            if let Ok(res) = rx.try_recv() {
                self.export_rx = None;
                if let Some(dest) = res {
                    let msg = match std::fs::copy(paths::secrets_file(), &dest) {
                        Ok(_) => format!("Vault backup saved to {}", dest.display()),
                        Err(e) => format!("Backup failed: {e}"),
                    };
                    self.status = Some((msg, Instant::now()));
                }
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.s != self.saved {
            self.save_now();
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.emoji.begin_frame();
        let full = ui.max_rect();
        let pal = self.pal;
        let radius = CornerRadius::same(self.s.corner_radius.round() as u8);
        let bg = if pal.dark {
            Color32::from_rgba_unmultiplied(32, 32, 32, 235)
        } else {
            Color32::from_rgba_unmultiplied(243, 243, 243, 240)
        };
        ui.painter().rect_filled(full, radius, bg);
        ui.painter().rect_stroke(full.shrink(0.5), radius, Stroke::new(1.0, pal.stroke), StrokeKind::Inside);

        // Title bar (drag to move)
        let title = Rect::from_min_size(full.min, vec2(full.width(), 46.0));
        let drag = ui.interact(title, ui.scope_id().with("title-drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        paint_logo(ui, &self.logo, Rect::from_center_size(pos2(title.left() + 26.0, title.center().y), vec2(18.0, 18.0)));
        ui.painter().text(
            pos2(title.left() + 46.0, title.center().y),
            Align2::LEFT_CENTER,
            "Pouch Settings",
            regular(12.5),
            pal.text,
        );
        let close_rect = Rect::from_min_size(pos2(title.right() - 50.0, title.top() + 6.0), vec2(44.0, 34.0));
        let close = ui.interact(close_rect, ui.scope_id().with("close"), Sense::click());
        if close.hovered() {
            ui.painter().rect_filled(close_rect, 4, Color32::from_rgb(196, 43, 28));
        }
        icons::paint(
            ui.painter(),
            Rect::from_center_size(close_rect.center(), vec2(14.0, 14.0)),
            Icon::Close,
            if close.hovered() { Color32::WHITE } else { pal.text },
        );
        if close.clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }

        // Navigation
        let nav = Rect::from_min_max(pos2(full.left(), title.bottom()), pos2(full.left() + 270.0, full.bottom()));
        let mut nav_ui = ui.new_child(egui::UiBuilder::new().max_rect(nav.shrink2(vec2(12.0, 8.0))));
        self.nav(&mut nav_ui);

        // Page
        let content = Rect::from_min_max(pos2(nav.right(), title.bottom()), full.max);
        let mut page_ui = ui.new_child(egui::UiBuilder::new().max_rect(content));
        egui::ScrollArea::vertical()
            .id_salt(("page", self.page as u8))
            .auto_shrink([false, false])
            .show(&mut page_ui, |ui| {
                Frame::NONE
                    .inner_margin(Margin { left: 16, right: 36, top: 4, bottom: 36 })
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width().min(820.0));
                        ui.spacing_mut().item_spacing.y = 4.0;
                        match self.page {
                            Page::Appearance => self.page_appearance(ui),
                            Page::Background => self.page_background(ui),
                            Page::Clipboard => self.page_clipboard(ui),
                            Page::Secret => self.page_secret(ui),
                            Page::Emoji => self.page_emoji(ui),
                            Page::Shortcuts => self.page_shortcuts(ui),
                            Page::Startup => self.page_startup(ui),
                            Page::About => self.page_about(ui),
                        }
                    });
            });

        // Status toast
        if let Some((msg, at)) = &self.status {
            let t = at.elapsed().as_secs_f32();
            if t < 2.5 {
                let a = if t > 2.0 { (2.5 - t) / 0.5 } else { 1.0 };
                let p = ui.painter();
                let g = p.layout_no_wrap(msg.clone(), regular(12.5), with_alpha(pal.text, a));
                let r = Rect::from_min_size(
                    pos2(full.right() - g.size().x - 48.0, full.bottom() - 46.0),
                    g.size() + vec2(32.0, 14.0),
                );
                p.rect_filled(r, 6, with_alpha(pal.menu, a));
                p.rect_stroke(r, 6, Stroke::new(1.0, with_alpha(pal.stroke, a)), StrokeKind::Inside);
                icons::paint(p, Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(12.0, 12.0)), Icon::Check, with_alpha(pal.accent, a));
                p.galley(r.min + vec2(24.0, 7.0), g, pal.text);
                ui.ctx().request_repaint();
            } else {
                self.status = None;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Widgets

impl SettingsApp {
    fn nav(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        ui.add_space(6.0);
        // Profile-like header
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
        let c = Rect::from_center_size(pos2(r.left() + 28.0, r.center().y), vec2(44.0, 44.0));
        ui.painter().circle_filled(c.center(), 22.0, with_alpha(pal.accent, 0.2));
        paint_logo(ui, &self.logo, c.shrink(10.0));
        ui.painter().text(pos2(c.right() + 12.0, r.center().y - 9.0), Align2::LEFT_CENTER, "Pouch Clipboard", medium(15.0), pal.text);
        ui.painter().text(
            pos2(c.right() + 12.0, r.center().y + 10.0),
            Align2::LEFT_CENTER,
            if self.daemon_ok { "Running" } else { "Service not running" },
            regular(12.0),
            if self.daemon_ok { pal.text2 } else { pal.danger },
        );
        ui.add_space(10.0);
        for (page, icon, label) in PAGES {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
            let active = self.page == page;
            if active || resp.hovered() {
                ui.painter().rect_filled(rect, 4, if active { pal.card_hover } else { pal.subtle_hover });
            }
            if active {
                let pill = Rect::from_min_size(pos2(rect.left(), rect.center().y - 8.0), vec2(3.0, 16.0));
                ui.painter().rect_filled(pill, 2, pal.accent);
            }
            icons::paint(
                ui.painter(),
                Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(16.0, 16.0)),
                icon,
                pal.text,
            );
            ui.painter().text(pos2(rect.left() + 44.0, rect.center().y), Align2::LEFT_CENTER, label, regular(14.0), pal.text);
            if resp.clicked() {
                self.page = page;
            }
            ui.add_space(2.0);
        }
    }

    fn page_title(&self, ui: &mut Ui, title: &str) {
        ui.add_space(8.0);
        ui.label(egui::RichText::new(title).font(medium(28.0)).color(self.pal.text));
        ui.add_space(14.0);
    }

    fn group(&self, ui: &mut Ui, title: &str) {
        ui.add_space(14.0);
        ui.label(egui::RichText::new(title).font(medium(14.0)).color(self.pal.text));
        ui.add_space(4.0);
    }

    /// A Windows 11 settings card: icon, title, description, control on the right.
    fn row(&self, ui: &mut Ui, icon: Option<Icon>, title: &str, desc: &str, control: impl FnOnce(&mut Ui)) {
        row_with(&self.pal, ui, icon, title, desc, control);
    }

    fn info_card(&self, ui: &mut Ui, icon: Icon, text: &str) {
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

fn row_with(pal: &Palette, ui: &mut Ui, icon: Option<Icon>, title: &str, desc: &str, control: impl FnOnce(&mut Ui)) {
    let pal = *pal;
    Frame::NONE
        .fill(pal.card)
        .stroke(Stroke::new(1.0, pal.stroke))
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
                        ui.add(egui::Label::new(egui::RichText::new(desc).size(12.0).color(pal.text2)).wrap());
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| control(ui));
            });
        });
}

/// Fluent toggle switch with an On/Off label.
fn toggle(ui: &mut Ui, pal: &Palette, on: &mut bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(40.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
    let p = ui.painter();
    if *on {
        p.rect_filled(rect, 10, pal.accent);
    } else {
        p.rect_stroke(rect.shrink(0.5), 10, Stroke::new(1.0, pal.text2), StrokeKind::Inside);
    }
    let knob_r = if resp.hovered() { 7.0 } else { 6.0 };
    let x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), t);
    p.circle_filled(pos2(x, rect.center().y), knob_r, if *on { pal.on_accent } else { pal.text2 });
    ui.add_space(8.0);
    ui.label(egui::RichText::new(if *on { "On" } else { "Off" }).color(pal.text));
    resp
}

fn slider<T: egui::emath::Numeric>(ui: &mut Ui, v: &mut T, range: std::ops::RangeInclusive<T>, suffix: &str) {
    ui.add(egui::Slider::new(v, range).suffix(suffix).trailing_fill(true));
}

fn button(ui: &mut Ui, pal: &Palette, label: &str, accent: bool) -> egui::Response {
    let (fill, text) = if accent { (pal.accent, pal.on_accent) } else { (pal.field, pal.text) };
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(text))
            .fill(fill)
            .stroke(Stroke::new(1.0, if accent { Color32::TRANSPARENT } else { pal.stroke }))
            .corner_radius(4)
            .min_size(vec2(96.0, 32.0)),
    )
}

fn danger_button(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(Color32::WHITE))
            .fill(Color32::from_rgb(196, 43, 28))
            .corner_radius(4)
            .min_size(vec2(96.0, 32.0)),
    )
}

fn segmented<T: PartialEq + Copy>(ui: &mut Ui, pal: &Palette, value: &mut T, options: &[(T, &str)]) {
    for (v, label) in options.iter().rev() {
        let selected = *value == *v;
        let b = egui::Button::new(egui::RichText::new(*label).color(if selected { pal.on_accent } else { pal.text }))
            .fill(if selected { pal.accent } else { pal.field })
            .stroke(Stroke::new(1.0, if selected { Color32::TRANSPARENT } else { pal.stroke }))
            .corner_radius(4)
            .min_size(vec2(72.0, 30.0));
        if ui.add(b).clicked() {
            *value = *v;
        }
    }
}

// ---------------------------------------------------------------------------
// Pages

impl SettingsApp {
    fn page_appearance(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Appearance");
        let mut s = self.s.clone();

        self.group(ui, "Theme");
        self.row(ui, Some(Icon::Palette), "Mode", "Dark or light, like Windows' app mode", |ui| {
            segmented(ui, &pal, &mut s.theme, &[(Theme::Dark, "Dark"), (Theme::Light, "Light")]);
        });
        self.row(ui, None, "Accent color", "Indicators, toggles and buttons", |ui| {
            let mut rgb = s.accent;
            egui::color_picker::color_edit_button_srgb(ui, &mut rgb);
            s.accent = rgb;
            ui.add_space(6.0);
            for c in ACCENTS.iter().rev() {
                let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                let col = Color32::from_rgb(c[0], c[1], c[2]);
                ui.painter().rect_filled(r, 4, col);
                if s.accent == *c {
                    ui.painter().rect_stroke(r.expand(2.0), 5, Stroke::new(2.0, pal.text), StrokeKind::Outside);
                }
                if resp.clicked() {
                    s.accent = *c;
                }
            }
        });

        self.group(ui, "Popup");
        self.row(ui, None, "Panel opacity", "How solid the popup is in Solid mode (lower = see-through)", |ui| {
            slider(ui, &mut s.panel_opacity, 0.2..=1.0, "");
        });
        self.row(ui, None, "Card opacity", "How strongly item cards stand out from the panel", |ui| {
            slider(ui, &mut s.card_opacity, 0.0..=0.25, "");
        });
        self.row(ui, None, "Corner radius", "Windows 11 uses 8 px", |ui| {
            slider(ui, &mut s.corner_radius, 0.0..=20.0, " px");
        });
        self.row(ui, None, "Text size", "Scales all text in the popup", |ui| {
            slider(ui, &mut s.font_scale, 0.8..=1.4, "×");
        });
        self.row(ui, None, "Popup size", "Width × height in logical pixels", |ui| {
            ui.add(egui::DragValue::new(&mut s.popup_height).range(320.0..=1200.0).speed(2.0).suffix(" px"));
            ui.label("×");
            ui.add(egui::DragValue::new(&mut s.popup_width).range(300.0..=900.0).speed(2.0).suffix(" px"));
        });
        self.row(ui, None, "Where the popup opens", "Centered on the pointer opens it right where you are", |ui| {
            egui::ComboBox::from_id_salt("pos")
                .width(170.0)
                .selected_text(position_label(s.position))
                .show_ui(ui, |ui| {
                    for p in [
                        PopupPosition::Cursor,
                        PopupPosition::Center,
                        PopupPosition::BottomRight,
                        PopupPosition::BottomCenter,
                        PopupPosition::TopRight,
                    ] {
                        ui.selectable_value(&mut s.position, p, position_label(p));
                    }
                });
        });
        self.row(ui, None, "Open animation", "Hyprland's pop-in animation when the popup appears", |ui| {
            toggle(ui, &pal, &mut s.open_animation);
        });

        self.group(ui, "Items");
        self.row(ui, Some(Icon::Clock), "Show time copied", "\"just now\", \"2m ago\" under each item", |ui| {
            toggle(ui, &pal, &mut s.show_timestamps);
        });
        self.row(ui, Some(Icon::Text), "Preview lines", "How many lines of text each item shows", |ui| {
            slider(ui, &mut s.preview_lines, 1..=10, "");
        });
        self.row(ui, None, "Open on tab", "Which tab the popup shows first", |ui| {
            ui.add_enabled_ui(!s.remember_tab, |ui| {
                egui::ComboBox::from_id_salt("tab")
                    .width(130.0)
                    .selected_text(tab_label(s.start_tab))
                    .show_ui(ui, |ui| {
                        for t in [Tab::Clipboard, Tab::Secret, Tab::Emoji] {
                            ui.selectable_value(&mut s.start_tab, t, tab_label(t));
                        }
                    });
            });
        });
        self.row(ui, None, "Remember last tab", "Reopen on the tab you used last", |ui| {
            toggle(ui, &pal, &mut s.remember_tab);
        });
        self.s = s;
    }

    fn page_background(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Background & blur");

        // Live preview + mode tiles
        ui.horizontal_top(|ui| {
            self.preview_card(ui);
            ui.add_space(12.0);
            ui.vertical(|ui| {
                let modes = [
                    (BackgroundMode::GlobalBlur, Icon::Blur, "Global blur", "Blurs whatever is behind the popup: your wallpaper and windows. Ignores custom images."),
                    (BackgroundMode::Image, Icon::Image, "Custom image", "One of your own images, each with its own blur, dim and saturation."),
                    (BackgroundMode::Solid, Icon::Palette, "Solid", "A flat tinted panel. Uses Panel opacity from Appearance."),
                ];
                for (mode, icon, title, desc) in modes {
                    let selected = self.s.background == mode;
                    let resp = Frame::NONE
                        .fill(if selected { pal.card_hover } else { pal.card })
                        .stroke(Stroke::new(if selected { 1.5 } else { 1.0 }, if selected { pal.accent } else { pal.stroke }))
                        .corner_radius(6)
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                                icons::paint(ui.painter(), r, icon, if selected { pal.accent } else { pal.text });
                                ui.add_space(6.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.label(egui::RichText::new(title).font(medium(14.0)).color(pal.text));
                                    ui.add(egui::Label::new(egui::RichText::new(desc).size(12.0).color(pal.text2)).wrap());
                                });
                            });
                        })
                        .response
                        .interact(Sense::click());
                    if resp.clicked() {
                        self.s.background = mode;
                    }
                    ui.add_space(4.0);
                }
            });
        });

        let mut s = self.s.clone();
        match s.background {
            BackgroundMode::GlobalBlur => {
                self.group(ui, "Global blur");
                let engine_desc = if cfg!(windows) {
                    "Live: Windows 11 acrylic, blurred in real time. Snapshot: Pouch blurs a capture of the area, with its own strength."
                } else {
                    "Live: the compositor blurs in real time (video, animations). Snapshot: Pouch blurs a capture of the area, with its own strength."
                };
                self.row(ui, Some(Icon::Blur), "Blur engine", engine_desc, |ui| {
                    segmented(ui, &pal, &mut s.blur_engine, &[(BlurEngine::Compositor, "Live"), (BlurEngine::Snapshot, "Snapshot")]);
                });
                if s.blur_engine == BlurEngine::Snapshot {
                    self.row(ui, None, "Blur strength", "Radius of Pouch's own blur", |ui| {
                        slider(ui, &mut s.global_blur_strength, 0.0..=80.0, " px");
                    });
                }
                self.row(ui, None, "Tint", "How much of the panel color sits on top of the blur (acrylic tint)", |ui| {
                    slider(ui, &mut s.global_blur_tint, 0.0..=1.0, "");
                });
                if s.blur_engine == BlurEngine::Compositor && cfg!(windows) {
                    self.info_card(ui, Icon::Info, "Acrylic needs Windows 11. On Windows 10 Pouch uses the solid panel instead; pick Snapshot for a blur there.");
                } else if s.blur_engine == BlurEngine::Compositor {
                    if !self.hyprland {
                        self.info_card(ui, Icon::Info, "Live blur needs a compositor that blurs translucent windows (Hyprland, KDE, Wayfire). Use Snapshot elsewhere.");
                    }
                    self.row(ui, None, "Set Hyprland's blur strength", "Hyprland has one blur strength for every window, so this changes it for all of them while Pouch runs. Off restores it.", |ui| {
                        toggle(ui, &pal, &mut s.override_compositor_blur);
                    });
                    if s.override_compositor_blur {
                        self.row(ui, None, "Blur size", "decoration.blur.size", |ui| {
                            slider(ui, &mut s.compositor_blur_size, 1..=30, "");
                        });
                        self.row(ui, None, "Blur passes", "decoration.blur.passes (more = smoother, heavier)", |ui| {
                            slider(ui, &mut s.compositor_blur_passes, 1..=6, "");
                        });
                    }
                }
            }
            BackgroundMode::Image => {
                self.group(ui, "Your backgrounds");
                self.backgrounds_grid(ui, &mut s);
                if let Some(bg) = s.backgrounds.get_mut(s.active_background) {
                    let name = bg.name.clone();
                    self.group(ui, &format!("\"{name}\""));
                    self.row(ui, Some(Icon::Blur), "Blur", "Blur for this image only", |ui| {
                        slider(ui, &mut bg.blur, 0.0..=60.0, " px");
                    });
                    self.row(ui, None, "Dim", "Darkens (or lightens on the light theme) for legible text", |ui| {
                        slider(ui, &mut bg.dim, 0.0..=0.9, "");
                    });
                    self.row(ui, None, "Saturation", "0 = grayscale, 1 = original, 2 = vivid", |ui| {
                        slider(ui, &mut bg.saturation, 0.0..=2.0, "");
                    });
                    let mut remove = false;
                    self.row(ui, Some(Icon::Trash), "Remove this background", "", |ui| {
                        if button(ui, &pal, "Remove", false).clicked() {
                            remove = true;
                        }
                    });
                    if remove {
                        let idx = s.active_background;
                        let bg = s.backgrounds.remove(idx);
                        let _ = std::fs::remove_file(&bg.path);
                        s.active_background = 0;
                    }
                }
            }
            BackgroundMode::Solid => {
                self.group(ui, "Solid");
                self.row(ui, None, "Panel opacity", "Lower values let the desktop show through (without blur)", |ui| {
                    slider(ui, &mut s.panel_opacity, 0.2..=1.0, "");
                });
            }
        }
        self.s = s;
    }

    fn backgrounds_grid(&mut self, ui: &mut Ui, s: &mut Settings) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let mut select = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
            for (i, bg) in s.backgrounds.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(150.0, 96.0), Sense::click());
                let tex = self
                    .bg_thumbs
                    .entry(bg.path.clone())
                    .or_insert_with(|| {
                        image::open(&bg.path).ok().map(|img| {
                            let t = img.resize_to_fill(300, 192, image::imageops::FilterType::Triangle).to_rgba8();
                            crate::ui::texture_from_rgba(&ctx, &format!("bg-{}", bg.path), &t)
                        })
                    })
                    .clone();
                if let Some(tex) = tex {
                    egui::Image::new((tex.id(), r.size())).corner_radius(6).paint_at(ui, r);
                } else {
                    ui.painter().rect_filled(r, 6, pal.card);
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, "Missing file", regular(12.0), pal.danger);
                }
                if i == s.active_background {
                    ui.painter().rect_stroke(r.expand(2.0), 8, Stroke::new(2.0, pal.accent), StrokeKind::Outside);
                } else if resp.hovered() {
                    ui.painter().rect_stroke(r.expand(1.0), 7, Stroke::new(1.0, pal.text2), StrokeKind::Outside);
                }
                if resp.on_hover_text(&bg.name).clicked() {
                    select = Some(i);
                }
            }
            // Add tile
            let (r, resp) = ui.allocate_exact_size(vec2(150.0, 96.0), Sense::click());
            ui.painter().rect_filled(r, 6, if resp.hovered() { pal.card_hover } else { pal.card });
            ui.painter().rect_stroke(r, 6, Stroke::new(1.0, pal.stroke), StrokeKind::Inside);
            icons::paint(ui.painter(), Rect::from_center_size(r.center() - vec2(0.0, 10.0), vec2(20.0, 20.0)), Icon::Plus, pal.text);
            ui.painter().text(r.center() + vec2(0.0, 16.0), Align2::CENTER_CENTER, if self.file_rx.is_some() { "Choosing…" } else { "Add image" }, regular(12.5), pal.text);
            if resp.clicked() && self.file_rx.is_none() {
                let (tx, rx) = channel();
                self.file_rx = Some(rx);
                std::thread::spawn(move || {
                    let picked = rfd::FileDialog::new()
                        .set_title("Choose a background image")
                        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp", "gif"])
                        .pick_file();
                    let _ = tx.send(picked);
                });
            }
        });
        if let Some(i) = select {
            s.active_background = i;
        }
        if s.backgrounds.is_empty() {
            ui.add_space(6.0);
            self.info_card(ui, Icon::Image, "Add an image to use it as the popup background. Each image keeps its own blur, dim and saturation.");
        }
    }

    fn add_background(&mut self, src: &std::path::Path) {
        let name = src.file_stem().and_then(|s| s.to_str()).unwrap_or("background").to_string();
        let ext = src.extension().and_then(|s| s.to_str()).unwrap_or("png");
        let dest = paths::backgrounds_dir().join(format!("{}-{}.{}", name, &util::new_id()[..10], ext));
        match std::fs::copy(src, &dest) {
            Ok(_) => {
                self.s.backgrounds.push(CustomBackground {
                    name,
                    path: dest.to_string_lossy().into_owned(),
                    ..Default::default()
                });
                self.s.active_background = self.s.backgrounds.len() - 1;
                self.s.background = BackgroundMode::Image;
            }
            Err(e) => self.status = Some((format!("Couldn't add image: {e}"), Instant::now())),
        }
    }

    /// A small mock of the popup with the chosen background.
    fn preview_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let size = vec2(230.0, 290.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let (pw, ph) = ((size.x * ppp) as u32, (size.y * ppp) as u32);

        // Sample "desktop" behind the preview.
        if self.sample_wall.is_none() {
            self.sample_wall = Some(sample_wallpaper(pw, ph));
        }
        let key = match self.s.background {
            BackgroundMode::Image => self
                .s
                .active_bg()
                .map(|b| format!("img|{}|{}|{}", b.path, b.blur, b.saturation))
                .unwrap_or_default(),
            BackgroundMode::GlobalBlur => format!(
                "blur|{}|{:?}",
                if self.s.blur_engine == BlurEngine::Snapshot { self.s.global_blur_strength } else { 16.0 },
                self.s.blur_engine
            ),
            BackgroundMode::Solid => "solid".into(),
        };
        if self.preview.as_ref().map(|(k, _)| k != &key).unwrap_or(true) {
            let img = match self.s.background {
                BackgroundMode::Image => self
                    .s
                    .active_bg()
                    .and_then(|b| imaging::prepare_backdrop(std::path::Path::new(&b.path), pw, ph, b.blur * ppp, b.saturation)),
                BackgroundMode::GlobalBlur => {
                    let strength = if self.s.blur_engine == BlurEngine::Snapshot { self.s.global_blur_strength } else { 16.0 };
                    let wall = self.sample_wall.clone().unwrap();
                    Some(imaging::prepare_backdrop_img(image::DynamicImage::ImageRgba8(wall), pw, ph, strength * ppp, 1.0))
                }
                BackgroundMode::Solid => self.sample_wall.clone(),
            };
            if let Some(img) = img {
                self.preview = Some((key, crate::ui::texture_from_rgba(&ctx, "preview", &img)));
            }
        }
        let r = CornerRadius::same(self.s.corner_radius.round() as u8);
        if let Some((_, tex)) = &self.preview {
            egui::Image::new((tex.id(), size)).corner_radius(r).paint_at(ui, rect);
        }
        let tint = |a: f32| {
            if pal.dark {
                Color32::from_rgba_unmultiplied(28, 28, 28, (a * 255.0) as u8)
            } else {
                Color32::from_rgba_unmultiplied(245, 245, 245, (a * 255.0) as u8)
            }
        };
        let overlay = match self.s.background {
            BackgroundMode::Image => tint(self.s.active_bg().map(|b| b.dim).unwrap_or(0.3)),
            BackgroundMode::GlobalBlur => tint(self.s.global_blur_tint),
            BackgroundMode::Solid => pal.panel,
        };
        let p = ui.painter();
        p.rect_filled(rect, r, overlay);
        p.rect_stroke(rect, r, Stroke::new(1.0, pal.stroke), StrokeKind::Inside);
        // Mock content
        for (i, icon) in [Icon::Clipboard, Icon::Lock, Icon::Smiley].iter().enumerate() {
            let c = Rect::from_center_size(pos2(rect.left() + 22.0 + i as f32 * 30.0, rect.top() + 20.0), vec2(14.0, 14.0));
            icons::paint(p, c, *icon, if i == 0 { pal.text } else { pal.text2 });
        }
        p.rect_filled(Rect::from_center_size(pos2(rect.left() + 22.0, rect.top() + 33.0), vec2(12.0, 2.5)), 1, pal.accent);
        p.text(pos2(rect.left() + 12.0, rect.top() + 54.0), Align2::LEFT_CENTER, "Clipboard", medium(12.0), pal.text);
        let lines = ["git commit -m \"feat\"", "Why do Java programmers…", "https://example.org"];
        for (i, l) in lines.iter().enumerate() {
            let card = Rect::from_min_size(pos2(rect.left() + 10.0, rect.top() + 70.0 + i as f32 * 54.0), vec2(size.x - 20.0, 46.0));
            p.rect_filled(card, 5, pal.card);
            p.rect_filled(Rect::from_min_size(card.min + vec2(8.0, 9.0), vec2(18.0, 18.0)), 4, pal.subtle_hover);
            p.text(card.min + vec2(34.0, 16.0), Align2::LEFT_CENTER, *l, regular(11.0), pal.text);
            p.text(card.min + vec2(34.0, 32.0), Align2::LEFT_CENTER, "just now", regular(9.5), pal.text3);
        }
    }

    fn page_clipboard(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Clipboard");
        let mut s = self.s.clone();

        self.group(ui, "History");
        let mut unlimited = s.max_items == 0;
        self.row(ui, Some(Icon::Clipboard), "Unlimited history", "Keep every item until you remove it", |ui| {
            toggle(ui, &pal, &mut unlimited);
        });
        if unlimited {
            s.max_items = 0;
        } else {
            if s.max_items == 0 {
                s.max_items = 200;
            }
            self.row(ui, None, "Keep the newest", "Older items are removed automatically", |ui| {
                ui.add(egui::DragValue::new(&mut s.max_items).range(5..=100_000).speed(5.0).suffix(" items"));
            });
        }
        self.row(ui, Some(Icon::Image), "Save images", "Store copied images and GIFs in the history", |ui| {
            toggle(ui, &pal, &mut s.save_images);
        });
        if s.save_images {
            self.row(ui, None, "Largest image to keep", "Bigger images are skipped", |ui| {
                slider(ui, &mut s.max_image_mb, 1.0..=200.0, " MB");
            });
        }
        self.row(ui, Some(Icon::Text), "Ignore blank text", "Don't record copies that are only spaces or line breaks", |ui| {
            toggle(ui, &pal, &mut s.ignore_whitespace);
        });

        self.group(ui, "When you pick an item");
        self.row(ui, Some(Icon::Copy), "Paste it right away", "Like Win+V: copies the item and presses Ctrl+V in the window you were using", |ui| {
            toggle(ui, &pal, &mut s.paste_on_select);
        });
        self.row(ui, Some(Icon::Keyboard), "Terminals (use Ctrl+Shift+V)", "Window classes that paste with Ctrl+Shift+V, separated by spaces", |ui| {
            ui.add(egui::TextEdit::singleline(&mut s.terminal_classes).desired_width(260.0).margin(vec2(8.0, 6.0)));
        });
        self.row(ui, None, "Close the popup after picking", "", |ui| {
            toggle(ui, &pal, &mut s.close_on_select);
        });
        self.row(ui, None, "Close when clicking elsewhere", "The popup closes when it loses focus", |ui| {
            toggle(ui, &pal, &mut s.close_on_focus_loss);
        });
        self.s = s;

        self.group(ui, "Clear");
        let n = History::load().entries.len();
        let confirm = self.confirm_clear.map(|t| t.elapsed() < Duration::from_secs(4)).unwrap_or(false);
        let mut clicked = false;
        self.row(ui, Some(Icon::Trash), "Clear clipboard history", &format!("{n} items. Secrets are not affected."), |ui| {
            clicked = danger_button(ui, if confirm { "Click again to clear" } else { "Clear" }).clicked();
        });
        if clicked {
            if confirm {
                let removed = History::mutate(|h| std::mem::take(&mut h.entries));
                for e in removed {
                    e.delete_files(false);
                }
                self.confirm_clear = None;
                self.status = Some(("Clipboard history cleared".into(), Instant::now()));
            } else {
                self.confirm_clear = Some(Instant::now());
            }
        }
    }

    fn page_secret(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Secret vault");
        self.info_card(
            ui,
            Icon::Lock,
            "Every secret has its own password. The password is never stored: it derives a key with Argon2id (64 MiB, 3 passes) and the content is sealed with XChaCha20-Poly1305. Only the title is visible. The vault file is written atomically with a backup copy, so restarts and crashes can't damage it.",
        );
        let mut s = self.s.clone();
        self.group(ui, "When you unlock a secret");
        let mut clear = s.secret_clear_seconds > 0;
        self.row(ui, Some(Icon::Clock), "Clear the clipboard afterwards", "Removes the secret from the clipboard after a while", |ui| {
            toggle(ui, &pal, &mut clear);
        });
        if clear {
            if s.secret_clear_seconds == 0 {
                s.secret_clear_seconds = 30;
            }
            self.row(ui, None, "Clear after", "", |ui| {
                slider(ui, &mut s.secret_clear_seconds, 5..=600, " s");
            });
        } else {
            s.secret_clear_seconds = 0;
        }
        self.row(ui, Some(Icon::Copy), "Paste it right away", "Close the popup and paste into the window you were using", |ui| {
            toggle(ui, &pal, &mut s.secret_paste_on_unlock);
        });
        self.row(ui, Some(Icon::EyeOff), "Hide from other clipboard managers", "Marks the copy as a password (x-kde-passwordManagerHint) so cliphist and others skip it", |ui| {
            toggle(ui, &pal, &mut s.secret_hide_from_history);
        });
        self.s = s;

        self.group(ui, "Vault");
        let count = Vault::load().secrets.len();
        let path = paths::secrets_file();
        let mut export = false;
        self.row(ui, Some(Icon::Folder), &format!("{count} secrets"), &path.display().to_string(), |ui| {
            export = button(ui, &pal, if self.export_rx.is_some() { "Saving…" } else { "Back up vault…" }, false).clicked();
        });
        if export && self.export_rx.is_none() {
            let (tx, rx) = channel();
            self.export_rx = Some(rx);
            std::thread::spawn(move || {
                let dest = rfd::FileDialog::new()
                    .set_title("Save an encrypted copy of the vault")
                    .set_file_name("pouch-secrets-backup.json")
                    .save_file();
                let _ = tx.send(dest);
            });
        }
    }

    fn page_emoji(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Emoji");
        let mut s = self.s.clone();
        let ctx = ui.ctx().clone();
        let mut tone = s.emoji_skin_tone;
        let hands: Vec<&'static str> = (0..6)
            .map(|i| crate::ui::emoji::with_tone(emojis::get("✋").unwrap(), i))
            .collect();
        let emoji = &mut self.emoji;
        row_with(&pal, ui, Some(Icon::Smiley), "Default skin tone", "Used for people and hand emoji", |ui| {
            for i in (0..6).rev() {
                let (r, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                if tone == i {
                    ui.painter().rect_filled(r, 4, pal.card_hover);
                    ui.painter().rect_stroke(r, 4, Stroke::new(1.5, pal.accent), StrokeKind::Inside);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, 4, pal.subtle_hover);
                }
                let (tex, _) = emoji.get(&ctx, hands[i]);
                if let Some(t) = tex {
                    egui::Image::new((t.id(), vec2(24.0, 24.0))).paint_at(ui, Rect::from_center_size(r.center(), vec2(24.0, 24.0)));
                } else {
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, hands[i], regular(20.0), pal.text);
                }
                if resp.clicked() {
                    tone = i;
                }
            }
        });
        s.emoji_skin_tone = tone;
        self.row(ui, None, "Emoji size", "", |ui| {
            slider(ui, &mut s.emoji_size, 20.0..=48.0, " px");
        });
        self.row(ui, None, "Close after picking", "Picking an emoji copies it (and pastes it if \"Paste it right away\" is on)", |ui| {
            toggle(ui, &pal, &mut s.emoji_close_on_pick);
        });
        self.row(ui, Some(Icon::Clock), "Recently used", "How many emoji \"Most recently used\" keeps", |ui| {
            slider(ui, &mut s.emoji_recent_count, 8..=64, "");
        });
        let mut clear = false;
        self.row(ui, None, "Clear recently used", "", |ui| {
            clear = button(ui, &pal, "Clear", false).clicked();
        });
        if clear {
            let _ = std::fs::remove_file(paths::emoji_recent_file());
            self.status = Some(("Recently used emoji cleared".into(), Instant::now()));
        }
        if !self.emoji.available() {
            self.info_card(ui, Icon::Info, "Noto Color Emoji wasn't found, so emoji are drawn in monochrome. Install noto-fonts-emoji for color.");
        }
        self.s = s;
    }

    fn page_shortcuts(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Shortcuts");
        let mut s = self.s.clone();

        self.group(ui, "Open Pouch");
        // Key caps preview
        Frame::NONE
            .fill(pal.card)
            .stroke(Stroke::new(1.0, pal.stroke))
            .corner_radius(6)
            .inner_margin(Margin::same(18))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let combo = s.hotkey_string();
                    for (i, part) in combo.split(" + ").enumerate() {
                        if i > 0 {
                            ui.label(egui::RichText::new("+").size(16.0).color(pal.text2));
                        }
                        keycap(ui, &pal, part);
                    }
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    for m in ["SUPER", "CTRL", "ALT", "SHIFT"] {
                        let mut on = s.hotkey_mods.iter().any(|x| x == m);
                        let label = match m {
                            "SUPER" => "Super (Win)",
                            "CTRL" => "Ctrl",
                            "ALT" => "Alt",
                            _ => "Shift",
                        };
                        let b = egui::Button::new(egui::RichText::new(label).color(if on { pal.on_accent } else { pal.text }))
                            .fill(if on { pal.accent } else { pal.field })
                            .stroke(Stroke::new(1.0, if on { Color32::TRANSPARENT } else { pal.stroke }))
                            .corner_radius(4)
                            .min_size(vec2(80.0, 30.0));
                        if ui.add(b).clicked() {
                            on = !on;
                            s.hotkey_mods.retain(|x| x != m);
                            if on {
                                s.hotkey_mods.push(m.to_string());
                                let order = ["SUPER", "CTRL", "ALT", "SHIFT"];
                                s.hotkey_mods.sort_by_key(|x| order.iter().position(|o| o == x));
                            }
                        }
                    }
                    ui.label(egui::RichText::new("+").color(pal.text2));
                    egui::ComboBox::from_id_salt("key")
                        .width(90.0)
                        .selected_text(s.hotkey_key.clone())
                        .height(320.0)
                        .show_ui(ui, |ui| {
                            for k in key_names() {
                                ui.selectable_value(&mut s.hotkey_key, k.clone(), k);
                            }
                        });
                });
            });
        ui.add_space(4.0);
        let (bind_title, bind_desc) = if cfg!(windows) {
            ("Listen for this shortcut", "Pouch catches it system-wide. With Win + V it replaces Windows' own clipboard history while Pouch runs.")
        } else {
            ("Register the shortcut with Hyprland", "Binds it at runtime through hyprctl. Your config files are not edited.")
        };
        self.row(ui, Some(Icon::Keyboard), bind_title, bind_desc, |ui| {
            toggle(ui, &pal, &mut s.bind_hotkey);
        });

        let combo = s.hotkey_string();
        if self.hyprland && self.conflicts.0 != combo {
            self.conflicts = (combo.clone(), hypr::conflicting_binds(&s.hotkey_mods, &s.hotkey_key));
        }
        if s.bind_hotkey && !cfg!(windows) {
            let desc = if self.conflicts.1.is_empty() {
                "Nothing else uses this shortcut right now.".to_string()
            } else {
                format!("Also bound to: {}", self.conflicts.1.join(", "))
            };
            self.row(ui, None, "Take over this shortcut", &desc, |ui| {
                toggle(ui, &pal, &mut s.take_over_hotkey);
            });
            if !self.conflicts.1.is_empty() && s.take_over_hotkey {
                self.info_card(ui, Icon::Info, &format!("While Pouch runs, {combo} opens Pouch instead. Your own bind comes back if you turn this off and reload Hyprland (or change the shortcut)."));
            }
        }
        if !self.hyprland && !cfg!(windows) {
            self.info_card(ui, Icon::Info, "Not on Hyprland: add a shortcut in your desktop's keyboard settings that runs the command below.");
        }
        let cmd = util::toggle_command();
        let mut copy = false;
        self.row(ui, None, "Command to open the popup", &cmd, |ui| {
            copy = button(ui, &pal, "Copy", false).clicked();
        });
        if copy {
            let _ = ipc::send(&Request::CopyRaw {
                mime: "text/plain;charset=utf-8".into(),
                data: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, cmd.as_bytes()),
                secret: false,
                add_to_history: false,
                paste: false,
            });
            self.status = Some(("Command copied".into(), Instant::now()));
        }
        self.s = s;

        self.group(ui, "Inside the popup");
        for (keys, what) in [
            ("Esc", "Close the popup (or the open dialog)"),
            ("↑ / ↓", "Move between items"),
            ("Enter", "Paste the selected item / unlock the selected secret"),
            ("Delete", "Remove the selected clipboard item"),
            ("Ctrl + 1 / 2 / 3", "Clipboard / Secret / Emoji"),
            ("Right-click", "Item options"),
        ] {
            self.row(ui, None, what, "", |ui| {
                for (i, k) in keys.split(" + ").collect::<Vec<_>>().iter().rev().enumerate() {
                    if i > 0 {
                        ui.label("+");
                    }
                    keycap(ui, &pal, k);
                }
            });
        }
    }

    fn page_startup(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Startup & data");
        self.group(ui, "Background service");
        let running = self.daemon_ok;
        let mut start = false;
        let mut restart = false;
        self.row(ui, Some(Icon::Rocket), if running { "Pouch is running" } else { "Pouch isn't running" }, "The service records the clipboard and opens the popup", |ui| {
            if running {
                restart = button(ui, &pal, "Restart", false).clicked();
            } else {
                start = button(ui, &pal, "Start", true).clicked();
            }
        });
        if start {
            crate::daemon::spawn_detached();
            self.status = Some(("Starting…".into(), Instant::now()));
        }
        if restart {
            let _ = ipc::send(&Request::Quit);
            std::thread::sleep(Duration::from_millis(250));
            crate::daemon::spawn_detached();
            self.status = Some(("Restarting…".into(), Instant::now()));
        }

        let auto = autostart_state();
        let mut want = auto == AutoStart::On;
        let desc = match auto {
            AutoStart::On if cfg!(windows) => "Starts when you sign in (Startup apps)".to_string(),
            AutoStart::Off if cfg!(windows) => "Adds Pouch to your Startup apps".to_string(),
            AutoStart::On => "Starts with Hyprland (~/.config/hypr/config/pouch.lua)".to_string(),
            AutoStart::Off => "Adds ~/.config/hypr/config/pouch.lua and a require line to hyprland.lua (a backup is kept)".to_string(),
            AutoStart::Unsupported(ref why) => why.clone(),
        };
        let supported = !matches!(auto, AutoStart::Unsupported(_));
        let start_title = if cfg!(windows) { "Start Pouch when you sign in" } else { "Start Pouch with Hyprland" };
        self.row(ui, None, start_title, &desc, |ui| {
            ui.add_enabled_ui(supported, |ui| {
                toggle(ui, &pal, &mut want);
            });
        });
        if supported && want != (auto == AutoStart::On) {
            let r = set_autostart(want);
            self.status = Some((
                match r {
                    Ok(()) if want => "Pouch will start automatically".into(),
                    Ok(()) => "Removed from startup".into(),
                    Err(e) => format!("Couldn't change startup: {e}"),
                },
                Instant::now(),
            ));
        }

        self.group(ui, "Where your data lives");
        let hist = History::load();
        let img_bytes: u64 = std::fs::read_dir(paths::images_dir())
            .map(|d| d.filter_map(|e| e.ok()?.metadata().ok()).map(|m| m.len()).sum())
            .unwrap_or(0);
        let dirs = [
            ("Clipboard history & secrets", paths::data_dir(), format!("{} items, {} of images", hist.entries.len(), util::human_bytes(img_bytes))),
            ("Settings & backgrounds", paths::config_dir(), "settings.json, backgrounds/".to_string()),
        ];
        for (title, dir, desc) in dirs {
            let mut open = false;
            self.row(ui, Some(Icon::Folder), title, &format!("{} — {desc}", dir.display()), |ui| {
                open = button(ui, &pal, "Open", false).clicked();
            });
            if open {
                util::open(&dir.to_string_lossy());
            }
        }
    }

    fn page_about(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        // Everything on this page is centered.
        let card = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
            Frame::NONE
                .fill(pal.card)
                .stroke(Stroke::new(1.0, pal.stroke))
                .corner_radius(6)
                .inner_margin(Margin::same(20))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| add(ui));
                });
        };
        let logo = self.logo.clone();
        let mut open_github = false;
        let mut open_kofi = false;
        ui.vertical_centered(|ui| {
            ui.add_space(8.0);
            ui.label(egui::RichText::new("About").font(medium(28.0)).color(pal.text));
            ui.add_space(14.0);

            card(ui, &mut |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                ui.painter().rect_filled(r, 12, with_alpha(pal.accent, 0.2));
                paint_logo(ui, &logo, r.shrink(12.0));
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Pouch Clipboard").font(medium(20.0)).color(pal.text));
                ui.label(egui::RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).size(13.0).color(pal.text2));
            });
            ui.add_space(4.0);

            card(ui, &mut |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::Code, pal.text);
                ui.label(egui::RichText::new("My GitHub").size(14.0).color(pal.text));
                if link(ui, &pal, "BDF-PRINCE").clicked() {
                    open_github = true;
                }
            });
            ui.add_space(4.0);

            card(ui, &mut |ui| {
                ui.label(egui::RichText::new("Support this project").font(medium(14.0)).color(pal.text));
                ui.add_space(2.0);
                ui.label(egui::RichText::new("Enjoying Pouch? A coffee keeps it going.").size(13.0).color(pal.text2));
                ui.add_space(8.0);
                if kofi_button(ui).clicked() {
                    open_kofi = true;
                }
            });
        });
        if open_github {
            open_url(GITHUB_URL);
        }
        if open_kofi {
            open_url(KOFI_URL);
        }
    }
}

const GITHUB_URL: &str = "https://github.com/BDF-PRINCE";
const KOFI_URL: &str = "https://ko-fi.com/bdf_prince";
const KOFI_RED: Color32 = Color32::from_rgb(255, 94, 91);

fn open_url(url: &str) {
    util::open(url);
}

/// Accent-colored text link with a hover underline.
fn link(ui: &mut Ui, pal: &Palette, text: &str) -> egui::Response {
    let g = ui.painter().layout_no_wrap(text.to_string(), medium(14.0), pal.accent);
    let (r, resp) = ui.allocate_exact_size(g.size() + vec2(4.0, 4.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(GITHUB_URL);
    let color = if resp.hovered() { crate::ui::with_alpha(pal.accent, 0.8) } else { pal.accent };
    let pos = r.min + vec2(2.0, 2.0);
    let w = g.size().x;
    let h = g.size().y;
    ui.painter().galley(pos, g, color);
    if resp.hovered() {
        ui.painter().line_segment([pos2(pos.x, pos.y + h), pos2(pos.x + w, pos.y + h)], Stroke::new(1.0, color));
    }
    resp
}

/// Ko-fi style "Buy me a coffee" button.
fn kofi_button(ui: &mut Ui) -> egui::Response {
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
    icons::paint(p, Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), vec2(20.0, 20.0)), Icon::Coffee, Color32::WHITE);
    p.galley(pos2(r.left() + 42.0, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
    resp
}

fn logo_texture(ctx: &egui::Context, accent: Color32) -> Option<TextureHandle> {
    let img = crate::brand::glyph(128, [accent.r(), accent.g(), accent.b()], 0.0)?;
    Some(crate::ui::texture_from_rgba(ctx, "pouch-logo", &img))
}

fn paint_logo(ui: &Ui, logo: &Option<TextureHandle>, rect: Rect) {
    if let Some(t) = logo {
        egui::Image::new((t.id(), rect.size())).paint_at(ui, rect);
    }
}

pub fn window_icon() -> egui::IconData {
    let img = crate::brand::app_icon(64).unwrap_or_else(|| image::RgbaImage::new(1, 1));
    egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}

fn keycap(ui: &mut Ui, pal: &Palette, label: &str) {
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

fn key_names() -> Vec<String> {
    let mut keys: Vec<String> = ('A'..='Z').map(|c| c.to_string()).collect();
    keys.extend(('0'..='9').map(|c| c.to_string()));
    keys.extend((1..=12).map(|n| format!("F{n}")));
    keys.extend(
        ["SPACE", "INSERT", "grave", "period", "comma", "semicolon", "slash", "backslash", "TAB", "HOME", "END"]
            .iter()
            .map(|s| s.to_string()),
    );
    keys
}

fn position_label(p: PopupPosition) -> &'static str {
    match p {
        PopupPosition::Cursor => "Centered on the pointer",
        PopupPosition::Center => "Center of the screen",
        PopupPosition::BottomRight => "Bottom right",
        PopupPosition::BottomCenter => "Bottom center",
        PopupPosition::TopRight => "Top right",
    }
}

fn tab_label(t: Tab) -> &'static str {
    match t {
        Tab::Clipboard => "Clipboard",
        Tab::Secret => "Secret",
        Tab::Emoji => "Emoji",
    }
}

/// Colorful blobs used as a stand-in desktop in the preview.
fn sample_wallpaper(w: u32, h: u32) -> image::RgbaImage {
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

// ---------------------------------------------------------------------------
// Hyprland autostart (only touched when the user flips the switch)

#[derive(PartialEq)]
enum AutoStart {
    On,
    Off,
    #[cfg_attr(windows, allow(dead_code))]
    Unsupported(String),
}

#[cfg(unix)]
fn hypr_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_default().join("hypr")
}

#[cfg(windows)]
fn autostart_state() -> AutoStart {
    if crate::win::autostart_enabled() {
        AutoStart::On
    } else {
        AutoStart::Off
    }
}

#[cfg(windows)]
fn set_autostart(on: bool) -> Result<(), String> {
    crate::win::set_autostart(on, &util::persistent_exe_path())
}

#[cfg(unix)]
fn autostart_state() -> AutoStart {
    let main = hypr_dir().join("hyprland.lua");
    let Ok(text) = std::fs::read_to_string(&main) else {
        return AutoStart::Unsupported(
            "Only Hyprland Lua configs are supported. Add `exec-once = pouch daemon` to your config instead.".into(),
        );
    };
    let file = hypr_dir().join("config").join("pouch.lua");
    if file.exists() && text.contains("require(\"config/pouch\")") {
        AutoStart::On
    } else {
        AutoStart::Off
    }
}

#[cfg(unix)]
fn set_autostart(on: bool) -> Result<(), String> {
    let main = hypr_dir().join("hyprland.lua");
    let text = std::fs::read_to_string(&main).map_err(|e| e.to_string())?;
    let file = hypr_dir().join("config").join("pouch.lua");
    let line = "require(\"config/pouch\")";
    if on {
        std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&file, hypr::autostart_snippet(&util::persistent_exe_path())).map_err(|e| e.to_string())?;
        if !text.contains(line) {
            std::fs::write(main.with_extension("lua.pouch-backup"), &text).map_err(|e| e.to_string())?;
            let mut new = text.clone();
            if !new.ends_with('\n') {
                new.push('\n');
            }
            new.push_str(line);
            new.push('\n');
            std::fs::write(&main, new).map_err(|e| e.to_string())?;
        }
    } else {
        let new: String = text
            .lines()
            .filter(|l| l.trim() != line)
            .map(|l| format!("{l}\n"))
            .collect();
        std::fs::write(&main, new).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&file);
    }
    Ok(())
}
