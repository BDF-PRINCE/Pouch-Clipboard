//! The bigger Settings window, laid out like Windows 11 Settings.

mod appearance;
mod content;
mod system;
mod widgets;

use system::{autostart_state, AutoStart};
use widgets::*;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, Frame, Margin, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, Ui,
};

use crate::config::{BackgroundMode, BlurEngine, CustomBackground, PopupPosition, Settings, Tab, Theme};
use crate::ipc::{self, Request};
use crate::store::{self, FileStamp, History, Vault};
use crate::ui::emoji::EmojiRenderer;
use crate::ui::icons::{self, Icon};
use crate::ui::motion::{self, mix};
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
            .with_icon(crate::ui::window_icon())
            .with_decorations(false)
            .with_transparent(true),
        renderer: eframe::Renderer::Glow,
        centered: cfg!(windows),
        ..Default::default()
    };
    let r = eframe::run_native("pouch-settings", options, Box::new(|cc| Ok(Box::new(SettingsApp::new(cc)))));
    let _ = std::fs::remove_file(paths::settings_pid_file());
    r
}

struct SettingsApp {
    s: Settings,
    saved: Settings,
    page: Page,
    pal: Palette,
    /// A theme / accent change morphs from `pal_from` to `pal_to`.
    pal_from: Palette,
    pal_to: Palette,
    pal_since: Option<Instant>,
    /// When the current page was opened (it slides in).
    page_at: Instant,
    dirty_since: Option<Instant>,
    status: Option<(String, Instant)>,
    bg_thumbs: HashMap<String, Option<TextureHandle>>,
    preview: Option<(String, TextureHandle)>,
    sample_wall: Option<image::RgbaImage>,
    file_rx: Option<Receiver<Option<PathBuf>>>,
    export_rx: Option<Receiver<Option<PathBuf>>>,
    conflicts: (String, Vec<String>),
    daemon_ok: bool,
    /// Numbers shown on the pages, refreshed by a background thread.
    stats: Stats,
    poll_rx: Receiver<Poll>,
    settings_stamp: Option<FileStamp>,
    confirm_clear: Option<Instant>,
    emoji: EmojiRenderer,
    hyprland: bool,
    /// The Pouch icon (assets/pouch-icon.svg) in the accent color.
    logo: Option<TextureHandle>,
}

/// Facts about the data on disk, read every couple of seconds.
#[derive(Clone, PartialEq)]
struct Stats {
    history_items: usize,
    image_bytes: u64,
    secrets: usize,
    autostart: AutoStart,
}

impl Stats {
    fn read() -> Self {
        let image_bytes = std::fs::read_dir(paths::images_dir())
            .map(|d| d.filter_map(|e| e.ok()?.metadata().ok()).map(|m| m.len()).sum())
            .unwrap_or(0);
        Self {
            history_items: History::load().entries.len(),
            image_bytes,
            secrets: Vault::load().secrets.len(),
            autostart: autostart_state(),
        }
    }
}

/// What the background poller saw: service state, data stats and the
/// settings file's stamp (so outside edits get picked up).
#[derive(Clone, PartialEq)]
struct Poll {
    daemon_ok: bool,
    stats: Stats,
    settings_stamp: Option<FileStamp>,
}

/// Check the service, read history / vault stats and stat the settings file
/// every two seconds on a thread, waking the UI only when something changed.
/// (They used to run on the UI thread, parsing the whole history each time.)
fn spawn_poller(ctx: egui::Context) -> Receiver<Poll> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut last: Option<Poll> = None;
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let now = Poll {
                daemon_ok: ipc::daemon_running(),
                stats: Stats::read(),
                settings_stamp: store::file_stamp(&paths::settings_file()),
            };
            if last.as_ref() != Some(&now) {
                if tx.send(now.clone()).is_err() {
                    break;
                }
                last = Some(now);
                ctx.request_repaint();
            }
        }
    });
    rx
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
            pal_from: pal,
            pal_to: pal,
            pal_since: None,
            page_at: Instant::now(),
            dirty_since: None,
            status: None,
            bg_thumbs: HashMap::new(),
            preview: None,
            sample_wall: None,
            file_rx: None,
            export_rx: None,
            conflicts: (String::new(), Vec::new()),
            daemon_ok: ipc::daemon_running(),
            stats: Stats::read(),
            poll_rx: spawn_poller(cc.egui_ctx.clone()),
            settings_stamp: store::file_stamp(&paths::settings_file()),
            confirm_clear: None,
            emoji: EmojiRenderer::new(&cc.egui_ctx),
            hyprland: hypr::available(),
            logo: logo_texture(&cc.egui_ctx, s_accent),
        }
    }

    /// Save what changed since the last save, on top of whatever the popup
    /// wrote meanwhile, and tell the daemon to reapply.
    fn save_now(&mut self) {
        self.s.sanitize();
        match Settings::save_changes(&self.saved, &self.s) {
            Ok(merged) => {
                self.s = merged.clone();
                self.saved = merged;
                let _ = ipc::send(&Request::Reload);
                self.status = Some(("Saved".into(), Instant::now()));
            }
            Err(e) => {
                // Keep the edits; the next change retries.
                self.saved = self.s.clone();
                self.status = Some((format!("Couldn't save: {e}"), Instant::now()));
            }
        }
        self.settings_stamp = store::file_stamp(&paths::settings_file());
        self.dirty_since = None;
    }

    fn refresh_stats(&mut self) {
        self.stats = Stats::read();
    }

    fn open_page(&mut self, page: Page) {
        if page != self.page {
            self.page = page;
            self.page_at = Instant::now();
        }
    }

    /// Pick up changes another process saved (the popup's skin tone), unless
    /// there are unsaved edits here; those get merged when they're saved.
    fn reload_if_changed_on_disk(&mut self, stamp: Option<FileStamp>) {
        if stamp == self.settings_stamp || self.dirty_since.is_some() {
            return;
        }
        self.settings_stamp = stamp;
        let disk = Settings::load();
        if disk != self.saved {
            self.s = disk.clone();
            self.saved = disk;
        }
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
                || self.s.font_scale != self.saved.font_scale
                || self.s.animations != self.saved.animations;
            if style_changed {
                let target = Palette::from_settings(&self.s);
                self.logo = logo_texture(ctx, target.accent);
                // Morph from whatever is on screen now to the new colors.
                self.pal_from = self.pal;
                self.pal_to = target;
                self.pal_since = Some(Instant::now());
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
        if let Some(at) = self.pal_since {
            let t = motion::ease_in_out_cubic(motion::since(ctx, at, 0.0, 0.4));
            self.pal = Palette::lerp(&self.pal_from, &self.pal_to, t);
            crate::ui::apply_style(ctx, &self.pal, &self.s);
            if t >= 1.0 {
                self.pal_since = None;
            }
        }
        while let Ok(poll) = self.poll_rx.try_recv() {
            self.daemon_ok = poll.daemon_ok;
            self.stats = poll.stats;
            self.reload_if_changed_on_disk(poll.settings_stamp);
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
        // Ambient accent light from the top-left, behind the logo and nav.
        motion::glow(
            ui.painter(),
            full,
            self.s.corner_radius,
            pos2(full.left() + 150.0, full.top() - 60.0),
            vec2(560.0, 300.0),
            with_alpha(pal.accent, if pal.dark { 0.13 } else { 0.08 }),
        );
        ui.painter().rect_stroke(full.shrink(0.5), radius, Stroke::new(1.0, pal.stroke), StrokeKind::Inside);

        // Title bar (drag to move)
        let title = Rect::from_min_size(full.min, vec2(full.width(), 46.0));
        let drag = ui.interact(title, ui.scope_id().with("title-drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        paint_logo(
            ui,
            &self.logo,
            Rect::from_center_size(pos2(title.left() + 26.0, title.center().y), vec2(18.0, 18.0)),
        );
        ui.painter().text(
            pos2(title.left() + 46.0, title.center().y),
            Align2::LEFT_CENTER,
            "Pouch Settings",
            regular(12.5),
            pal.text,
        );
        let close_rect = Rect::from_min_size(pos2(title.right() - 50.0, title.top() + 6.0), vec2(44.0, 34.0));
        let close = ui.interact(close_rect, ui.scope_id().with("close"), Sense::click());
        let ch = motion::hover(ui.ctx(), close.id.with("hover"), close.hovered());
        if ch > 0.0 {
            ui.painter().rect_filled(close_rect, 4, Color32::from_rgb(196, 43, 28).gamma_multiply(ch));
        }
        icons::paint(
            ui.painter(),
            Rect::from_center_size(close_rect.center(), vec2(14.0, 14.0)),
            Icon::Close,
            mix(pal.text, Color32::WHITE, ch),
        );
        if close.clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }

        // Navigation
        let nav =
            Rect::from_min_max(pos2(full.left(), title.bottom()), pos2(full.left() + 270.0, full.bottom()));
        let mut nav_ui = ui.new_child(egui::UiBuilder::new().max_rect(nav.shrink2(vec2(12.0, 8.0))));
        self.nav(&mut nav_ui);

        // Page
        let content = Rect::from_min_max(pos2(nav.right(), title.bottom()), full.max);
        let mut page_ui = ui.new_child(egui::UiBuilder::new().max_rect(content));
        // A new page rises into place as it fades in.
        let enter = motion::ease_out_quint(motion::since(ui.ctx(), self.page_at, 0.0, motion::SLOW));
        page_ui.multiply_opacity(enter);
        let rise = egui::emath::TSTransform::from_translation(vec2(0.0, (1.0 - enter) * 18.0));
        page_ui.with_visual_transform(rise, |page_ui| {
            egui::ScrollArea::vertical().id_salt(("page", self.page as u8)).auto_shrink([false, false]).show(
                page_ui,
                |ui| {
                    Frame::NONE.inner_margin(Margin { left: 16, right: 36, top: 4, bottom: 36 }).show(
                        ui,
                        |ui| {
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
                        },
                    );
                },
            )
        });

        // Status toast: glides in from the right, fades out.
        if let Some((msg, at)) = &self.status {
            let t = at.elapsed().as_secs_f32();
            if t < 2.6 {
                let slide = motion::spring((t / 0.5).min(1.0));
                let a = (t / 0.12).min(1.0) * if t > 2.1 { (2.6 - t) / 0.5 } else { 1.0 };
                let p = ui.painter();
                let g = p.layout_no_wrap(msg.clone(), regular(12.5), pal.text);
                let size = g.size() + vec2(36.0, 16.0);
                let x = full.right() - size.x - 16.0 + (1.0 - slide) * (size.x * 0.6 + 24.0);
                let r = Rect::from_min_size(pos2(x, full.bottom() - 48.0), size);
                p.rect_filled(r, 8, pal.menu.gamma_multiply(a));
                motion::glow(
                    p,
                    r,
                    8.0,
                    pos2(r.left() + 14.0, r.center().y),
                    vec2(70.0, 36.0),
                    with_alpha(pal.accent, 0.2 * a),
                );
                p.rect_stroke(r, 8, Stroke::new(1.0, pal.stroke.gamma_multiply(a)), StrokeKind::Inside);
                icons::paint(
                    p,
                    Rect::from_center_size(pos2(r.left() + 15.0, r.center().y), vec2(12.0, 12.0)),
                    Icon::Check,
                    pal.accent.gamma_multiply(a),
                );
                p.galley(
                    pos2(r.left() + 27.0, r.center().y - g.size().y / 2.0),
                    g,
                    pal.text.gamma_multiply(a),
                );
                ui.ctx().request_repaint();
            } else {
                self.status = None;
            }
        }
    }
}
