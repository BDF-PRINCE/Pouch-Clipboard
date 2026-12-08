//! The Win+V style popup: Clipboard, Secret and Emoji tabs.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant, SystemTime};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, Frame, Id, Key, Margin, Rect, Sense, Stroke,
    StrokeKind, TextFormat, TextureHandle, Ui, Vec2,
};
use zeroize::Zeroize;

use crate::config::{BackgroundMode, BlurEngine, Settings, Tab};
use crate::crypto::{self, CryptoError, Plain, PASSWORD_MAX, TITLE_MAX};
use crate::daemon::Geometry;
use crate::ipc::{self, Request};
use crate::store::{self, Entry, EntryKind, History, Secret, Vault};
use crate::ui::emoji::{self, EmojiRenderer};
use crate::ui::icons::{self, Icon};
use crate::ui::{medium, regular, with_alpha, Palette};
use crate::{hypr, imaging, paths, util};

const PAD: f32 = 12.0;

pub fn run() -> eframe::Result {
    let pid = std::process::id();
    let _ = util::atomic_write(&paths::popup_pid_file(), pid.to_string().as_bytes());

    let settings = Settings::load();
    let geo: Option<Geometry> = std::fs::read(paths::popup_geometry_file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let (w, h) = geo
        .map(|g| (g.w as f32, g.h as f32))
        .unwrap_or((settings.popup_width, settings.popup_height));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id(hypr::POPUP_CLASS)
            .with_title("Pouch Clipboard")
            .with_inner_size([w, h])
            .with_min_inner_size([w, h])
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top()
            .with_icon(crate::ui::settings::window_icon()),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    // Windows: start hidden, then place it in physical pixels and show it
    // (see `Popup::windows_setup`).
    #[cfg(windows)]
    let options = eframe::NativeOptions {
        viewport: options.viewport.with_visible(false).with_taskbar(false),
        ..options
    };
    let snapshot = geo.map(|g| g.snapshot).unwrap_or(false);
    let result = eframe::run_native(
        "pouch-popup",
        options,
        Box::new(move |cc| Ok(Box::new(Popup::new(cc, settings, snapshot, geo)))),
    );
    remove_pid();
    result
}

fn remove_pid() {
    if util::read_pid(&paths::popup_pid_file()) == Some(std::process::id() as i32) {
        let _ = std::fs::remove_file(paths::popup_pid_file());
    }
}

// ---------------------------------------------------------------------------

enum Thumb {
    Still(TextureHandle),
    Gif(Vec<(TextureHandle, Duration)>, Duration),
    Failed,
}

#[derive(Clone, Copy, PartialEq)]
enum UnlockMode {
    Copy,
    MoveToClipboard,
}

enum Dialog {
    Seal {
        entry_id: String,
        title: String,
        pw: String,
        pw2: String,
        show: bool,
        error: Option<String>,
        busy: bool,
        focused: bool,
    },
    Unlock {
        secret_id: String,
        title: String,
        mode: UnlockMode,
        pw: String,
        show: bool,
        error: Option<String>,
        busy: bool,
        shake: Option<Instant>,
        focused: bool,
    },
    ConfirmDelete {
        secret_id: String,
        title: String,
    },
}

enum Work {
    Sealed {
        entry: Entry,
        result: Result<Secret, String>,
    },
    Opened {
        secret: Secret,
        mode: UnlockMode,
        result: Result<Plain, CryptoError>,
    },
}

enum Action {
    CopyEntry(String),
    Remove(String),
    AskSeal(String),
    ClearAll,
    AskUnlock(String, UnlockMode),
    AskDelete(String),
    PickEmoji(String),
    OpenSettings,
    Close,
}

struct Popup {
    settings: Settings,
    pal: Palette,
    tab: Tab,

    history: History,
    history_mtime: Option<SystemTime>,
    vault: Vault,
    vault_mtime: Option<SystemTime>,
    last_poll: Instant,

    thumbs: HashMap<String, Thumb>,
    gif_rx: Receiver<(String, Option<imaging::GifFrames>)>,
    gif_tx: std::sync::mpsc::Sender<(String, Option<imaging::GifFrames>)>,
    gif_pending: std::collections::HashSet<String>,
    started: Instant,

    emoji: EmojiRenderer,
    emoji_query: String,
    emoji_recent: Vec<String>,
    emoji_scroll_to: Option<usize>,
    emoji_active_cat: usize,
    skin_picker: bool,

    backdrop: Option<TextureHandle>,
    backdrop_ready: bool,
    snapshot: bool,
    #[cfg_attr(not(windows), allow(dead_code))]
    geo: Option<Geometry>,
    /// Frames since the window was shown (Windows placement / focus).
    #[cfg_attr(not(windows), allow(dead_code))]
    shown_frames: u32,

    dialog: Option<Dialog>,
    work_rx: Option<Receiver<Work>>,
    toast: Option<(String, Instant, bool)>,
    selected: Option<usize>,
    had_focus: bool,
    heights: HashMap<String, f32>,
    actions: Vec<Action>,
}

impl Popup {
    fn new(
        cc: &eframe::CreationContext<'_>,
        settings: Settings,
        snapshot: bool,
        geo: Option<Geometry>,
    ) -> Self {
        let ctx = &cc.egui_ctx;
        crate::ui::install_fonts(ctx);
        let pal = Palette::from_settings(&settings);
        crate::ui::apply_style(ctx, &pal, &settings);
        let tab = if settings.remember_tab { settings.last_tab } else { settings.start_tab };
        let (gif_tx, gif_rx) = channel();
        Self {
            pal,
            tab,
            history: History::load(),
            history_mtime: store::history_mtime(),
            vault: Vault::load(),
            vault_mtime: store::secrets_mtime(),
            last_poll: Instant::now(),
            thumbs: HashMap::new(),
            gif_rx,
            gif_tx,
            gif_pending: Default::default(),
            started: Instant::now(),
            emoji: EmojiRenderer::new(),
            emoji_query: String::new(),
            emoji_recent: store::load_recent_emoji(),
            emoji_scroll_to: None,
            emoji_active_cat: 0,
            skin_picker: false,
            backdrop: None,
            backdrop_ready: false,
            snapshot,
            geo,
            shown_frames: 0,
            dialog: None,
            work_rx: None,
            toast: None,
            selected: None,
            had_focus: false,
            heights: HashMap::new(),
            actions: Vec::new(),
            settings,
        }
    }

    fn close(&mut self) {
        if self.settings.remember_tab {
            let mut s = Settings::load();
            s.last_tab = self.tab;
            let _ = s.save();
        }
        remove_pid();
        std::process::exit(0);
    }

    fn toast(&mut self, msg: impl Into<String>, error: bool) {
        self.toast = Some((msg.into(), Instant::now(), error));
    }

    fn poll_files(&mut self) {
        if self.last_poll.elapsed() < Duration::from_millis(400) {
            return;
        }
        self.last_poll = Instant::now();
        let hm = store::history_mtime();
        if hm != self.history_mtime {
            self.history_mtime = hm;
            self.history = History::load();
            let ids: std::collections::HashSet<_> =
                self.history.entries.iter().map(|e| e.id.clone()).collect();
            self.thumbs.retain(|k, _| ids.contains(k));
            self.heights.retain(|k, _| ids.contains(k));
        }
        let vm = store::secrets_mtime();
        if vm != self.vault_mtime {
            self.vault_mtime = vm;
            self.vault = Vault::load();
        }
    }

    /// Build the blurred snapshot / custom image background once the real
    /// pixels-per-point is known.
    fn prepare_backdrop(&mut self, ctx: &egui::Context, size: Vec2) {
        if self.backdrop_ready {
            return;
        }
        self.backdrop_ready = true;
        let ppp = ctx.pixels_per_point();
        let (pw, ph) = ((size.x * ppp) as u32, (size.y * ppp) as u32);
        match self.settings.background {
            BackgroundMode::GlobalBlur
                if self.settings.blur_engine == BlurEngine::Snapshot && self.snapshot =>
            {
                if let Some(img) = imaging::prepare_backdrop(
                    &paths::snapshot_file(),
                    pw,
                    ph,
                    self.settings.global_blur_strength * ppp,
                    1.15,
                ) {
                    self.backdrop = Some(crate::ui::texture_from_rgba(ctx, "backdrop", &img));
                }
            }
            BackgroundMode::Image => {
                if let Some(bg) = self.settings.active_bg().cloned() {
                    if let Some(img) = background_image(&bg, pw, ph) {
                        self.backdrop = Some(crate::ui::texture_from_rgba(ctx, "backdrop", &img));
                    }
                }
            }
            _ => {}
        }
    }
}

/// Load (or compute and cache) a custom background prepared for this size.
pub fn background_image(
    bg: &crate::config::CustomBackground,
    pw: u32,
    ph: u32,
) -> Option<image::RgbaImage> {
    let mtime = std::fs::metadata(&bg.path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key = util::sha256_hex(
        format!("{}|{}|{}|{}|{}x{}", bg.path, mtime, bg.blur, bg.saturation, pw, ph).as_bytes(),
    );
    let cache = paths::background_cache_dir().join(format!("{}.png", &key[..24]));
    if let Ok(img) = image::open(&cache) {
        return Some(img.to_rgba8());
    }
    let img = imaging::prepare_backdrop(std::path::Path::new(&bg.path), pw, ph, bg.blur, bg.saturation)?;
    let _ = img.save(&cache);
    Some(img)
}

impl eframe::App for Popup {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        #[cfg(windows)]
        self.windows_setup(ctx, frame);
        let _ = &frame;
        self.poll_files();
        self.poll_work(ctx);
        while let Ok((id, frames)) = self.gif_rx.try_recv() {
            self.gif_pending.remove(&id);
            let thumb = match frames {
                Some(g) => {
                    let total: Duration = g.frames.iter().map(|f| f.1).sum();
                    let texs = g
                        .frames
                        .iter()
                        .enumerate()
                        .map(|(i, (img, d))| {
                            (crate::ui::texture_from_rgba(ctx, &format!("gif-{id}-{i}"), img), *d)
                        })
                        .collect();
                    Thumb::Gif(texs, total)
                }
                None => Thumb::Failed,
            };
            self.thumbs.insert(id, thumb);
        }

        // Close when the popup loses focus, like Win+V does.
        let focused = ctx.input(|i| i.viewport().focused);
        if focused == Some(true) {
            self.had_focus = true;
        }
        if self.settings.close_on_focus_loss
            && self.had_focus
            && focused == Some(false)
            && self.work_rx.is_none()
        {
            self.close();
        }
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.emoji.begin_frame();
        let full = ui.max_rect();
        self.prepare_backdrop(&ctx, full.size());
        self.paint_background(ui, full);
        self.keyboard(&ctx);

        let inner = full.shrink2(vec2(0.0, 0.0));
        let mut content = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::top_down(Align::Min)),
        );
        self.top_bar(&mut content);
        match self.tab {
            Tab::Clipboard => self.clipboard_tab(&mut content),
            Tab::Secret => self.secret_tab(&mut content),
            Tab::Emoji => self.emoji_tab(&mut content),
        }

        self.dialogs(&ctx);
        self.paint_toast(ui, full);

        let actions = std::mem::take(&mut self.actions);
        for a in actions {
            self.run_action(a);
        }
    }
}

#[cfg(windows)]
impl Popup {
    /// First frames on Windows: put the window under the cursor (physical
    /// pixels, so mixed-DPI monitors work), round its corners, turn on acrylic
    /// for live blur, show it and take keyboard focus.
    fn windows_setup(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.shown_frames > 12 {
            return;
        }
        self.shown_frames += 1;
        let Some(hwnd) = crate::win::window_handle(frame) else { return };
        if self.shown_frames == 1 {
            if let Some(geo) = &self.geo {
                crate::win::place_window(hwnd, geo);
            }
            let live = self.settings.background == BackgroundMode::GlobalBlur
                && !(self.settings.blur_engine == BlurEngine::Snapshot && self.snapshot);
            if !crate::win::style_popup(hwnd, self.pal.dark, live) {
                // No acrylic on this Windows version: use the solid panel.
                self.settings.background = BackgroundMode::Solid;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        } else {
            if self.shown_frames <= 3 {
                // Moving onto a monitor with another scale resizes the window;
                // put it back where it belongs.
                if let Some(geo) = &self.geo {
                    crate::win::place_window(hwnd, geo);
                }
            }
            if ctx.input(|i| i.viewport().focused) != Some(true) {
                crate::win::force_foreground(hwnd);
            }
        }
        ctx.request_repaint();
    }
}

// ---------------------------------------------------------------------------
// Background, top bar, keyboard

impl Popup {
    fn paint_background(&self, ui: &Ui, rect: Rect) {
        let p = ui.painter();
        let r = CornerRadius::same(self.settings.corner_radius.round() as u8);
        let pal = &self.pal;
        let tint_dark = |a: f32| {
            if pal.dark {
                Color32::from_rgba_unmultiplied(28, 28, 28, (a * 255.0) as u8)
            } else {
                Color32::from_rgba_unmultiplied(245, 245, 245, (a * 255.0) as u8)
            }
        };
        match (&self.backdrop, self.settings.background) {
            (Some(tex), BackgroundMode::Image) => {
                egui::Image::new((tex.id(), rect.size()))
                    .corner_radius(r)
                    .paint_at(ui, rect);
                let dim = self.settings.active_bg().map(|b| b.dim).unwrap_or(0.3);
                p.rect_filled(rect, r, tint_dark(dim));
            }
            (Some(tex), BackgroundMode::GlobalBlur) => {
                egui::Image::new((tex.id(), rect.size()))
                    .corner_radius(r)
                    .paint_at(ui, rect);
                p.rect_filled(rect, r, tint_dark(self.settings.global_blur_tint));
            }
            (None, BackgroundMode::GlobalBlur) => {
                // Live compositor blur shows through the translucent tint.
                p.rect_filled(rect, r, tint_dark(self.settings.global_blur_tint));
            }
            _ => {
                p.rect_filled(rect, r, pal.panel);
            }
        }
        p.rect_stroke(rect.shrink(0.5), r, Stroke::new(1.0, pal.stroke), StrokeKind::Inside);
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let bar = Rect::from_min_size(ui.min_rect().min, vec2(ui.available_width(), 46.0));
        let mut bar_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bar.shrink2(vec2(8.0, 6.0)))
                .layout(egui::Layout::left_to_right(Align::Center)),
        );
        let tabs = [
            (Tab::Clipboard, Icon::Clipboard, "Clipboard"),
            (Tab::Secret, Icon::Lock, "Secret"),
            (Tab::Emoji, Icon::Smiley, "Emoji"),
        ];
        for (tab, icon, label) in tabs {
            let (rect, resp) = bar_ui.allocate_exact_size(vec2(42.0, 34.0), Sense::click());
            let active = self.tab == tab;
            if resp.hovered() || active {
                bar_ui
                    .painter()
                    .rect_filled(rect, 4, if active { pal.card } else { pal.subtle_hover });
            }
            let ir = Rect::from_center_size(rect.center() - vec2(0.0, 1.0), vec2(18.0, 18.0));
            icons::paint(
                bar_ui.painter(),
                ir,
                icon,
                if active { pal.text } else { pal.text2 },
            );
            if active {
                let pill = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 1.5), vec2(16.0, 3.0));
                bar_ui.painter().rect_filled(pill, 2, pal.accent);
            }
            if resp.clicked() {
                self.tab = tab;
                self.selected = None;
            }
            resp.on_hover_text(label);
        }

        bar_ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let close = icons::icon_button(ui, Icon::Close, vec2(34.0, 34.0), pal.text, pal.subtle_hover);
            if close.on_hover_text("Close (Esc)").clicked() {
                self.actions.push(Action::Close);
            }
            let gear = icons::icon_button(ui, Icon::Gear, vec2(34.0, 34.0), pal.text, pal.subtle_hover);
            if gear.on_hover_text("Settings").clicked() {
                self.actions.push(Action::OpenSettings);
            }
        });
        ui.advance_cursor_after_rect(bar);
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        let (esc, up, down, enter, del, tabs) = ctx.input(|i| {
            let ctrl = i.modifiers.ctrl;
            let tabs = if ctrl && i.key_pressed(Key::Num1) {
                Some(Tab::Clipboard)
            } else if ctrl && i.key_pressed(Key::Num2) {
                Some(Tab::Secret)
            } else if ctrl && i.key_pressed(Key::Num3) {
                Some(Tab::Emoji)
            } else {
                None
            };
            (
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Delete),
                tabs,
            )
        });
        if esc {
            if self.skin_picker {
                self.skin_picker = false;
            } else if self.dialog.is_some() {
                if !self.dialog_busy() {
                    self.dialog = None;
                }
            } else {
                self.actions.push(Action::Close);
            }
            return;
        }
        if self.dialog.is_some() {
            return;
        }
        if let Some(t) = tabs {
            self.tab = t;
            self.selected = None;
        }
        let len = match self.tab {
            Tab::Clipboard => self.history.entries.len(),
            Tab::Secret => self.vault.secrets.len(),
            Tab::Emoji => 0,
        };
        if len == 0 {
            return;
        }
        if down {
            self.selected = Some(self.selected.map(|s| (s + 1).min(len - 1)).unwrap_or(0));
        }
        if up {
            self.selected = Some(self.selected.map(|s| s.saturating_sub(1)).unwrap_or(0));
        }
        if let Some(sel) = self.selected {
            if enter {
                match self.tab {
                    Tab::Clipboard => {
                        if let Some(e) = self.history.entries.get(sel) {
                            self.actions.push(Action::CopyEntry(e.id.clone()));
                        }
                    }
                    Tab::Secret => {
                        if let Some(s) = self.vault.secrets.get(sel) {
                            self.actions.push(Action::AskUnlock(s.id.clone(), UnlockMode::Copy));
                        }
                    }
                    Tab::Emoji => {}
                }
            }
            if del && self.tab == Tab::Clipboard {
                if let Some(e) = self.history.entries.get(sel) {
                    self.actions.push(Action::Remove(e.id.clone()));
                }
            }
        }
    }

    fn section_header(&self, ui: &mut Ui, title: &str, count: Option<usize>) -> Rect {
        let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 34.0));
        let p = ui.painter();
        let galley = p.layout_no_wrap(title.to_string(), medium(14.0 * self.settings.font_scale), self.pal.text);
        let tpos = pos2(rect.left() + PAD + 2.0, rect.center().y - galley.size().y / 2.0);
        let tw = galley.size().x;
        p.galley(tpos, galley, self.pal.text);
        if let Some(n) = count {
            let txt = p.layout_no_wrap(n.to_string(), regular(11.0), self.pal.text2);
            let bw = txt.size().x + 12.0;
            let badge = Rect::from_min_size(
                pos2(tpos.x + tw + 8.0, rect.center().y - 9.0),
                vec2(bw.max(20.0), 18.0),
            );
            p.rect_filled(badge, 9, self.pal.card_hover);
            p.galley(
                badge.center() - txt.size() / 2.0,
                txt,
                self.pal.text2,
            );
        }
        ui.advance_cursor_after_rect(rect);
        rect
    }

    fn text_link(&self, ui: &mut Ui, rect: Rect, label: &str) -> egui::Response {
        let p = ui.painter();
        let g = p.layout_no_wrap(label.to_string(), regular(13.0 * self.settings.font_scale), self.pal.text);
        let r = Rect::from_min_size(
            pos2(rect.right() - PAD - g.size().x - 16.0, rect.center().y - 14.0),
            vec2(g.size().x + 16.0, 28.0),
        );
        let resp = ui.interact(r, ui.scope_id().with(label), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(r, 4, self.pal.subtle_hover);
        }
        ui.painter().galley(r.center() - g.size() / 2.0, g, self.pal.text);
        resp
    }
}

// ---------------------------------------------------------------------------
// Clipboard tab

impl Popup {
    fn clipboard_tab(&mut self, ui: &mut Ui) {
        let header = self.section_header(ui, "Clipboard", Some(self.history.entries.len()));
        if !self.history.entries.is_empty() && self.text_link(ui, header, "Clear all").clicked() {
            self.actions.push(Action::ClearAll);
        }

        if self.history.entries.is_empty() {
            self.empty_state(
                ui,
                Icon::Clipboard,
                "You'll see your clipboard history here",
                "Copy some text or an image to get started.",
            );
            return;
        }

        let entries = self.history.entries.clone();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let frame = Frame::NONE.inner_margin(Margin {
                    left: PAD as i8,
                    right: PAD as i8,
                    top: 2,
                    bottom: PAD as i8,
                });
                frame.show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for (i, e) in entries.iter().enumerate() {
                        self.entry_card(ui, e, self.selected == Some(i));
                    }
                });
            });
    }

    fn entry_card(&mut self, ui: &mut Ui, e: &Entry, selected: bool) {
        let fs = self.settings.font_scale;
        let width = ui.available_width();
        let text_x = PAD + 28.0 + 12.0;
        let text_w = (width - text_x - PAD - 26.0).max(40.0);
        let ts_h = if self.settings.show_timestamps { 16.0 * fs } else { 0.0 };

        // Height: cached so long histories stay cheap to lay out.
        let height = if let Some(h) = self.heights.get(&e.id) {
            *h
        } else {
            let body_h = match &e.kind {
                EntryKind::Text { text } => {
                    let g = ui.painter().layout_job(self.preview_job(text, text_w));
                    g.size().y
                }
                EntryKind::Image { width, height, .. } => {
                    image_display_size(vec2(*width as f32, *height as f32), text_w).y
                }
            };
            let h = (body_h + if ts_h > 0.0 { ts_h + 4.0 } else { 0.0 }).max(28.0) + 22.0;
            self.heights.insert(e.id.clone(), h);
            h
        };

        let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let pal = self.pal;
        let fill = if resp.is_pointer_button_down_on() {
            pal.card_press
        } else if resp.hovered() || resp.context_menu_opened() {
            pal.card_hover
        } else {
            pal.card
        };
        let p = ui.painter().clone();
        p.rect_filled(rect, 6, fill);
        p.rect_stroke(rect, 6, Stroke::new(1.0, pal.stroke), StrokeKind::Inside);
        if selected {
            p.rect_stroke(rect.expand(1.0), 7, Stroke::new(2.0, pal.text), StrokeKind::Outside);
        }

        // Kind icon
        let icon_rect = Rect::from_min_size(rect.min + vec2(PAD, 11.0), vec2(28.0, 28.0));
        p.rect_filled(icon_rect, 6, pal.subtle_hover);
        let kind_icon = if e.is_image() { Icon::Image } else { Icon::Text };
        icons::paint(&p, icon_rect.shrink(6.0), kind_icon, pal.text2);

        let body_top = rect.top() + 11.0;
        let mut y = body_top;
        match &e.kind {
            EntryKind::Text { text } => {
                let g = p.layout_job(self.preview_job(text, text_w));
                let gh = g.size().y;
                p.galley(pos2(rect.left() + text_x, y), g, pal.text);
                y += gh;
            }
            EntryKind::Image { width, height, mime, .. } => {
                let size = image_display_size(vec2(*width as f32, *height as f32), text_w);
                let r = Rect::from_min_size(pos2(rect.left() + text_x, y), size);
                self.paint_thumb(ui, e, r, mime == "image/gif");
                y += size.y;
            }
        }
        if self.settings.show_timestamps {
            let g = p.layout_no_wrap(util::relative_time(e.created), regular(11.5 * fs), pal.text3);
            p.galley(pos2(rect.left() + text_x, y + 4.0), g, pal.text3);
        }

        // "…" button (Windows shows it on hover) opens the same menu.
        let more_rect = Rect::from_min_size(pos2(rect.right() - 32.0, rect.top() + 8.0), vec2(26.0, 26.0));
        let more = ui.interact(more_rect, ui.scope_id().with(("more", &e.id)), Sense::click());
        if resp.hovered() || more.hovered() || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&more)) {
            if more.hovered() {
                p.rect_filled(more_rect, 4, pal.subtle_hover);
            }
            icons::paint(&p, more_rect.shrink(6.0), Icon::More, pal.text2);
        }
        let id = e.id.clone();
        egui::Popup::menu(&more).show(|ui| self.entry_menu(ui, &id));
        resp.context_menu(|ui| self.entry_menu(ui, &id));

        if resp.clicked() {
            self.actions.push(Action::CopyEntry(e.id.clone()));
        }
    }

    fn entry_menu(&mut self, ui: &mut Ui, id: &str) {
        ui.set_min_width(190.0);
        if menu_item(ui, &self.pal, Icon::Copy, "Copy", false) {
            self.actions.push(Action::CopyEntry(id.to_string()));
            ui.close();
        }
        if menu_item(ui, &self.pal, Icon::MoveToSecret, "Move to secret", false) {
            self.actions.push(Action::AskSeal(id.to_string()));
            ui.close();
        }
        if menu_item(ui, &self.pal, Icon::Trash, "Remove", false) {
            self.actions.push(Action::Remove(id.to_string()));
            ui.close();
        }
    }

    fn preview_job(&self, text: &str, width: f32) -> LayoutJob {
        // Only the beginning of very long texts is laid out.
        let mut preview: String = text.chars().take(600).collect();
        preview = preview.replace('\t', "    ").replace('\r', "");
        let preview = preview.trim_matches('\n').to_string();
        let mut job = LayoutJob::single_section(
            preview,
            TextFormat {
                font_id: regular(14.0 * self.settings.font_scale),
                color: self.pal.text,
                ..Default::default()
            },
        );
        job.wrap = TextWrapping {
            max_width: width,
            max_rows: self.settings.preview_lines,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        job
    }

    fn paint_thumb(&mut self, ui: &Ui, e: &Entry, rect: Rect, is_gif: bool) {
        let p = ui.painter();
        if !self.thumbs.contains_key(&e.id) {
            if is_gif {
                if !self.gif_pending.contains(&e.id) {
                    self.gif_pending.insert(e.id.clone());
                    let tx = self.gif_tx.clone();
                    let id = e.id.clone();
                    let path = e.image_path();
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let frames = path.and_then(|p| imaging::decode_gif(&p));
                        let _ = tx.send((id, frames));
                        ctx.request_repaint();
                    });
                }
                // Show the still thumbnail while the frames decode.
            }
            if !is_gif || !self.thumbs.contains_key(&e.id) {
                if let Some(img) = e.thumb_path().and_then(|tp| image::open(tp).ok()) {
                    let tex = crate::ui::texture_from_rgba(ui.ctx(), &format!("thumb-{}", e.id), &img.to_rgba8());
                    if is_gif {
                        // Temporary still until frames arrive.
                        p.rect_filled(rect, 4, self.pal.subtle_hover);
                        egui::Image::new((tex.id(), rect.size())).corner_radius(4).paint_at(ui, rect);
                        self.thumbs.entry(e.id.clone()).or_insert(Thumb::Still(tex));
                        return;
                    }
                    self.thumbs.insert(e.id.clone(), Thumb::Still(tex));
                } else {
                    self.thumbs.insert(e.id.clone(), Thumb::Failed);
                }
            }
        }
        match self.thumbs.get(&e.id) {
            Some(Thumb::Still(tex)) => {
                egui::Image::new((tex.id(), rect.size())).corner_radius(4).paint_at(ui, rect);
            }
            Some(Thumb::Gif(frames, total)) => {
                let t = self.started.elapsed().as_millis() as u64 % total.as_millis().max(1) as u64;
                let mut acc = 0u64;
                let mut idx = 0;
                for (i, (_, d)) in frames.iter().enumerate() {
                    acc += d.as_millis() as u64;
                    if t < acc {
                        idx = i;
                        break;
                    }
                }
                let (tex, d) = &frames[idx];
                egui::Image::new((tex.id(), rect.size())).corner_radius(4).paint_at(ui, rect);
                ui.ctx().request_repaint_after(*d / 2);
            }
            _ => {
                p.rect_filled(rect, 4, self.pal.subtle_hover);
                icons::paint(p, Rect::from_center_size(rect.center(), vec2(22.0, 22.0)), Icon::Image, self.pal.text3);
            }
        }
        if is_gif {
            let g = p.layout_no_wrap("GIF".into(), medium(10.0), Color32::WHITE);
            let badge = Rect::from_min_size(
                rect.right_bottom() - vec2(g.size().x + 14.0, g.size().y + 10.0),
                g.size() + vec2(10.0, 4.0),
            );
            p.rect_filled(badge, 3, Color32::from_black_alpha(170));
            p.galley(badge.min + vec2(5.0, 2.0), g, Color32::WHITE);
        }
    }

    fn empty_state(&self, ui: &mut Ui, icon: Icon, title: &str, body: &str) {
        let avail = ui.available_rect_before_wrap();
        let center = pos2(avail.center().x, avail.top() + avail.height() * 0.38);
        let p = ui.painter();
        icons::paint(p, Rect::from_center_size(center, vec2(40.0, 40.0)), icon, self.pal.text3);
        let g = p.layout(
            title.to_string(),
            medium(14.0 * self.settings.font_scale),
            self.pal.text,
            avail.width() - 48.0,
        );
        let ty = center.y + 34.0;
        let gh = g.size().y;
        p.galley(pos2(center.x - g.size().x / 2.0, ty), g, self.pal.text);
        let b = p.layout(
            body.to_string(),
            regular(12.5 * self.settings.font_scale),
            self.pal.text2,
            avail.width() - 64.0,
        );
        p.galley(pos2(center.x - b.size().x / 2.0, ty + gh + 6.0), b, self.pal.text2);
    }
}

fn image_display_size(img: Vec2, max_w: f32) -> Vec2 {
    let max_h = 150.0;
    let s = (max_w / img.x).min(max_h / img.y).min(2.0);
    vec2((img.x * s).max(24.0), (img.y * s).max(24.0))
}

fn menu_item(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, danger: bool) -> bool {
    let w = ui.available_width().max(180.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4, pal.subtle_hover);
    }
    let color = if danger { pal.danger } else { pal.text };
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(16.0, 16.0)),
        icon,
        color,
    );
    ui.painter().text(
        pos2(rect.left() + 40.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        regular(14.0),
        color,
    );
    resp.clicked()
}

// ---------------------------------------------------------------------------
// Secret tab

impl Popup {
    fn secret_tab(&mut self, ui: &mut Ui) {
        self.section_header(ui, "Secret", Some(self.vault.secrets.len()));
        if self.vault.secrets.is_empty() {
            self.empty_state(
                ui,
                Icon::Lock,
                "No secrets yet",
                "Right-click an item in Clipboard and choose \"Move to secret\". It will be encrypted with its own password.",
            );
            return;
        }
        let secrets = self.vault.secrets.clone();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Frame::NONE
                    .inner_margin(Margin { left: PAD as i8, right: PAD as i8, top: 2, bottom: PAD as i8 })
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        for (i, s) in secrets.iter().enumerate() {
                            self.secret_card(ui, s, self.selected == Some(i));
                        }
                    });
            });
    }

    fn secret_card(&mut self, ui: &mut Ui, s: &Secret, selected: bool) {
        let pal = self.pal;
        let width = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 50.0), Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let fill = if resp.is_pointer_button_down_on() {
            pal.card_press
        } else if resp.hovered() || resp.context_menu_opened() {
            pal.card_hover
        } else {
            pal.card
        };
        let p = ui.painter().clone();
        p.rect_filled(rect, 6, fill);
        p.rect_stroke(rect, 6, Stroke::new(1.0, pal.stroke), StrokeKind::Inside);
        if selected {
            p.rect_stroke(rect.expand(1.0), 7, Stroke::new(2.0, pal.text), StrokeKind::Outside);
        }
        let icon_rect = Rect::from_min_size(pos2(rect.left() + PAD, rect.center().y - 14.0), vec2(28.0, 28.0));
        p.rect_filled(icon_rect, 6, with_alpha(pal.accent, 0.18));
        icons::paint(&p, icon_rect.shrink(6.0), Icon::Lock, pal.accent);

        // Title only: precisely nothing under it.
        let max_w = width - PAD - 28.0 - 12.0 - 40.0;
        let mut job = LayoutJob::single_section(
            s.title.clone(),
            TextFormat {
                font_id: medium(14.0 * self.settings.font_scale),
                color: pal.text,
                ..Default::default()
            },
        );
        job.wrap = TextWrapping { max_width: max_w, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
        let g = p.layout_job(job);
        p.galley(pos2(icon_rect.right() + 12.0, rect.center().y - g.size().y / 2.0), g, pal.text);

        // Auto-pinned
        let pin = Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(16.0, 16.0));
        icons::paint(&p, pin, Icon::Pin, pal.text2);

        let id = s.id.clone();
        let pal2 = self.pal;
        resp.context_menu(|ui| {
            ui.set_min_width(200.0);
            if menu_item(ui, &pal2, Icon::MoveToClipboard, "Move to clipboard", false) {
                self.actions.push(Action::AskUnlock(id.clone(), UnlockMode::MoveToClipboard));
                ui.close();
            }
            if menu_item(ui, &pal2, Icon::Trash, "Delete", true) {
                self.actions.push(Action::AskDelete(id.clone()));
                ui.close();
            }
        });
        if resp.clicked() {
            self.actions.push(Action::AskUnlock(s.id.clone(), UnlockMode::Copy));
        }
    }
}

// ---------------------------------------------------------------------------
// Emoji tab

impl Popup {
    fn emoji_tab(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let fs = self.settings.font_scale;
        // Search row
        let row = Rect::from_min_size(ui.cursor().min + vec2(PAD, 2.0), vec2(ui.available_width() - PAD * 2.0, 34.0));
        let search_rect = Rect::from_min_max(row.min, pos2(row.right() - 42.0, row.bottom()));
        let mut search_ui = ui.new_child(egui::UiBuilder::new().max_rect(search_rect));
        let te = egui::TextEdit::singleline(&mut self.emoji_query)
            .hint_text("Search emoji")
            .desired_width(search_rect.width())
            .margin(Margin { left: 32, right: 8, top: 7, bottom: 7 })
            .font(regular(14.0 * fs));
        let resp = search_ui.add(te);
        if self.dialog.is_none() && !resp.has_focus() && ui.ctx().memory(|m| m.focused().is_none()) {
            resp.request_focus();
        }
        icons::paint(
            ui.painter(),
            Rect::from_center_size(pos2(search_rect.left() + 17.0, search_rect.center().y), vec2(15.0, 15.0)),
            Icon::Search,
            pal.text2,
        );
        if resp.changed() {
            self.emoji_scroll_to = None;
        }

        // Skin tone button
        let tone_rect = Rect::from_min_max(pos2(row.right() - 36.0, row.top()), row.max);
        let tone_resp = ui.interact(tone_rect, ui.scope_id().with("tone"), Sense::click());
        if tone_resp.hovered() || self.skin_picker {
            ui.painter().rect_filled(tone_rect, 4, pal.subtle_hover);
        }
        let hand = emojis::get("✋").map(|e| emoji::with_tone(e, self.settings.emoji_skin_tone)).unwrap_or("✋");
        self.paint_emoji(ui, hand, tone_rect.shrink(7.0));
        if tone_resp.on_hover_text("Skin tone").clicked() {
            self.skin_picker = !self.skin_picker;
        }
        ui.advance_cursor_after_rect(row.expand2(vec2(0.0, 4.0)));

        if self.skin_picker {
            let r = Rect::from_min_size(ui.cursor().min + vec2(PAD, 2.0), vec2(ui.available_width() - PAD * 2.0, 40.0));
            ui.painter().rect_filled(r, 6, pal.card);
            let cell = (r.width() / 6.0).min(44.0);
            for i in 0..6 {
                let c = Rect::from_min_size(pos2(r.left() + 4.0 + cell * i as f32, r.top() + 2.0), vec2(cell - 4.0, 36.0));
                let resp = ui.interact(c, ui.scope_id().with(("tone", i)), Sense::click());
                if resp.hovered() || self.settings.emoji_skin_tone == i {
                    ui.painter().rect_filled(c, 4, pal.card_hover);
                }
                if self.settings.emoji_skin_tone == i {
                    ui.painter().rect_stroke(c, 4, Stroke::new(1.5, pal.accent), StrokeKind::Inside);
                }
                let e = emoji::with_tone(emojis::get("✋").unwrap(), i);
                self.paint_emoji(ui, e, Rect::from_center_size(c.center(), vec2(24.0, 24.0)));
                if resp.clicked() {
                    self.settings.emoji_skin_tone = i;
                    self.skin_picker = false;
                    let mut s = Settings::load();
                    s.emoji_skin_tone = i;
                    let _ = s.save();
                }
            }
            ui.advance_cursor_after_rect(r.expand2(vec2(0.0, 4.0)));
        }

        let cats = emoji::categories();
        let bar_h = 42.0;
        let avail = ui.available_rect_before_wrap();
        let list_rect = Rect::from_min_max(avail.min, pos2(avail.right(), avail.bottom() - bar_h));
        let bar_rect = Rect::from_min_max(pos2(avail.left(), avail.bottom() - bar_h), avail.max);

        let cell = self.settings.emoji_size + 12.0;
        let query = self.emoji_query.clone();
        let tone = self.settings.emoji_skin_tone;
        let mut header_tops: Vec<(usize, f32)> = Vec::new();
        let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
        egui::ScrollArea::vertical()
            .id_salt("emoji-scroll")
            .auto_shrink([false, false])
            .show(&mut list_ui, |ui| {
                Frame::NONE
                    .inner_margin(Margin { left: (PAD - 4.0) as i8, right: (PAD - 4.0) as i8, top: 0, bottom: 8 })
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        let cols = ((ui.available_width() / cell).floor() as usize).max(1);
                        if !query.trim().is_empty() {
                            let found: Vec<_> = emojis::iter().filter(|e| emoji::matches(e, &query)).collect();
                            if found.is_empty() {
                                ui.add_space(30.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(egui::RichText::new("No emoji found").color(pal.text2));
                                });
                            }
                            let items: Vec<(String, String)> = found
                                .iter()
                                .map(|e| (emoji::with_tone(e, tone).to_string(), e.name().to_string()))
                                .collect();
                            self.emoji_grid(ui, &items, cols, cell);
                            return;
                        }
                        if !self.emoji_recent.is_empty() {
                            let r = self.emoji_section_title(ui, "Most recently used");
                            if self.emoji_scroll_to == Some(0) {
                                ui.scroll_to_rect(r, Some(Align::TOP));
                                self.emoji_scroll_to = None;
                            }
                            header_tops.push((0, r.top()));
                            let items: Vec<(String, String)> = self
                                .emoji_recent
                                .iter()
                                .map(|e| (e.clone(), emojis::get(e).map(|x| x.name().to_string()).unwrap_or_default()))
                                .collect();
                            self.emoji_grid(ui, &items, cols, cell);
                        }
                        for (ci, cat) in cats.iter().enumerate() {
                            let r = self.emoji_section_title(ui, cat.label);
                            if self.emoji_scroll_to == Some(ci + 1) {
                                ui.scroll_to_rect(r, Some(Align::TOP));
                                self.emoji_scroll_to = None;
                            }
                            header_tops.push((ci + 1, r.top()));
                            let items: Vec<(String, String)> = cat
                                .group
                                .emojis()
                                .filter(|e| matches!(e.skin_tone(), Some(emojis::SkinTone::Default) | None))
                                .map(|e| (emoji::with_tone(e, tone).to_string(), e.name().to_string()))
                                .collect();
                            self.emoji_grid(ui, &items, cols, cell);
                        }
                    });
            });
        // Which category is at the top of the view?
        if query.trim().is_empty() {
            let top = list_rect.top() + 24.0;
            if let Some((idx, _)) = header_tops.iter().rev().find(|(_, y)| *y <= top) {
                self.emoji_active_cat = *idx;
            } else if let Some((idx, _)) = header_tops.first() {
                self.emoji_active_cat = *idx;
            }
        }

        // Category bar at the bottom, like the Windows emoji panel.
        let p = ui.painter();
        p.line_segment(
            [bar_rect.left_top() + vec2(PAD, 0.0), bar_rect.right_top() - vec2(PAD, 0.0)],
            Stroke::new(1.0, pal.divider),
        );
        let n = cats.len() + 1;
        let w = (bar_rect.width() - PAD) / n as f32;
        for i in 0..n {
            let c = Rect::from_min_size(pos2(bar_rect.left() + PAD / 2.0 + w * i as f32, bar_rect.top() + 4.0), vec2(w, bar_h - 8.0));
            let resp = ui.interact(c, ui.scope_id().with(("cat", i)), Sense::click());
            let active = query.trim().is_empty() && self.emoji_active_cat == i;
            if resp.hovered() {
                ui.painter().rect_filled(c.shrink2(vec2(2.0, 0.0)), 4, pal.subtle_hover);
            }
            let ir = Rect::from_center_size(c.center(), vec2(20.0, 20.0));
            if i == 0 {
                icons::paint(ui.painter(), ir.shrink(1.0), Icon::Clock, pal.text2);
            } else {
                self.paint_emoji(ui, cats[i - 1].icon, ir);
            }
            if active {
                let pill = Rect::from_center_size(pos2(c.center().x, c.bottom() - 1.0), vec2(14.0, 3.0));
                ui.painter().rect_filled(pill, 2, pal.accent);
            }
            let label = if i == 0 { "Most recently used" } else { cats[i - 1].label };
            if resp.on_hover_text(label).clicked() {
                self.emoji_query.clear();
                self.emoji_scroll_to = Some(i);
            }
        }
        ui.advance_cursor_after_rect(avail);
    }

    fn emoji_section_title(&self, ui: &mut Ui, title: &str) -> Rect {
        let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 30.0));
        ui.painter().text(
            pos2(rect.left() + 4.0, rect.center().y + 3.0),
            Align2::LEFT_CENTER,
            title,
            medium(12.5 * self.settings.font_scale),
            self.pal.text2,
        );
        ui.advance_cursor_after_rect(rect);
        rect
    }

    fn emoji_grid(&mut self, ui: &mut Ui, items: &[(String, String)], cols: usize, cell: f32) {
        let pal = self.pal;
        for row in items.chunks(cols) {
            let (row_rect, _) = ui.allocate_exact_size(vec2(cols as f32 * cell, cell), Sense::hover());
            if !ui.is_rect_visible(row_rect) {
                continue;
            }
            for (i, (e, name)) in row.iter().enumerate() {
                let c = Rect::from_min_size(pos2(row_rect.left() + i as f32 * cell, row_rect.top()), vec2(cell, cell));
                let resp = ui.interact(c, ui.scope_id().with(("emoji", e)), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(c.shrink(2.0), 4, pal.card_hover);
                }
                let size = self.settings.emoji_size;
                self.paint_emoji(ui, e, Rect::from_center_size(c.center(), vec2(size, size)));
                let resp = if name.is_empty() { resp } else { resp.on_hover_text(name) };
                if resp.clicked() {
                    self.actions.push(Action::PickEmoji(e.clone()));
                }
            }
        }
    }

    fn paint_emoji(&mut self, ui: &Ui, e: &str, rect: Rect) {
        if self.emoji.available() {
            let (tex, pending) = self.emoji.get(ui.ctx(), e);
            if let Some(tex) = tex {
                egui::Image::new((tex.id(), rect.size())).paint_at(ui, rect);
                return;
            }
            if pending {
                ui.ctx().request_repaint();
                return;
            }
        }
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, e, regular(rect.height() * 0.8), self.pal.text);
    }
}

// ---------------------------------------------------------------------------
// Dialogs

impl Popup {
    fn dialog_busy(&self) -> bool {
        matches!(
            self.dialog,
            Some(Dialog::Seal { busy: true, .. }) | Some(Dialog::Unlock { busy: true, .. })
        )
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.dialog.is_none() {
            return;
        }
        let pal = self.pal;
        let width = (self.settings.popup_width - 48.0).min(300.0);
        let mut close = false;
        let mut submit = false;
        let mut shake_x = 0.0;
        if let Some(Dialog::Unlock { shake: Some(t), .. }) = &self.dialog {
            let e = t.elapsed().as_secs_f32();
            if e < 0.4 {
                shake_x = (e * 45.0).sin() * 7.0 * (1.0 - e / 0.4);
                ctx.request_repaint();
            }
        }
        let area = egui::Modal::default_area(Id::unique("pouch-dialog"))
            .anchor(Align2::CENTER_CENTER, vec2(shake_x, 0.0));
        let modal = egui::Modal::new(Id::unique("pouch-dialog"))
            .area(area)
            .backdrop_color(pal.backdrop)
            .frame(
                Frame::NONE
                    .fill(pal.menu)
                    .stroke(Stroke::new(1.0, pal.stroke))
                    .corner_radius(8)
                    .inner_margin(Margin::same(20))
                    .shadow(ctx.global_style().visuals.window_shadow),
            );
        let fs = self.settings.font_scale;
        let enter = ctx.input(|i| i.key_pressed(Key::Enter));
        let resp = modal.show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 6.0;
            match self.dialog.as_mut().unwrap() {
                Dialog::Seal { title, pw, pw2, show, error, busy, focused, .. } => {
                    // Title-less: just the fields.
                    field_label(ui, "Title", Some((title.chars().count(), TITLE_MAX)), &pal);
                    let t = ui.add_enabled(
                        !*busy,
                        egui::TextEdit::singleline(title)
                            .hint_text("Give this secret a name")
                            .char_limit(TITLE_MAX)
                            .desired_width(f32::INFINITY)
                            .margin(vec2(10.0, 8.0))
                            .font(regular(14.0 * fs)),
                    );
                    if !*focused {
                        t.request_focus();
                        *focused = true;
                    }
                    ui.add_space(4.0);
                    field_label(ui, "Password", Some((pw.chars().count(), PASSWORD_MAX)), &pal);
                    password_field(ui, pw, show, "Password", *busy, &pal, fs);
                    ui.add_space(4.0);
                    field_label(ui, "Confirm password", None, &pal);
                    password_field(ui, pw2, show, "Type it again", *busy, &pal, fs);
                    if !pw2.is_empty() && pw != pw2 {
                        ui.label(egui::RichText::new("Passwords don't match").color(pal.danger).size(12.0));
                    } else if let Some(e) = error {
                        ui.label(egui::RichText::new(e.as_str()).color(pal.danger).size(12.0));
                    }
                    ui.add_space(10.0);
                    let (c, ok) = dialog_buttons(ui, &pal, if *busy { "Encrypting…" } else { "Save" }, *busy, false);
                    close = c;
                    submit = ok || (enter && !*busy);
                }
                Dialog::Unlock { title, pw, show, error, busy, focused, mode, .. } => {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                        ui.painter().rect_filled(r, 6, with_alpha(pal.accent, 0.18));
                        icons::paint(ui.painter(), r.shrink(7.0), Icon::Lock, pal.accent);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.label(egui::RichText::new(title.as_str()).font(medium(14.0 * fs)).color(pal.text));
                            let sub = match mode {
                                UnlockMode::Copy => "Enter its password to copy it",
                                UnlockMode::MoveToClipboard => "Enter its password to move it to Clipboard",
                            };
                            ui.label(egui::RichText::new(sub).size(12.0 * fs).color(pal.text2));
                        });
                    });
                    ui.add_space(8.0);
                    let r = password_field(ui, pw, show, "Password", *busy, &pal, fs);
                    if !*focused {
                        r.request_focus();
                        *focused = true;
                    }
                    if let Some(e) = error {
                        ui.label(egui::RichText::new(e.as_str()).color(pal.danger).size(12.0));
                    }
                    ui.add_space(10.0);
                    let label = if *busy {
                        "Unlocking…"
                    } else if *mode == UnlockMode::Copy {
                        "Unlock"
                    } else {
                        "Move"
                    };
                    let (c, ok) = dialog_buttons(ui, &pal, label, *busy, false);
                    close = c;
                    submit = ok || (enter && !*busy);
                }
                Dialog::ConfirmDelete { title, .. } => {
                    ui.label(
                        egui::RichText::new(format!("Are you sure to delete {title}?"))
                            .font(medium(15.0 * fs))
                            .color(pal.text),
                    );
                    ui.label(
                        egui::RichText::new("This secret will be gone for good. It can't be recovered.")
                            .size(12.5 * fs)
                            .color(pal.text2),
                    );
                    ui.add_space(12.0);
                    let (c, ok) = dialog_buttons(ui, &pal, "Delete", false, true);
                    close = c;
                    submit = ok || enter;
                }
            }
        });
        if resp.should_close() && !self.dialog_busy() {
            close = true;
        }
        if close && !self.dialog_busy() {
            self.wipe_dialog();
            self.dialog = None;
        } else if submit {
            self.submit_dialog(ctx);
        }
    }

    fn wipe_dialog(&mut self) {
        match &mut self.dialog {
            Some(Dialog::Seal { pw, pw2, .. }) => {
                pw.zeroize();
                pw2.zeroize();
            }
            Some(Dialog::Unlock { pw, .. }) => pw.zeroize(),
            _ => {}
        }
    }

    fn submit_dialog(&mut self, ctx: &egui::Context) {
        match self.dialog.as_mut() {
            Some(Dialog::Seal { entry_id, title, pw, pw2, error, busy, .. }) => {
                let t = title.trim().to_string();
                if t.is_empty() {
                    *error = Some("Enter a title".into());
                    return;
                }
                if self.vault.secrets.iter().any(|s| s.title == t) {
                    *error = Some("A secret with this title already exists".into());
                    return;
                }
                if pw.is_empty() {
                    *error = Some("Enter a password".into());
                    return;
                }
                if pw != pw2 {
                    *error = Some("Passwords don't match".into());
                    return;
                }
                let Some(entry) = self.history.find(entry_id).cloned() else {
                    *error = Some("This item no longer exists".into());
                    return;
                };
                *error = None;
                *busy = true;
                let password = pw.clone();
                let (tx, rx) = channel();
                self.work_rx = Some(rx);
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let mut password = password;
                    let result = match entry.content() {
                        Some((mime, mut data)) => {
                            let r = crypto::seal(&t, &password, &mime, &data).map_err(|e| e.to_string());
                            data.zeroize();
                            r
                        }
                        None => Err("This item's content is missing".into()),
                    };
                    password.zeroize();
                    let _ = tx.send(Work::Sealed { entry, result });
                    ctx.request_repaint();
                });
            }
            Some(Dialog::Unlock { secret_id, pw, error, busy, mode, .. }) => {
                if pw.is_empty() {
                    *error = Some("Enter the password".into());
                    return;
                }
                let Some(secret) = self.vault.find(secret_id).cloned() else {
                    *error = Some("This secret no longer exists".into());
                    return;
                };
                *error = None;
                *busy = true;
                let password = pw.clone();
                let mode = *mode;
                let (tx, rx) = channel();
                self.work_rx = Some(rx);
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let mut password = password;
                    let result = crypto::open(&secret, &password);
                    password.zeroize();
                    let _ = tx.send(Work::Opened { secret, mode, result });
                    ctx.request_repaint();
                });
            }
            Some(Dialog::ConfirmDelete { secret_id, title }) => {
                let id = secret_id.clone();
                let title = title.clone();
                match Vault::mutate(|v| v.secrets.retain(|s| s.id != id)) {
                    Ok(()) => self.toast(format!("Deleted {title}"), false),
                    Err(e) => self.toast(format!("Couldn't delete: {e}"), true),
                }
                self.vault = Vault::load();
                self.vault_mtime = store::secrets_mtime();
                self.dialog = None;
            }
            None => {}
        }
    }

    fn poll_work(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.work_rx else { return };
        let Ok(work) = rx.try_recv() else { return };
        self.work_rx = None;
        match work {
            Work::Sealed { entry, result } => match result {
                Ok(secret) => {
                    let title = secret.title.clone();
                    match Vault::mutate(|v| v.secrets.insert(0, secret)) {
                        Ok(()) => {
                            History::mutate(|h| h.remove(&entry.id));
                            entry.delete_files(true);
                            let _ = ipc::send(&Request::ClearIfHash { hash: entry.hash.clone() });
                            self.wipe_dialog();
                            self.dialog = None;
                            self.history = History::load();
                            self.history_mtime = store::history_mtime();
                            self.vault = Vault::load();
                            self.vault_mtime = store::secrets_mtime();
                            self.toast(format!("Moved \"{title}\" to Secret"), false);
                        }
                        Err(e) => self.dialog_error(format!("Couldn't save the vault: {e}")),
                    }
                }
                Err(e) => self.dialog_error(e),
            },
            Work::Opened { secret, mode, result } => match result {
                Ok(plain) => {
                    let data = B64.encode(&plain.data[..]);
                    let paste = mode == UnlockMode::Copy && self.settings.secret_paste_on_unlock;
                    let req = Request::CopyRaw {
                        mime: plain.mime.clone(),
                        data,
                        secret: mode == UnlockMode::Copy,
                        add_to_history: mode == UnlockMode::MoveToClipboard,
                        paste,
                    };
                    let sent = ipc::send(&req);
                    drop(plain);
                    match sent {
                        Ok(r) if r.ok => {
                            self.wipe_dialog();
                            self.dialog = None;
                            if mode == UnlockMode::MoveToClipboard {
                                let id = secret.id.clone();
                                let _ = Vault::mutate(|v| v.secrets.retain(|s| s.id != id));
                                self.vault = Vault::load();
                                self.vault_mtime = store::secrets_mtime();
                                self.history = History::load();
                                self.history_mtime = store::history_mtime();
                                self.toast(format!("Moved \"{}\" to Clipboard", secret.title), false);
                            } else if paste {
                                self.close();
                            } else {
                                let secs = self.settings.secret_clear_seconds;
                                let msg = if secs > 0 {
                                    format!("Copied — clears in {secs}s")
                                } else {
                                    "Copied".to_string()
                                };
                                self.toast(msg, false);
                            }
                        }
                        Ok(r) => self.dialog_error(r.error.unwrap_or_else(|| "Copy failed".into())),
                        Err(_) => self.dialog_error("Pouch's background service isn't running".into()),
                    }
                }
                Err(CryptoError::WrongPassword) => {
                    if let Some(Dialog::Unlock { error, busy, shake, pw, .. }) = &mut self.dialog {
                        *error = Some("Incorrect password".into());
                        *busy = false;
                        *shake = Some(Instant::now());
                        pw.zeroize();
                        pw.clear();
                    }
                }
                Err(e) => self.dialog_error(e.to_string()),
            },
        }
        ctx.request_repaint();
    }

    fn dialog_error(&mut self, msg: String) {
        match &mut self.dialog {
            Some(Dialog::Seal { error, busy, .. }) | Some(Dialog::Unlock { error, busy, .. }) => {
                *error = Some(msg);
                *busy = false;
            }
            _ => self.toast(msg, true),
        }
    }
}

fn field_label(ui: &mut Ui, label: &str, counter: Option<(usize, usize)>, pal: &Palette) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(12.5).color(pal.text2));
        if let Some((n, max)) = counter {
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(egui::RichText::new(format!("{n}/{max}")).size(11.5).color(pal.text3));
            });
        }
    });
}

fn password_field(
    ui: &mut Ui,
    value: &mut String,
    show: &mut bool,
    hint: &str,
    busy: bool,
    pal: &Palette,
    fs: f32,
) -> egui::Response {
    let w = ui.available_width();
    let resp = ui.add_enabled(
        !busy,
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .password(!*show)
            .char_limit(PASSWORD_MAX)
            .desired_width(w)
            .margin(Margin { left: 10, right: 36, top: 8, bottom: 8 })
            .font(regular(14.0 * fs)),
    );
    let eye = Rect::from_center_size(pos2(resp.rect.right() - 18.0, resp.rect.center().y), vec2(26.0, 26.0));
    let er = ui.interact(eye, resp.id.with("eye"), Sense::click());
    if er.hovered() {
        ui.painter().rect_filled(eye, 4, pal.subtle_hover);
    }
    icons::paint(ui.painter(), eye.shrink(5.0), if *show { Icon::EyeOff } else { Icon::Eye }, pal.text2);
    if er.on_hover_text(if *show { "Hide password" } else { "Show password" }).clicked() {
        *show = !*show;
    }
    resp
}

/// [Cancel] [Primary] row. Returns (cancel clicked, primary clicked).
fn dialog_buttons(ui: &mut Ui, pal: &Palette, primary: &str, busy: bool, danger: bool) -> (bool, bool) {
    let mut cancel = false;
    let mut ok = false;
    let w = (ui.available_width() - 8.0) / 2.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let c = ui.add_enabled(
            !busy,
            egui::Button::new(egui::RichText::new("Cancel").color(pal.text))
                .fill(pal.field)
                .stroke(Stroke::new(1.0, pal.stroke))
                .corner_radius(4)
                .min_size(vec2(w, 32.0)),
        );
        cancel = c.clicked();
        let fill = if danger {
            if pal.dark { Color32::from_rgb(196, 43, 28) } else { pal.danger }
        } else {
            pal.accent
        };
        let text_color = if danger { Color32::WHITE } else { pal.on_accent };
        let b = ui.add_enabled(
            !busy,
            egui::Button::new(egui::RichText::new(primary).color(text_color))
                .fill(fill)
                .corner_radius(4)
                .min_size(vec2(w, 32.0)),
        );
        ok = b.clicked();
    });
    (cancel, ok)
}

// ---------------------------------------------------------------------------
// Actions

impl Popup {
    fn run_action(&mut self, action: Action) {
        match action {
            Action::Close => self.close(),
            Action::OpenSettings => {
                if ipc::send(&Request::OpenSettings).is_err() {
                    let _ = std::process::Command::new(util::exe_path()).arg("settings-ui").spawn();
                }
                self.close();
            }
            Action::CopyEntry(id) => {
                let close = self.settings.close_on_select;
                let paste = self.settings.paste_on_select && close;
                match ipc::send(&Request::CopyEntry { id: id.clone(), paste }) {
                    Ok(r) if r.ok => {}
                    Ok(r) => {
                        self.toast(r.error.unwrap_or_else(|| "Copy failed".into()), true);
                        return;
                    }
                    Err(_) => {
                        // Daemon not running: fall back to wl-copy.
                        if let Some(e) = self.history.find(&id) {
                            if let Some((mime, data)) = e.content() {
                                fallback_copy(&mime, &data);
                            }
                        }
                    }
                }
                if close {
                    self.close();
                } else {
                    self.toast("Copied", false);
                    self.history = History::load();
                    self.history_mtime = store::history_mtime();
                }
            }
            Action::Remove(id) => {
                if let Some(e) = History::mutate(|h| h.remove(&id)) {
                    e.delete_files(false);
                }
                self.history = History::load();
                self.history_mtime = store::history_mtime();
                self.heights.remove(&id);
                self.thumbs.remove(&id);
                if let Some(s) = self.selected {
                    if s >= self.history.entries.len() {
                        self.selected = self.history.entries.len().checked_sub(1);
                    }
                }
            }
            Action::ClearAll => {
                let removed = History::mutate(|h| std::mem::take(&mut h.entries));
                for e in removed {
                    e.delete_files(false);
                }
                self.history = History::load();
                self.history_mtime = store::history_mtime();
                self.thumbs.clear();
                self.heights.clear();
                self.selected = None;
            }
            Action::AskSeal(id) => {
                self.dialog = Some(Dialog::Seal {
                    entry_id: id,
                    title: String::new(),
                    pw: String::new(),
                    pw2: String::new(),
                    show: false,
                    error: None,
                    busy: false,
                    focused: false,
                });
            }
            Action::AskUnlock(id, mode) => {
                if let Some(s) = self.vault.find(&id) {
                    self.dialog = Some(Dialog::Unlock {
                        secret_id: id,
                        title: s.title.clone(),
                        mode,
                        pw: String::new(),
                        show: false,
                        error: None,
                        busy: false,
                        shake: None,
                        focused: false,
                    });
                }
            }
            Action::AskDelete(id) => {
                if let Some(s) = self.vault.find(&id) {
                    self.dialog = Some(Dialog::ConfirmDelete { secret_id: id, title: s.title.clone() });
                }
            }
            Action::PickEmoji(e) => {
                store::push_recent_emoji(&e, self.settings.emoji_recent_count);
                self.emoji_recent = store::load_recent_emoji();
                let close = self.settings.emoji_close_on_pick;
                let paste = close && self.settings.paste_on_select;
                let req = Request::CopyRaw {
                    mime: "text/plain;charset=utf-8".into(),
                    data: B64.encode(e.as_bytes()),
                    secret: false,
                    add_to_history: false,
                    paste,
                };
                if ipc::send(&req).is_err() {
                    fallback_copy("text/plain", e.as_bytes());
                }
                if close {
                    self.close();
                } else {
                    self.toast(format!("Copied {e}"), false);
                }
            }
        }
    }

    fn paint_toast(&mut self, ui: &Ui, full: Rect) {
        let Some((msg, at, error)) = &self.toast else { return };
        let t = at.elapsed().as_secs_f32();
        if t > 2.2 {
            self.toast = None;
            return;
        }
        let alpha = if t < 0.15 { t / 0.15 } else if t > 1.8 { (2.2 - t) / 0.4 } else { 1.0 };
        let p = ui.painter();
        let color = if *error { self.pal.danger } else { self.pal.text };
        let g = p.layout(msg.clone(), regular(13.0), with_alpha(color, alpha), full.width() - 60.0);
        let size = g.size() + vec2(28.0, 14.0);
        let rect = Rect::from_center_size(pos2(full.center().x, full.bottom() - 30.0 - (1.0 - alpha) * 6.0), size);
        p.rect_filled(rect, 6, with_alpha(self.pal.menu, alpha * 0.98));
        p.rect_stroke(rect, 6, Stroke::new(1.0, with_alpha(self.pal.stroke, alpha)), StrokeKind::Inside);
        p.galley(rect.min + vec2(14.0, 7.0), g, color);
        ui.ctx().request_repaint();
    }
}

#[cfg(windows)]
fn fallback_copy(mime: &str, data: &[u8]) {
    let _ = crate::clip::set(mime, data.to_vec(), false);
}

#[cfg(unix)]
fn fallback_copy(mime: &str, data: &[u8]) {
    use std::io::Write;
    let mut cmd = std::process::Command::new("wl-copy");
    if mime.starts_with("image/") {
        cmd.args(["--type", mime]);
    }
    if let Ok(mut child) = cmd.stdin(std::process::Stdio::piped()).spawn() {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(data);
        }
        let _ = child.wait();
    }
}
