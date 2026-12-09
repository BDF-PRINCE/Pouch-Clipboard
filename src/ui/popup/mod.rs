//! The Win+V style popup: Clipboard, Secret and Emoji tabs.

mod actions;
mod chrome;
mod clipboard;
mod dialogs;
mod emoji_tab;
mod secret;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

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
use crate::store::{self, Entry, EntryKind, FileStamp, History, Secret, Vault};
use crate::ui::emoji::{self, EmojiRenderer};
use crate::ui::icons::{self, Icon};
use crate::ui::{medium, regular, with_alpha, Palette};
use crate::{hypr, imaging, paths, util};

const PAD: f32 = 12.0;

pub fn run() -> eframe::Result {
    let pid = std::process::id();
    let _ = util::atomic_write(&paths::popup_pid_file(), pid.to_string().as_bytes());

    let settings = Settings::load();
    let geo: Option<Geometry> =
        std::fs::read(paths::popup_geometry_file()).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let (w, h) =
        geo.map(|g| (g.w as f32, g.h as f32)).unwrap_or((settings.popup_width, settings.popup_height));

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
            .with_icon(crate::ui::window_icon()),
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
    Sealed { entry: Entry, result: Result<Secret, String> },
    Opened { secret: Secret, mode: UnlockMode, result: Result<Plain, CryptoError> },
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

    /// Shared so a frame can walk the list while handlers borrow `self`
    /// mutably, without copying every entry each frame.
    history: Rc<History>,
    history_stamp: Option<FileStamp>,
    vault: Rc<Vault>,
    vault_stamp: Option<FileStamp>,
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
    emoji_cache: emoji_tab::EmojiCache,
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
            history_stamp: store::history_stamp(),
            history: Rc::new(History::load()),
            vault_stamp: store::secrets_stamp(),
            vault: Rc::new(Vault::load()),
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
            emoji_cache: Default::default(),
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
            let tab = self.tab;
            if let Err(e) = Settings::update(|s| s.last_tab = tab) {
                eprintln!("pouch: couldn't remember the tab: {e}");
            }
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
        if store::history_stamp() != self.history_stamp {
            self.reload_history();
        }
        if store::secrets_stamp() != self.vault_stamp {
            self.reload_vault();
        }
    }

    /// Re-read the history and drop caches of entries that are gone.
    fn reload_history(&mut self) {
        self.history_stamp = store::history_stamp();
        self.history = Rc::new(History::load());
        let ids: HashSet<&str> = self.history.entries.iter().map(|e| e.id.as_str()).collect();
        self.thumbs.retain(|k, _| ids.contains(k.as_str()));
        self.heights.retain(|k, _| ids.contains(k.as_str()));
        self.clamp_selection();
    }

    fn reload_vault(&mut self) {
        self.vault_stamp = store::secrets_stamp();
        self.vault = Rc::new(Vault::load());
        self.clamp_selection();
    }

    fn clamp_selection(&mut self) {
        let len = match self.tab {
            Tab::Clipboard => self.history.entries.len(),
            Tab::Secret => self.vault.secrets.len(),
            Tab::Emoji => 0,
        };
        if self.selected.is_some_and(|s| s >= len) {
            self.selected = len.checked_sub(1);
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
pub fn background_image(bg: &crate::config::CustomBackground, pw: u32, ph: u32) -> Option<image::RgbaImage> {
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
                // Not decodable as an animation: keep the still thumbnail.
                None => match self.thumbs.remove(&id) {
                    Some(still @ Thumb::Still(_)) => still,
                    _ => Thumb::Failed,
                },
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
        let mut content =
            ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(Align::Min)));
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
// Helpers shared by the tabs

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
