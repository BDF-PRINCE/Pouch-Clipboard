//! The background service: watches the clipboard, owns what Pouch copies,
//! registers the Hyprland bind/rules and opens the popup and settings windows.

use std::collections::HashMap;
use std::fs;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::STANDARD as B64, Engine};

use crate::clip::{self, Content};
use crate::config::{BackgroundMode, BlurEngine, PopupPosition, Settings};
use crate::ipc::{Request, Response};
use crate::store::{Entry, EntryKind, History};
use crate::{hypr, imaging, paths, util};

struct State {
    settings: Settings,
    hyprland: bool,
    exe: String,
    /// Window that had focus before the popup opened (address, class; on
    /// Windows the HWND as a number).
    prev_window: Option<(String, String)>,
    last_spawn: Option<Instant>,
    bound_combo: Option<String>,
    original_blur: Option<(i64, i64)>,
    /// Content hashes the watcher should not record (emoji picks), with expiry.
    ignore: HashMap<String, Instant>,
    /// Recording paused from the tray menu.
    paused: bool,
}

type Shared = Arc<Mutex<State>>;

pub fn run() {
    if crate::ipc::daemon_running() {
        eprintln!("pouch: daemon is already running");
        return;
    }
    let server = match crate::ipc::Server::bind() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("pouch: cannot listen on {}: {e}", paths::socket_path().display());
            std::process::exit(1);
        }
    };

    let hyprland = hypr::available();
    let state: Shared = Arc::new(Mutex::new(State {
        settings: Settings::load(),
        hyprland,
        exe: util::exe_path(),
        prev_window: None,
        last_spawn: None,
        bound_combo: None,
        original_blur: if hyprland { original_blur() } else { None },
        ignore: HashMap::new(),
        paused: false,
    }));

    // If a previous run died while the popup was open, put focus-follows-mouse back.
    if hyprland {
        restore_focus_mode();
    }

    #[cfg(windows)]
    {
        let (tx, rx) = std::sync::mpsc::channel();
        crate::win::spawn_hotkey_listener(tx);
        let st = state.clone();
        thread::spawn(move || {
            for () in rx {
                handle(Request::Toggle, &st);
            }
        });
    }

    apply_desktop_integration(&state);
    eprintln!(
        "pouch: daemon started ({}), shortcut {}",
        if cfg!(windows) {
            "Windows"
        } else if hyprland {
            "Hyprland"
        } else {
            "generic Wayland"
        },
        util::lock(&state).settings.hotkey_string()
    );

    {
        let st = state.clone();
        thread::spawn(move || clip::watch(|| on_clipboard_change(&st)));
    }
    #[cfg(unix)]
    if hyprland {
        let st = state.clone();
        thread::spawn(move || hypr::watch_config_reloads(|| apply_desktop_integration(&st)));
    }
    {
        let st = state.clone();
        crate::tray::spawn(move |ev| on_tray(ev, &st));
    }

    loop {
        let mut conn = match server.accept() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("pouch: accept failed: {e}");
                thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let st = state.clone();
        thread::spawn(move || {
            let Some(req) = conn.read_request() else { return };
            let resp = match req {
                Ok(req) => handle(req, &st),
                Err(e) => Response::err(e),
            };
            conn.reply(&resp);
        });
    }
}

/// Hyprland's own blur size/passes before Pouch overrode them. Saved to a
/// file while overridden, so a restarted daemon still knows the real values.
fn original_blur() -> Option<(i64, i64)> {
    let saved = fs::read_to_string(paths::blur_restore_file()).ok().and_then(|t| {
        let mut it = t.split_whitespace().filter_map(|p| p.parse().ok());
        Some((it.next()?, it.next()?))
    });
    saved.or_else(hypr::get_blur)
}

/// Put Hyprland's blur back if Pouch changed it.
fn restore_blur(st: &State) {
    if let (Some((s, p)), Some(current)) = (st.original_blur, hypr::get_blur()) {
        if (s, p) != current {
            hypr::set_blur(s, p);
        }
    }
    let _ = fs::remove_file(paths::blur_restore_file());
}

fn apply_desktop_integration(state: &Shared) {
    let mut st = util::lock(state);
    #[cfg(windows)]
    {
        let s = &st.settings;
        if let Err(e) = crate::win::set_hotkey(&s.hotkey_mods, &s.hotkey_key, s.bind_hotkey) {
            eprintln!("pouch: shortcut: {e}");
        }
        st.bound_combo = Some(st.settings.hotkey_string());
        return;
    }
    #[allow(unreachable_code)]
    if !st.hyprland {
        return;
    }
    if st.settings.override_compositor_blur {
        if let Some((s, p)) = st.original_blur {
            let _ = util::atomic_write(&paths::blur_restore_file(), format!("{s} {p}").as_bytes());
        }
    } else if paths::blur_restore_file().exists() {
        // The override was just switched off: put Hyprland's own blur back.
        restore_blur(&st);
    }
    let errors = hypr::apply(&st.settings, &st.exe);
    for e in errors {
        eprintln!("pouch: hyprland: {e}");
    }
    st.bound_combo = Some(st.settings.hotkey_string());
}

fn handle(req: Request, state: &Shared) -> Response {
    match req {
        Request::Ping => Response::ok(),
        Request::Toggle => {
            if popup_alive() {
                close_popup();
            } else {
                open_popup(state);
            }
            Response::ok()
        }
        Request::Show => {
            if !popup_alive() {
                open_popup(state);
            }
            Response::ok()
        }
        Request::Hide => {
            close_popup();
            Response::ok()
        }
        Request::OpenSettings => {
            open_settings(state);
            Response::ok()
        }
        Request::Reload => {
            util::lock(state).settings = Settings::load();
            apply_desktop_integration(state);
            Response::ok()
        }
        Request::Quit => {
            close_popup();
            let st = util::lock(state);
            if st.hyprland {
                restore_focus_mode();
                restore_blur(&st);
            }
            drop(st);
            let _ = fs::remove_file(paths::socket_path());
            thread::spawn(|| {
                thread::sleep(Duration::from_millis(100));
                std::process::exit(0);
            });
            Response::ok()
        }
        Request::CopyEntry { id, paste } => {
            let entry = History::load().find(&id).cloned();
            let Some(entry) = entry else {
                return Response::err("item no longer exists");
            };
            let Some((mime, data)) = entry.content() else {
                return Response::err("item content is missing");
            };
            if let Err(e) = History::mutate(|h| h.bump_id(&id)) {
                eprintln!("pouch: couldn't update the history: {e}");
            }
            if let Err(e) = clip::set(&mime, data, false) {
                return Response::err(e);
            }
            if paste {
                schedule_paste(state);
            }
            Response::ok()
        }
        Request::CopyRaw { mime, data, secret, add_to_history, paste } => {
            let Ok(bytes) = B64.decode(data.as_bytes()) else {
                return Response::err("bad data");
            };
            let settings = util::lock(state).settings.clone();
            let hash = content_hash(&mime, &bytes);
            if add_to_history && !secret {
                ingest(state, content_from(&mime, bytes.clone()), &settings);
            } else {
                // Keep the watcher from recording it.
                let keep = ignore_for(secret, settings.secret_clear_seconds);
                util::lock(state).ignore.insert(hash.clone(), Instant::now() + keep);
            }
            let sensitive = secret && settings.secret_hide_from_history;
            if let Err(e) = clip::set(&mime, bytes, sensitive) {
                return Response::err(e);
            }
            if secret && settings.secret_clear_seconds > 0 {
                let secs = settings.secret_clear_seconds as u64;
                thread::spawn(move || {
                    thread::sleep(Duration::from_secs(secs));
                    clear_if_current(&hash);
                });
            }
            if paste {
                schedule_paste(state);
            }
            Response::ok()
        }
        Request::ClearIfHash { hash } => {
            clear_if_current(&hash);
            Response::ok()
        }
    }
}

fn on_tray(ev: crate::tray::TrayEvent, state: &Shared) {
    use crate::tray::TrayEvent;
    match ev {
        TrayEvent::Toggle => {
            handle(Request::Toggle, state);
        }
        TrayEvent::Settings => {
            handle(Request::OpenSettings, state);
        }
        TrayEvent::SetPaused(p) => util::lock(state).paused = p,
        TrayEvent::ClearHistory => match History::mutate(|h| h.clear_unpinned()) {
            Ok(removed) => removed.iter().for_each(|e| e.delete_files(false)),
            Err(e) => eprintln!("pouch: couldn't clear the history: {e}"),
        },
        TrayEvent::Quit => {
            handle(Request::Quit, state);
        }
    }
}

fn content_from(mime: &str, bytes: Vec<u8>) -> Content {
    if mime.starts_with("image/") {
        Content::Image { mime: mime.to_string(), data: bytes }
    } else {
        Content::Text(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// How long the watcher must not record content Pouch itself put on the
/// clipboard without asking for it to be recorded. A secret is ignored for as
/// long as it may sit on the clipboard, whether or not it is also hidden from
/// other clipboard managers.
fn ignore_for(secret: bool, clear_seconds: u32) -> Duration {
    match (secret, clear_seconds) {
        (false, _) => Duration::from_secs(5),
        (true, 0) => Duration::from_secs(24 * 3600),
        (true, secs) => Duration::from_secs(secs as u64 + 5),
    }
}

/// Hash used for de-duplication. Text and images use different prefixes.
pub fn content_hash(mime: &str, bytes: &[u8]) -> String {
    if mime.starts_with("image/") {
        util::sha256_hex(bytes)
    } else {
        let mut v = b"t:".to_vec();
        v.extend_from_slice(bytes);
        util::sha256_hex(&v)
    }
}

/// Clear the clipboard if it still holds the content with this hash.
fn clear_if_current(hash: &str) {
    if clip::current_hash().as_deref() == Some(hash) {
        clip::clear();
    }
}

// ---------------------------------------------------------------------------
// Clipboard watcher

fn on_clipboard_change(state: &Shared) {
    let (settings, paused) = {
        let st = util::lock(state);
        (st.settings.clone(), st.paused)
    };
    if paused {
        return;
    }
    let max_bytes = (settings.max_image_mb.max(1.0) * 1024.0 * 1024.0) as u64;
    if let Some(content) = clip::read_current(max_bytes, settings.save_images) {
        ingest(state, content, &settings);
    }
}

fn ingest(state: &Shared, content: Content, settings: &Settings) {
    let (mime, hash) = match &content {
        Content::Text(t) => ("text/plain".to_string(), content_hash("text/plain", t.as_bytes())),
        Content::Image { mime, data } => (mime.clone(), content_hash(mime, data)),
    };
    {
        let mut st = util::lock(state);
        let now = Instant::now();
        st.ignore.retain(|_, exp| *exp > now);
        if st.ignore.contains_key(&hash) {
            return;
        }
    }
    if let Content::Text(t) = &content {
        if t.is_empty() || (settings.ignore_whitespace && t.trim().is_empty()) {
            return;
        }
    }

    // Already known? Just move it to the top.
    match History::mutate(|h| h.bump_hash(&hash)) {
        Ok(true) => return,
        Ok(false) => {}
        Err(e) => {
            eprintln!("pouch: couldn't update the history: {e}");
            return;
        }
    }

    let id = util::new_id();
    let kind = match content {
        Content::Text(text) => EntryKind::Text { text },
        Content::Image { mime: _, data } => {
            let Some((thumb_png, w, h)) = imaging::make_thumbnail(&data) else {
                return;
            };
            let file = format!("{id}.{}", imaging::ext_for_mime(&mime));
            let thumb = format!("{id}.png");
            let img_path = paths::images_dir().join(&file);
            let thumb_path = paths::thumbs_dir().join(&thumb);
            if let Err(e) = util::atomic_write(&img_path, &data)
                .and_then(|()| util::atomic_write(&thumb_path, &thumb_png))
            {
                eprintln!("pouch: couldn't store the image: {e}");
                let _ = fs::remove_file(&img_path);
                return;
            }
            EntryKind::Image {
                file,
                thumb,
                mime: mime.clone(),
                width: w,
                height: h,
                bytes: data.len() as u64,
            }
        }
    };
    let entry = Entry { id, created: util::now_ms(), hash, pinned: false, kind };
    let image_files = (entry.image_path(), entry.thumb_path());
    match History::mutate(|h| {
        h.entries.insert(0, entry);
        h.truncate(settings.max_items)
    }) {
        Ok(dropped) => dropped.iter().for_each(|d| d.delete_files(false)),
        Err(e) => {
            eprintln!("pouch: couldn't save the history: {e}");
            for p in [image_files.0, image_files.1].into_iter().flatten() {
                let _ = fs::remove_file(p);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Windows

fn popup_alive() -> bool {
    util::read_pid(&paths::popup_pid_file()).map(util::pid_alive).unwrap_or(false)
}

fn close_popup() {
    if let Some(pid) = util::read_pid(&paths::popup_pid_file()) {
        if util::pid_alive(pid) {
            util::kill(pid);
        }
    }
    let _ = fs::remove_file(paths::popup_pid_file());
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default)]
pub struct Geometry {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub snapshot: bool,
    /// Windows: `x`/`y` are physical pixels, `w`/`h` logical; this is the
    /// monitor's scale. 0 elsewhere.
    #[serde(default)]
    pub scale: f64,
}

/// The usable part of a monitor (left, top, right, bottom), in the same units
/// as the popup size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

/// Where a `w`x`h` popup goes for `position`, kept inside `area` (with a 12 px
/// margin scaled by `scale`). Shared by the Hyprland and Windows builds.
pub fn place(
    position: PopupPosition,
    w: f64,
    h: f64,
    cursor: (f64, f64),
    area: Area,
    scale: f64,
) -> (f64, f64) {
    let margin = 12.0 * scale;
    let (left, top) = (area.left + margin, area.top + margin);
    let (right, bottom) = (area.right - margin, area.bottom - margin);
    let (x, y) = match position {
        // Centered on the pointer (clamped to the screen below).
        PopupPosition::Cursor => (cursor.0 - w / 2.0, cursor.1 - h / 2.0),
        PopupPosition::Center => ((left + right - w) / 2.0, (top + bottom - h) / 2.0),
        PopupPosition::BottomRight => (right - w, bottom - h),
        PopupPosition::BottomCenter => ((left + right - w) / 2.0, bottom - h),
        PopupPosition::TopRight => (right - w, top),
    };
    (x.clamp(left, (right - w).max(left)).round(), y.clamp(top, (bottom - h).max(top)).round())
}

#[cfg_attr(windows, allow(dead_code))]
fn compute_geometry(settings: &Settings) -> Geometry {
    let (w, h) = (settings.popup_width as f64, settings.popup_height as f64);
    let cursor = hypr::cursor_pos().unwrap_or((0.0, 0.0));
    let mons = hypr::monitors();
    let mon = mons
        .iter()
        .find(|m| cursor.0 >= m.x && cursor.0 < m.x + m.w && cursor.1 >= m.y && cursor.1 < m.y + m.h)
        .or_else(|| mons.iter().find(|m| m.focused))
        .or(mons.first())
        .cloned();
    let Some(m) = mon else {
        return Geometry { x: 0.0, y: 0.0, w, h, snapshot: false, scale: 0.0 };
    };
    let area = Area {
        left: m.x + m.reserved[0],
        top: m.y + m.reserved[1],
        right: m.x + m.w - m.reserved[2],
        bottom: m.y + m.h - m.reserved[3],
    };
    let (x, y) = place(settings.position, w, h, cursor, area, 1.0);
    Geometry { x, y, w, h, snapshot: false, scale: 0.0 }
}

fn open_popup(state: &Shared) {
    let (settings, hyprland, exe) = {
        let mut st = util::lock(state);
        if let Some(t) = st.last_spawn {
            if t.elapsed() < Duration::from_millis(600) {
                return;
            }
        }
        st.last_spawn = Some(Instant::now());
        (st.settings.clone(), st.hyprland, st.exe.clone())
    };

    #[cfg(windows)]
    {
        open_popup_windows(state, &settings, &exe);
        let _ = hyprland;
        return;
    }
    #[allow(unreachable_code)]
    let mut geo = if hyprland {
        compute_geometry(&settings)
    } else {
        Geometry { w: settings.popup_width as f64, h: settings.popup_height as f64, ..Default::default() }
    };

    if hyprland {
        let prev = hypr::active_window()
            .filter(|(_, class)| class != hypr::POPUP_CLASS && class != hypr::SETTINGS_CLASS);
        util::lock(state).prev_window = prev;

        // Snapshot blur: grab the screen area behind where the popup will be.
        if settings.background == BackgroundMode::GlobalBlur && settings.blur_engine == BlurEngine::Snapshot {
            let region = format!("{},{} {}x{}", geo.x, geo.y, geo.w, geo.h);
            let ok = Command::new("grim")
                .args(["-g", &region, "-t", "png", "-l", "0"])
                .arg(paths::snapshot_file())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            geo.snapshot = ok;
        }
    }
    let _ = util::atomic_write(&paths::popup_geometry_file(), &serde_json::to_vec(&geo).unwrap_or_default());

    let cmd = format!("{} ui", hypr::sh_quote(&exe));
    if hyprland {
        let rules = [("move", format!("{} {}", geo.x, geo.y)), ("size", format!("{} {}", geo.w, geo.h))];
        if hypr::exec_with_rules(&cmd, &rules).is_ok() {
            hold_click_to_focus();
            return;
        }
    }
    let _ = Command::new(&exe).arg("ui").stdin(Stdio::null()).stdout(Stdio::null()).spawn();
}

/// Hyprland moves keyboard focus when the pointer merely moves onto another
/// window (`follow_mouse = 1`, and `float_switch_override_focus` when crossing
/// from a floating window to a tiled one). Either would close the popup. While
/// the popup is open, switch to click-to-focus so only a click elsewhere closes
/// it, like Windows, then restore the user's values.
fn hold_click_to_focus() {
    let (Some(follow), Some(float_switch)) =
        (hypr::get_int("input:follow_mouse"), hypr::get_int("input:float_switch_override_focus"))
    else {
        return;
    };
    if paths::follow_mouse_file().exists() {
        return; // already held by an earlier popup; that thread restores
    }
    let new_follow = if follow == 1 { 2 } else { follow };
    if new_follow == follow && float_switch == 0 {
        return;
    }
    let _ = util::atomic_write(&paths::follow_mouse_file(), format!("{follow} {float_switch}").as_bytes());
    hypr::set_focus_mode(new_follow, 0);
    thread::spawn(move || {
        let start = Instant::now();
        while !popup_alive() && start.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(40));
        }
        while popup_alive() {
            thread::sleep(Duration::from_millis(80));
        }
        restore_focus_mode();
    });
}

/// Put back the focus options saved by `hold_click_to_focus` (also used at
/// startup in case a previous run died while the popup was open).
fn restore_focus_mode() {
    let path = paths::follow_mouse_file();
    let Ok(text) = fs::read_to_string(&path) else { return };
    let mut parts = text.split_whitespace().filter_map(|p| p.parse::<i64>().ok());
    if let Some(follow) = parts.next() {
        let float_switch = parts.next().unwrap_or(1);
        hypr::set_focus_mode(follow, float_switch);
    }
    let _ = fs::remove_file(path);
}

#[cfg(windows)]
fn open_popup_windows(state: &Shared, settings: &Settings, exe: &str) {
    use std::os::windows::process::CommandExt;
    let fg = crate::win::foreground_window();
    util::lock(state).prev_window = (fg != 0).then(|| (fg.to_string(), String::new()));

    let mut geo = crate::win::popup_geometry(settings);
    if settings.background == BackgroundMode::GlobalBlur && settings.blur_engine == BlurEngine::Snapshot {
        let (pw, ph) = ((geo.w * geo.scale).round() as i32, (geo.h * geo.scale).round() as i32);
        if let Some(img) = crate::win::capture(geo.x as i32, geo.y as i32, pw, ph) {
            geo.snapshot = img.save(paths::snapshot_file()).is_ok();
        }
    }
    let _ = util::atomic_write(&paths::popup_geometry_file(), &serde_json::to_vec(&geo).unwrap_or_default());
    crate::win::allow_foreground();
    let _ = Command::new(exe)
        .arg("ui")
        .creation_flags(crate::win::DETACHED)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn open_settings(state: &Shared) {
    close_popup();
    let (hyprland, exe) = {
        let st = util::lock(state);
        (st.hyprland, st.exe.clone())
    };
    if let Some(pid) = util::read_pid(&paths::settings_pid_file()) {
        if util::pid_alive(pid) {
            if hyprland {
                hypr::focus_class(hypr::SETTINGS_CLASS);
            }
            #[cfg(windows)]
            crate::win::focus_process_window(pid as u32);
            return;
        }
    }
    #[cfg(windows)]
    crate::win::allow_foreground();
    let mut cmd = Command::new(&exe);
    cmd.arg("settings-ui").stdin(Stdio::null()).stdout(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(crate::win::DETACHED);
    }
    let _ = cmd.spawn();
}

/// Press Ctrl+V (Ctrl+Shift+V in terminals) in the window that had focus
/// before the popup, once the popup is gone.
fn schedule_paste(state: &Shared) {
    let (prev, settings, hyprland) = {
        let st = util::lock(state);
        (st.prev_window.clone(), st.settings.clone(), st.hyprland)
    };
    let Some((addr, class)) = prev else { return };
    #[cfg(windows)]
    {
        let _ = (hyprland, class, settings);
        thread::spawn(move || {
            let start = Instant::now();
            while popup_alive() && start.elapsed() < Duration::from_millis(1500) {
                thread::sleep(Duration::from_millis(20));
            }
            thread::sleep(Duration::from_millis(60));
            if let Ok(hwnd) = addr.parse::<isize>() {
                if crate::win::foreground_window() != hwnd {
                    crate::win::force_foreground(hwnd);
                    thread::sleep(Duration::from_millis(50));
                }
            }
            crate::win::send_paste();
        });
        return;
    }
    #[allow(unreachable_code)]
    if !hyprland {
        return;
    }
    thread::spawn(move || {
        let start = Instant::now();
        while popup_alive() && start.elapsed() < Duration::from_millis(1500) {
            thread::sleep(Duration::from_millis(20));
        }
        thread::sleep(Duration::from_millis(90));
        let mods = if settings.is_terminal(&class) { "CTRL SHIFT" } else { "CTRL" };
        if let Err(e) = hypr::send_shortcut(mods, "V", &addr) {
            eprintln!("pouch: paste failed: {e}");
        }
    });
}

/// Start the daemon in the background (used when `pouch toggle` finds none).
#[cfg(windows)]
pub fn spawn_detached() {
    use std::os::windows::process::CommandExt;
    let _ = Command::new(util::exe_path())
        .arg("daemon")
        .creation_flags(crate::win::DETACHED)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Start the daemon in the background (used when `pouch toggle` finds none),
/// in its own session so closing the terminal doesn't take it down.
#[cfg(unix)]
pub fn spawn_detached() {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new(util::exe_path());
    cmd.arg("daemon").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // SAFETY: setsid(2) is async-signal-safe and touches no memory, so it is
    // sound to call between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let _ = cmd.spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area { left: 0.0, top: 30.0, right: 1920.0, bottom: 1080.0 };

    #[test]
    fn placement_stays_on_screen() {
        // Centered on the pointer...
        assert_eq!(place(PopupPosition::Cursor, 360.0, 470.0, (960.0, 540.0), SCREEN, 1.0), (780.0, 305.0));
        // ...but pushed back inside the margins near an edge.
        assert_eq!(place(PopupPosition::Cursor, 360.0, 470.0, (5.0, 5.0), SCREEN, 1.0), (12.0, 42.0));
        assert_eq!(
            place(PopupPosition::Cursor, 360.0, 470.0, (1919.0, 1079.0), SCREEN, 1.0),
            (1548.0, 598.0)
        );
        assert_eq!(place(PopupPosition::BottomRight, 360.0, 470.0, (0.0, 0.0), SCREEN, 1.0), (1548.0, 598.0));
        assert_eq!(place(PopupPosition::TopRight, 360.0, 470.0, (0.0, 0.0), SCREEN, 1.0), (1548.0, 42.0));
        assert_eq!(place(PopupPosition::Center, 360.0, 470.0, (0.0, 0.0), SCREEN, 1.0), (780.0, 320.0));
        assert_eq!(place(PopupPosition::BottomCenter, 360.0, 470.0, (0.0, 0.0), SCREEN, 1.0), (780.0, 598.0));
    }

    #[test]
    fn placement_scales_the_margin_and_survives_tiny_screens() {
        assert_eq!(place(PopupPosition::TopRight, 100.0, 100.0, (0.0, 0.0), SCREEN, 2.0), (1796.0, 54.0));
        let tiny = Area { left: 0.0, top: 0.0, right: 200.0, bottom: 200.0 };
        assert_eq!(place(PopupPosition::BottomRight, 360.0, 470.0, (0.0, 0.0), tiny, 1.0), (12.0, 12.0));
    }

    #[test]
    fn secrets_are_never_recorded_while_on_the_clipboard() {
        assert_eq!(ignore_for(false, 30), Duration::from_secs(5));
        assert!(ignore_for(true, 30) > Duration::from_secs(30), "outlives the auto-clear");
        assert!(ignore_for(true, 0) >= Duration::from_secs(3600), "no auto-clear: ignored for a long time");
    }

    #[test]
    fn text_and_image_hashes_never_collide() {
        assert_ne!(content_hash("text/plain", b"abc"), content_hash("image/png", b"abc"));
        assert_eq!(content_hash("text/plain", b"abc"), content_hash("text/plain;charset=utf-8", b"abc"));
    }
}
