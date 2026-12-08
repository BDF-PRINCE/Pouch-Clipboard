//! The background service: watches the clipboard, owns what Pouch copies,
//! registers the Hyprland bind/rules and opens the popup and settings windows.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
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
    /// Window that had focus before the popup opened (address, class).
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
    let sock = paths::socket_path();
    let _ = fs::remove_file(&sock);
    let listener = match UnixListener::bind(&sock) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("pouch: cannot listen on {}: {e}", sock.display());
            std::process::exit(1);
        }
    };
    let _ = fs::set_permissions(&sock, fs::Permissions::from_mode(0o600));

    let hyprland = hypr::available();
    let state: Shared = Arc::new(Mutex::new(State {
        settings: Settings::load(),
        hyprland,
        exe: util::exe_path(),
        prev_window: None,
        last_spawn: None,
        bound_combo: None,
        original_blur: if hyprland { hypr::get_blur() } else { None },
        ignore: HashMap::new(),
        paused: false,
    }));

    // If a previous run died while the popup was open, put focus-follows-mouse back.
    if hyprland {
        restore_focus_mode();
    }

    apply_desktop_integration(&state);
    eprintln!(
        "pouch: daemon started ({}), shortcut {}",
        if hyprland { "Hyprland" } else { "generic Wayland" },
        state.lock().unwrap().settings.hotkey_string()
    );

    {
        let st = state.clone();
        thread::spawn(move || watch_clipboard(st));
    }
    if hyprland {
        let st = state.clone();
        thread::spawn(move || hypr::watch_config_reloads(|| apply_desktop_integration(&st)));
    }
    {
        let st = state.clone();
        crate::tray::spawn(move |ev| on_tray(ev, &st));
    }

    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let st = state.clone();
        thread::spawn(move || handle_client(stream, st));
    }
}

fn apply_desktop_integration(state: &Shared) {
    let mut st = state.lock().unwrap();
    if !st.hyprland {
        return;
    }
    // Restore Hyprland's own blur if the override was just switched off.
    if !st.settings.override_compositor_blur {
        if let (Some((s, p)), Some((cs, cp))) = (st.original_blur, hypr::get_blur()) {
            if (s, p) != (cs, cp) && st.bound_combo.is_some() {
                hypr::set_blur(s, p);
            }
        }
    }
    let errors = hypr::apply(&st.settings, &st.exe, st.bound_combo.as_deref());
    for e in errors {
        eprintln!("pouch: hyprland: {e}");
    }
    st.bound_combo = Some(st.settings.hotkey_string());
}

fn handle_client(stream: UnixStream, state: Shared) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let resp = match serde_json::from_str::<Request>(&line) {
        Ok(req) => handle(req, &state),
        Err(e) => Response::err(format!("bad request: {e}")),
    };
    let mut out = serde_json::to_string(&resp).unwrap_or_else(|_| "{\"ok\":false}".into());
    out.push('\n');
    let mut stream = stream;
    let _ = stream.write_all(out.as_bytes());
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
            state.lock().unwrap().settings = Settings::load();
            apply_desktop_integration(state);
            Response::ok()
        }
        Request::Quit => {
            close_popup();
            restore_focus_mode();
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
            History::mutate(|h| h.bump_id(&id));
            if let Err(e) = clip::set(&mime, data, false) {
                return Response::err(e);
            }
            if paste {
                schedule_paste(state);
            }
            Response::ok()
        }
        Request::CopyRaw {
            mime,
            data,
            secret,
            add_to_history,
            paste,
        } => {
            let Ok(bytes) = B64.decode(data.as_bytes()) else {
                return Response::err("bad data");
            };
            let settings = state.lock().unwrap().settings.clone();
            let hash = content_hash(&mime, &bytes);
            if add_to_history && !secret {
                ingest(state, content_from(&mime, bytes.clone()), &settings);
            } else if !secret {
                state
                    .lock()
                    .unwrap()
                    .ignore
                    .insert(hash.clone(), Instant::now() + Duration::from_secs(5));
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
        TrayEvent::SetPaused(p) => state.lock().unwrap().paused = p,
        TrayEvent::ClearHistory => {
            let removed = History::mutate(|h| std::mem::take(&mut h.entries));
            for e in removed {
                e.delete_files(false);
            }
        }
        TrayEvent::Quit => {
            handle(Request::Quit, state);
        }
    }
}

fn content_from(mime: &str, bytes: Vec<u8>) -> Content {
    if mime.starts_with("image/") {
        Content::Image {
            mime: mime.to_string(),
            data: bytes,
        }
    } else {
        Content::Text(String::from_utf8_lossy(&bytes).into_owned())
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
    let Ok(types) = clip::mime_types() else { return };
    let mime = if types.iter().any(|t| t.starts_with("text/") || t == "UTF8_STRING") {
        "text/plain"
    } else if let Some(t) = types.iter().find(|t| t.starts_with("image/")) {
        t.as_str()
    } else {
        return;
    };
    let read = wl_clipboard_rs::paste::get_contents(
        wl_clipboard_rs::paste::ClipboardType::Regular,
        wl_clipboard_rs::paste::Seat::Unspecified,
        wl_clipboard_rs::paste::MimeType::Specific(mime),
    );
    if let Ok((mut pipe, _)) = read {
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut pipe, &mut buf);
        let mime_for_hash = if mime.starts_with("image/") { mime } else { "text/plain" };
        if content_hash(mime_for_hash, &buf) == hash {
            clip::clear();
        }
    }
}

// ---------------------------------------------------------------------------
// Clipboard watcher

fn watch_clipboard(state: Shared) {
    loop {
        let child = Command::new("wl-paste")
            .args(["--watch", "echo", "changed"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        match child {
            Ok(mut child) => {
                if let Some(out) = child.stdout.take() {
                    for line in BufReader::new(out).lines() {
                        if line.is_err() {
                            break;
                        }
                        on_clipboard_change(&state);
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
            }
            Err(e) => {
                eprintln!("pouch: cannot run wl-paste (install wl-clipboard): {e}");
                thread::sleep(Duration::from_secs(30));
            }
        }
        thread::sleep(Duration::from_secs(1));
    }
}

fn on_clipboard_change(state: &Shared) {
    let (settings, paused) = {
        let st = state.lock().unwrap();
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
        let mut st = state.lock().unwrap();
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
    if History::mutate(|h| h.bump_hash(&hash)) {
        return;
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
            if util::atomic_write(&img_path, &data).is_err()
                || util::atomic_write(&thumb_path, &thumb_png).is_err()
            {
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
    let entry = Entry {
        id,
        created: util::now_ms(),
        hash,
        kind,
    };
    let dropped = History::mutate(|h| {
        h.entries.insert(0, entry);
        h.truncate(settings.max_items)
    });
    for d in dropped {
        d.delete_files(false);
    }
}

// ---------------------------------------------------------------------------
// Windows

fn popup_alive() -> bool {
    util::read_pid(&paths::popup_pid_file())
        .map(util::pid_alive)
        .unwrap_or(false)
}

fn close_popup() {
    if let Some(pid) = util::read_pid(&paths::popup_pid_file()) {
        if util::pid_alive(pid) {
            unsafe {
                libc::kill(pid, libc::SIGTERM);
            }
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
}

fn compute_geometry(settings: &Settings) -> Geometry {
    let (w, h) = (settings.popup_width as f64, settings.popup_height as f64);
    let cursor = hypr::cursor_pos().unwrap_or((0.0, 0.0));
    let mons = hypr::monitors();
    let mon = mons
        .iter()
        .find(|m| {
            cursor.0 >= m.x && cursor.0 < m.x + m.w && cursor.1 >= m.y && cursor.1 < m.y + m.h
        })
        .or_else(|| mons.iter().find(|m| m.focused))
        .or(mons.first())
        .cloned();
    let Some(m) = mon else {
        return Geometry { x: 0.0, y: 0.0, w, h, snapshot: false };
    };
    let margin = 12.0;
    let left = m.x + m.reserved[0] + margin;
    let top = m.y + m.reserved[1] + margin;
    let right = m.x + m.w - m.reserved[2] - margin;
    let bottom = m.y + m.h - m.reserved[3] - margin;

    let (mut x, mut y) = match settings.position {
        // Centered on the pointer (clamped to the screen below).
        PopupPosition::Cursor => (cursor.0 - w / 2.0, cursor.1 - h / 2.0),
        PopupPosition::Center => ((left + right - w) / 2.0, (top + bottom - h) / 2.0),
        PopupPosition::BottomRight => (right - w, bottom - h),
        PopupPosition::BottomCenter => ((left + right - w) / 2.0, bottom - h),
        PopupPosition::TopRight => (right - w, top),
    };
    x = x.clamp(left, (right - w).max(left));
    y = y.clamp(top, (bottom - h).max(top));
    Geometry {
        x: x.round(),
        y: y.round(),
        w,
        h,
        snapshot: false,
    }
}

fn open_popup(state: &Shared) {
    let (settings, hyprland, exe) = {
        let mut st = state.lock().unwrap();
        if let Some(t) = st.last_spawn {
            if t.elapsed() < Duration::from_millis(600) {
                return;
            }
        }
        st.last_spawn = Some(Instant::now());
        (st.settings.clone(), st.hyprland, st.exe.clone())
    };

    let mut geo = if hyprland {
        compute_geometry(&settings)
    } else {
        Geometry { w: settings.popup_width as f64, h: settings.popup_height as f64, ..Default::default() }
    };

    if hyprland {
        let prev = hypr::active_window()
            .filter(|(_, class)| class != hypr::POPUP_CLASS && class != hypr::SETTINGS_CLASS);
        state.lock().unwrap().prev_window = prev;

        // Snapshot blur: grab the screen area behind where the popup will be.
        if settings.background == BackgroundMode::GlobalBlur
            && settings.blur_engine == BlurEngine::Snapshot
        {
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
    let _ = util::atomic_write(
        &paths::popup_geometry_file(),
        &serde_json::to_vec(&geo).unwrap_or_default(),
    );

    let cmd = format!("{} ui", hypr::sh_quote(&exe));
    if hyprland {
        let rules = [
            ("move", format!("{} {}", geo.x, geo.y)),
            ("size", format!("{} {}", geo.w, geo.h)),
        ];
        if hypr::exec_with_rules(&cmd, &rules).is_ok() {
            hold_click_to_focus();
            return;
        }
    }
    let _ = Command::new(&exe)
        .arg("ui")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn();
}

/// Hyprland moves keyboard focus when the pointer merely moves onto another
/// window (`follow_mouse = 1`, and `float_switch_override_focus` when crossing
/// from a floating window to a tiled one). Either would close the popup. While
/// the popup is open, switch to click-to-focus so only a click elsewhere closes
/// it, like Windows, then restore the user's values.
fn hold_click_to_focus() {
    let (Some(follow), Some(float_switch)) = (
        hypr::get_int("input:follow_mouse"),
        hypr::get_int("input:float_switch_override_focus"),
    ) else {
        return;
    };
    if paths::follow_mouse_file().exists() {
        return; // already held by an earlier popup; that thread restores
    }
    let new_follow = if follow == 1 { 2 } else { follow };
    if new_follow == follow && float_switch == 0 {
        return;
    }
    let _ = util::atomic_write(
        &paths::follow_mouse_file(),
        format!("{follow} {float_switch}").as_bytes(),
    );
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

fn open_settings(state: &Shared) {
    close_popup();
    let (hyprland, exe) = {
        let st = state.lock().unwrap();
        (st.hyprland, st.exe.clone())
    };
    if let Some(pid) = util::read_pid(&paths::settings_pid_file()) {
        if util::pid_alive(pid) {
            if hyprland {
                hypr::focus_class(hypr::SETTINGS_CLASS);
            }
            return;
        }
    }
    let _ = Command::new(&exe)
        .arg("settings-ui")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn();
}

/// Press Ctrl+V (Ctrl+Shift+V in terminals) in the window that had focus
/// before the popup, once the popup is gone.
fn schedule_paste(state: &Shared) {
    let (prev, settings, hyprland) = {
        let st = state.lock().unwrap();
        (st.prev_window.clone(), st.settings.clone(), st.hyprland)
    };
    let Some((addr, class)) = prev else { return };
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
pub fn spawn_detached() {
    let exe = util::exe_path();
    unsafe {
        let _ = Command::new(exe)
            .arg("daemon")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .pre_exec_setsid()
            .spawn();
    }
}

trait PreExecSetsid {
    unsafe fn pre_exec_setsid(&mut self) -> &mut Self;
}

impl PreExecSetsid for Command {
    unsafe fn pre_exec_setsid(&mut self) -> &mut Self {
        use std::os::unix::process::CommandExt;
        self.pre_exec(|| {
            libc::setsid();
            Ok(())
        })
    }
}
