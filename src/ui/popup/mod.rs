//! The Win+V style popup: Clipboard, Secret and Emoji tabs.

mod actions;
mod chrome;
mod clipboard;
mod dialogs;
mod emoji_tab;
mod secret;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, Frame, Galley, Id, Key, Margin, Rect, Sense, Stroke,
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
use crate::ui::motion::{self, mix};
use crate::ui::{medium, regular, with_alpha, Palette};
use crate::{hypr, imaging, paths, util};

const PAD: f32 = 12.0;
/// How long a removed card takes to fold away.
const LEAVE_TIME: f32 = 0.24;
/// Gap between cards.
const GAP: f32 = 6.0;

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

/// A card on its way out, and what happens once it's gone.
struct Leaving {
    id: String,
    at: Instant,
    op: LeaveOp,
}

enum LeaveOp {
    RemoveEntry,
    DeleteSecret { title: String },
}

/// How far along a card's entrance, arrival and exit animations are.
#[derive(Clone, Copy)]
struct CardMotion {
    /// Opening stagger, 0 → 1.
    enter: f32,
    /// Height share it takes up, 0 → 1 (grows in, folds away).
    size: f32,
    /// Exit, 0 → 1.
    leave: f32,
}

impl CardMotion {
    fn opacity(&self) -> f32 {
        self.enter * self.size * (1.0 - self.leave)
    }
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

    /// Set by the watcher thread when history or vault change on disk.
    files_changed: Arc<AtomicBool>,

    thumbs: HashMap<String, Thumb>,
    /// When each thumbnail arrived, so it can fade in.
    thumb_born: HashMap<String, Instant>,
    thumb_tx: Sender<(String, PathBuf)>,
    thumb_rx: Receiver<(String, Option<image::RgbaImage>)>,
    thumb_pending: HashSet<String>,
    gif_rx: Receiver<(String, Option<imaging::GifFrames>)>,
    gif_tx: Sender<(String, Option<imaging::GifFrames>)>,
    gif_pending: HashSet<String>,
    started: Instant,
    /// Laid-out text previews, so a frame doesn't rebuild them.
    galleys: HashMap<String, Arc<Galley>>,

    /// Cards stagger in from here (popup opened, list cleared).
    list_epoch: Instant,
    /// Last tab change: when, and which way the content slides (-1 / +1).
    tab_changed: Option<(Instant, f32)>,
    /// Cards folding away before their item is really removed.
    leaving: Vec<Leaving>,
    /// "Clear all" in progress: every card slides out, then the list clears.
    clearing: Option<Instant>,
    /// Items that showed up while the popup was open: they grow in.
    appeared: HashMap<String, Instant>,
    /// When the current dialog opened (it scales in).
    dialog_at: Instant,
    /// Arrow keys moved the selection: bring it into view.
    scroll_to_selected: bool,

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
        let (thumb_tx, thumb_rx) = spawn_thumb_loader(ctx.clone());
        let files_changed = Arc::new(AtomicBool::new(false));
        spawn_file_watcher(ctx.clone(), Arc::clone(&files_changed));
        Self {
            pal,
            tab,
            history_stamp: store::history_stamp(),
            history: Rc::new(History::load()),
            vault_stamp: store::secrets_stamp(),
            vault: Rc::new(Vault::load()),
            files_changed,
            thumbs: HashMap::new(),
            thumb_born: HashMap::new(),
            thumb_tx,
            thumb_rx,
            thumb_pending: HashSet::new(),
            gif_rx,
            gif_tx,
            gif_pending: Default::default(),
            started: Instant::now(),
            galleys: HashMap::new(),
            list_epoch: Instant::now(),
            tab_changed: None,
            leaving: Vec::new(),
            clearing: None,
            appeared: HashMap::new(),
            dialog_at: Instant::now(),
            scroll_to_selected: false,
            emoji: EmojiRenderer::new(ctx),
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

    /// Reload what the watcher thread saw change. No timer: an idle popup
    /// doesn't repaint.
    fn poll_files(&mut self) {
        if !self.files_changed.swap(false, Ordering::Relaxed) {
            return;
        }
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
        let old: HashSet<String> = self.history.entries.iter().map(|e| e.id.clone()).collect();
        self.history = Rc::new(History::load());
        let now = Instant::now();
        for e in &self.history.entries {
            if !old.contains(&e.id) {
                self.appeared.insert(e.id.clone(), now);
            }
        }
        let ids: HashSet<&str> = self.history.entries.iter().map(|e| e.id.as_str()).collect();
        self.thumbs.retain(|k, _| ids.contains(k.as_str()));
        self.thumb_born.retain(|k, _| ids.contains(k.as_str()));
        self.heights.retain(|k, _| ids.contains(k.as_str()));
        self.galleys.retain(|k, _| ids.contains(k.as_str()));
        self.forget_settled_arrivals();
        self.clamp_selection();
    }

    fn reload_vault(&mut self) {
        self.vault_stamp = store::secrets_stamp();
        let old: HashSet<String> = self.vault.secrets.iter().map(|s| s.id.clone()).collect();
        self.vault = Rc::new(Vault::load());
        let now = Instant::now();
        for s in &self.vault.secrets {
            if !old.contains(&s.id) {
                self.appeared.insert(s.id.clone(), now);
            }
        }
        self.forget_settled_arrivals();
        self.clamp_selection();
    }

    fn forget_settled_arrivals(&mut self) {
        self.appeared.retain(|_, at| !motion::finished(*at, motion::SLOW));
    }

    /// Switch tabs, sliding the new one in from the side it sits on.
    fn set_tab(&mut self, tab: Tab) {
        if tab == self.tab {
            return;
        }
        let order = |t: Tab| match t {
            Tab::Clipboard => 0.0,
            Tab::Secret => 1.0,
            Tab::Emoji => 2.0,
        };
        let dir: f32 = if order(tab) > order(self.tab) { 1.0 } else { -1.0 };
        self.tab = tab;
        self.selected = None;
        self.skin_picker = false;
        self.tab_changed = Some((Instant::now(), dir));
    }

    /// Start folding a card away; `op` runs once it's gone.
    fn leave(&mut self, id: String, op: LeaveOp) {
        if self.leaving.iter().any(|l| l.id == id) {
            return;
        }
        self.leaving.push(Leaving { id, at: Instant::now(), op });
        if !motion::enabled() {
            self.finish_leaving();
        }
    }

    /// Run the removals whose cards have finished folding away.
    fn finish_leaving(&mut self) {
        let (done, rest): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.leaving).into_iter().partition(|l| motion::finished(l.at, LEAVE_TIME));
        self.leaving = rest;
        for l in done {
            match l.op {
                LeaveOp::RemoveEntry => {
                    match History::mutate(|h| h.remove(&l.id)) {
                        Ok(Some(e)) => e.delete_files(false),
                        Ok(None) => {}
                        Err(e) => self.toast(format!("Couldn't remove it: {e}"), true),
                    }
                    self.reload_history();
                }
                LeaveOp::DeleteSecret { title } => {
                    let id = l.id.clone();
                    match Vault::mutate(|v| v.secrets.retain(|s| s.id != id)) {
                        Ok(()) => self.toast(format!("Deleted {title}"), false),
                        Err(e) => self.toast(format!("Couldn't delete: {e}"), true),
                    }
                    self.reload_vault();
                }
            }
        }
        if let Some(at) = self.clearing {
            let n = self.history.entries.len().min(12) as f32;
            if motion::finished(at, LEAVE_TIME + n * 0.025) {
                self.clearing = None;
                match History::mutate(|h| std::mem::take(&mut h.entries)) {
                    Ok(removed) => removed.iter().for_each(|e| e.delete_files(false)),
                    Err(e) => self.toast(format!("Couldn't clear the history: {e}"), true),
                }
                self.reload_history();
                self.selected = None;
                self.list_epoch = Instant::now();
            }
        }
    }

    /// Where card `i` (id `id`) is in its entrance / arrival / exit.
    fn card_motion(&self, ctx: &egui::Context, id: &str, i: usize) -> CardMotion {
        let enter = motion::ease_out_cubic(motion::since(
            ctx,
            self.list_epoch,
            i.min(10) as f32 * 0.03,
            motion::SLOW,
        ));
        let size = match self.appeared.get(id) {
            Some(at) => motion::ease_out_cubic(motion::since(ctx, *at, 0.0, motion::SLOW)),
            None => 1.0,
        };
        let mut leave = 0.0;
        if let Some(l) = self.leaving.iter().find(|l| l.id == id) {
            leave = motion::ease_in_out_cubic(motion::since(ctx, l.at, 0.0, LEAVE_TIME));
        }
        if let Some(at) = self.clearing {
            let t = motion::ease_in_out_cubic(motion::since(ctx, at, i.min(12) as f32 * 0.025, LEAVE_TIME));
            leave = leave.max(t);
        }
        CardMotion { enter, size: size * (1.0 - leave), leave }
    }

    fn is_leaving(&self, id: &str) -> bool {
        self.clearing.is_some() || self.leaving.iter().any(|l| l.id == id)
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
        self.finish_leaving();
        while let Ok((id, img)) = self.thumb_rx.try_recv() {
            self.thumb_pending.remove(&id);
            if matches!(self.thumbs.get(&id), Some(Thumb::Gif(..))) {
                continue;
            }
            let thumb = match img {
                Some(img) => Thumb::Still(crate::ui::texture_from_rgba(ctx, &format!("thumb-{id}"), &img)),
                None => Thumb::Failed,
            };
            self.thumb_born.entry(id.clone()).or_insert_with(Instant::now);
            self.thumbs.insert(id, thumb);
        }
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
                // Not decodable as an animation: keep the still thumbnail
                // (or wait for it).
                None if self.thumbs.contains_key(&id) || self.thumb_pending.contains(&id) => continue,
                None => Thumb::Failed,
            };
            self.thumb_born.entry(id.clone()).or_insert_with(Instant::now);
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
        // Keep "2m ago" honest without redrawing an idle popup constantly.
        if self.settings.show_timestamps {
            ctx.request_repaint_after(Duration::from_secs(15));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.emoji.begin_frame();
        let full = ui.max_rect();
        self.prepare_backdrop(&ctx, full.size());
        self.paint_background(ui, full);
        self.keyboard(&ctx);

        let mut content =
            ui.new_child(egui::UiBuilder::new().max_rect(full).layout(egui::Layout::top_down(Align::Min)));
        self.top_bar(&mut content);

        // The tab's content slides in from the side of the tab it came from.
        let (dx, fade) = match self.tab_changed {
            Some((at, dir)) => {
                let t = motion::ease_out_quint(motion::since(&ctx, at, 0.0, motion::NORMAL + 0.06));
                if t >= 1.0 {
                    self.tab_changed = None;
                }
                ((1.0 - t) * dir * 26.0, t)
            }
            None => (0.0, 1.0),
        };
        let body = Rect::from_min_max(content.cursor().min, full.max);
        let mut body_ui = content
            .new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(Align::Min)));
        let slide = egui::emath::TSTransform::from_translation(vec2(dx, 0.0));
        body_ui.set_clip_rect(motion::clip_for(slide, body.intersect(content.clip_rect())));
        body_ui.multiply_opacity(fade);
        body_ui.with_visual_transform(slide, |ui| match self.tab {
            Tab::Clipboard => self.clipboard_tab(ui),
            Tab::Secret => self.secret_tab(ui),
            Tab::Emoji => self.emoji_tab(ui),
        });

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
// Background threads

/// Watch the history and vault files and wake the UI only when one changes,
/// instead of redrawing on a timer to check.
fn spawn_file_watcher(ctx: egui::Context, changed: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut stamps = (store::history_stamp(), store::secrets_stamp());
        loop {
            std::thread::sleep(Duration::from_millis(300));
            let now = (store::history_stamp(), store::secrets_stamp());
            if now != stamps {
                stamps = now;
                changed.store(true, Ordering::Relaxed);
                ctx.request_repaint();
            }
        }
    });
}

type ThumbResult = (String, Option<image::RgbaImage>);

/// Decode thumbnails off the UI thread, so opening a history full of images
/// never stalls the first frame. They fade in as they arrive.
fn spawn_thumb_loader(ctx: egui::Context) -> (Sender<(String, PathBuf)>, Receiver<ThumbResult>) {
    let (job_tx, job_rx) = channel::<(String, PathBuf)>();
    let (done_tx, done_rx) = channel();
    std::thread::spawn(move || {
        for (id, path) in job_rx {
            let img = image::open(&path).ok().map(|i| i.to_rgba8());
            if done_tx.send((id, img)).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    (job_tx, done_rx)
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
    let h = motion::hover(ui.ctx(), resp.id.with("hover"), resp.hovered());
    if h > 0.0 {
        ui.painter().rect_filled(rect, 4, pal.subtle_hover.gamma_multiply(h));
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
