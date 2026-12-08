//! Win32 helpers for the Windows build: processes, focus, the popup's
//! placement, screen capture (snapshot blur), acrylic, the activation hotkey
//! and autostart.

#![allow(clippy::missing_safety_doc)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW,
    MonitorFromPoint, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT,
    DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTONEAREST, SRCCOPY,
};
use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, GetExitCodeProcess, OpenProcess,
    QueryFullProcessImageNameW, TerminateProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    MDT_EFFECTIVE_DPI,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, CallNextHookEx, DispatchMessageW, EnumWindows,
    GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, SetForegroundWindow, SetWindowPos, SetWindowsHookExW, ShowWindow,
    TranslateMessage, ASFW_ANY, HC_ACTION, HWND_TOPMOST, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG,
    SWP_NOACTIVATE, SW_RESTORE, SW_SHOWNORMAL, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::config::{PopupPosition, Settings};
use crate::daemon::Geometry;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Called first thing in `main`: real pixel coordinates everywhere, and
/// console output for CLI commands started from a terminal.
pub fn init_process() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

// ---------------------------------------------------------------------------
// Processes

/// Flags for child processes: no console window, not tied to ours.
pub const DETACHED: u32 = 0x0000_0008 /* DETACHED_PROCESS */ | 0x0000_0200 /* CREATE_NEW_PROCESS_GROUP */;

pub fn process_is_pouch(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code = 0u32;
        let alive = GetExitCodeProcess(h, &mut code) != 0 && code == 259; // STILL_ACTIVE
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let named = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0
            && String::from_utf16_lossy(&buf[..len as usize]).to_lowercase().contains("pouch");
        CloseHandle(h);
        alive && named
    }
}

pub fn terminate(pid: u32) {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !h.is_null() {
            TerminateProcess(h, 0);
            CloseHandle(h);
        }
    }
}

pub fn shell_open(target: &str) {
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            wide("open").as_ptr(),
            wide(target).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Let the window we are about to start take the foreground.
pub fn allow_foreground() {
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
}

// ---------------------------------------------------------------------------
// Focus

pub fn foreground_window() -> isize {
    unsafe { GetForegroundWindow() as isize }
}

/// Bring a window to the front even when Windows' focus-stealing prevention
/// would refuse a plain `SetForegroundWindow`.
pub fn force_foreground(hwnd: isize) {
    let hwnd = hwnd as HWND;
    if hwnd.is_null() {
        return;
    }
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        if fg == hwnd {
            return;
        }
        let fg_thread = GetWindowThreadProcessId(fg, std::ptr::null_mut());
        let me = GetCurrentThreadId();
        let attached = fg_thread != 0 && fg_thread != me && AttachThreadInput(me, fg_thread, 1) != 0;
        BringWindowToTop(hwnd);
        SetForegroundWindow(hwnd);
        if attached {
            AttachThreadInput(me, fg_thread, 0);
        }
    }
}

/// Front the visible top-level window of a process (the Settings window).
pub fn focus_process_window(pid: u32) {
    struct Find {
        pid: u32,
        hwnd: HWND,
    }
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> windows_sys::core::BOOL {
        let f = &mut *(lp as *mut Find);
        let mut owner = 0u32;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if owner == f.pid && IsWindowVisible(hwnd) != 0 {
            f.hwnd = hwnd;
            return 0;
        }
        1
    }
    let mut f = Find { pid, hwnd: std::ptr::null_mut() };
    unsafe {
        EnumWindows(Some(each), &mut f as *mut Find as LPARAM);
    }
    if !f.hwnd.is_null() {
        force_foreground(f.hwnd as isize);
    }
}

/// Press Ctrl+V in whatever has focus.
pub fn send_paste() {
    fn key(vk: u16, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }
    let inputs = [
        key(VK_CONTROL, false),
        key(b'V' as u16, false),
        key(b'V' as u16, true),
        key(VK_CONTROL, true),
    ];
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

// ---------------------------------------------------------------------------
// Popup placement

/// Where the popup goes, in physical pixels (`x`, `y`), with its logical size
/// (`w`, `h`) and the monitor's scale.
pub fn popup_geometry(settings: &Settings) -> Geometry {
    unsafe {
        let mut cur = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cur);
        let mon = MonitorFromPoint(cur, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &mut info);
        let (mut dx, mut dy) = (96u32, 96u32);
        GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let scale = (dx.max(96) as f64) / 96.0;

        let (w, h) = (settings.popup_width as f64, settings.popup_height as f64);
        let (pw, ph) = (w * scale, h * scale);
        let work = info.rcWork;
        let margin = 12.0 * scale;
        let left = work.left as f64 + margin;
        let top = work.top as f64 + margin;
        let right = work.right as f64 - margin;
        let bottom = work.bottom as f64 - margin;
        let (cx, cy) = (cur.x as f64, cur.y as f64);
        let (mut x, mut y) = match settings.position {
            PopupPosition::Cursor => (cx - pw / 2.0, cy - ph / 2.0),
            PopupPosition::Center => ((left + right - pw) / 2.0, (top + bottom - ph) / 2.0),
            PopupPosition::BottomRight => (right - pw, bottom - ph),
            PopupPosition::BottomCenter => ((left + right - pw) / 2.0, bottom - ph),
            PopupPosition::TopRight => (right - pw, top),
        };
        x = x.clamp(left, (right - pw).max(left));
        y = y.clamp(top, (bottom - ph).max(top));
        Geometry { x: x.round(), y: y.round(), w, h, snapshot: false, scale }
    }
}

/// Move/size a window to the popup geometry (physical pixels), topmost.
pub fn place_window(hwnd: isize, geo: &Geometry) {
    let scale = if geo.scale > 0.0 { geo.scale } else { 1.0 };
    unsafe {
        SetWindowPos(
            hwnd as HWND,
            HWND_TOPMOST,
            geo.x as i32,
            geo.y as i32,
            (geo.w * scale).round() as i32,
            (geo.h * scale).round() as i32,
            SWP_NOACTIVATE,
        );
    }
}

/// Screen pixels in a rectangle (physical pixels), for the snapshot blur.
pub fn capture(x: i32, y: i32, w: i32, h: i32) -> Option<image::RgbaImage> {
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return None;
        }
        let mem = CreateCompatibleDC(screen);
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        let mut out = None;
        if !bmp.is_null() && !bits.is_null() {
            let old = SelectObject(mem, bmp);
            if BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT) != 0 {
                let bgra = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
                let rgba: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
                out = image::RgbaImage::from_raw(w as u32, h as u32, rgba);
            }
            SelectObject(mem, old);
            DeleteObject(bmp);
        }
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);
        out
    }
}

/// Windows 11 rounded corners, plus the acrylic backdrop when `acrylic`.
/// Returns false if the system has no acrylic backdrop (Windows 10).
pub fn style_popup(hwnd: isize, dark: bool, acrylic: bool) -> bool {
    let hwnd = hwnd as HWND;
    unsafe {
        let round: i32 = 2; // DWMWCP_ROUND
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, &round as *const i32 as _, 4);
        let dark_mode: i32 = dark as i32;
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &dark_mode as *const i32 as _, 4);
        if !acrylic {
            return true;
        }
        let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        DwmExtendFrameIntoClientArea(hwnd, &margins);
        let backdrop: i32 = 3; // DWMSBT_TRANSIENTWINDOW (acrylic)
        DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE as u32, &backdrop as *const i32 as _, 4) >= 0
    }
}

pub fn window_handle(frame: &eframe::Frame) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match frame.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Activation hotkey: a low-level keyboard hook, so Pouch can take Win+V from
// Windows' own clipboard history (RegisterHotKey can't).

struct Hotkey {
    win: bool,
    ctrl: bool,
    alt: bool,
    shift: bool,
    vk: u32,
}

static HOTKEY: Mutex<Option<Hotkey>> = Mutex::new(None);
static HOTKEY_TX: OnceLock<Mutex<Sender<()>>> = OnceLock::new();
/// Virtual key whose key-up we must also swallow (0 = none).
static SWALLOW_UP: AtomicU32 = AtomicU32::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);

pub fn key_vk(name: &str) -> Option<u32> {
    let up = name.to_uppercase();
    if up.len() == 1 {
        let c = up.as_bytes()[0];
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            return Some(c as u32);
        }
    }
    if let Some(n) = up.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x70 + n - 1);
        }
    }
    Some(match up.as_str() {
        "SPACE" => 0x20,
        "INSERT" => 0x2D,
        "GRAVE" => 0xC0,
        "PERIOD" => 0xBE,
        "COMMA" => 0xBC,
        "SEMICOLON" => 0xBA,
        "SLASH" => 0xBF,
        "BACKSLASH" => 0xDC,
        "TAB" => 0x09,
        "HOME" => 0x24,
        "END" => 0x23,
        _ => return None,
    })
}

/// Set (or clear, with `None`) the shortcut the hook reacts to.
pub fn set_hotkey(mods: &[String], key: &str, enabled: bool) -> Result<(), String> {
    let mut slot = HOTKEY.lock().unwrap();
    if !enabled {
        *slot = None;
        return Ok(());
    }
    let vk = key_vk(key).ok_or_else(|| format!("unsupported key {key}"))?;
    let has = |m: &[&str]| mods.iter().any(|x| m.contains(&x.to_uppercase().as_str()));
    let hk = Hotkey {
        win: has(&["SUPER", "WIN", "META"]),
        ctrl: has(&["CTRL", "CONTROL"]),
        alt: has(&["ALT"]),
        shift: has(&["SHIFT"]),
        vk,
    };
    if !(hk.win || hk.ctrl || hk.alt) {
        return Err("the shortcut needs Win, Ctrl or Alt".into());
    }
    *slot = Some(hk);
    Ok(())
}

fn down(vk: u16) -> bool {
    unsafe { (GetAsyncKeyState(vk as i32) as u16) & 0x8000 != 0 }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        if kb.flags & LLKHF_INJECTED == 0 {
            let msg = wparam as u32;
            if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                if SWALLOW_UP.load(Ordering::SeqCst) == kb.vkCode {
                    return 1; // auto-repeat of the shortcut key
                }
                let fire = HOTKEY.lock().ok().is_some_and(|hk| {
                    hk.as_ref().is_some_and(|hk| {
                        hk.vk == kb.vkCode
                            && hk.win == (down(VK_LWIN) || down(VK_RWIN))
                            && hk.ctrl == down(VK_CONTROL)
                            && hk.alt == down(VK_MENU)
                            && hk.shift == down(VK_SHIFT)
                    })
                });
                if fire {
                    SWALLOW_UP.store(kb.vkCode, Ordering::SeqCst);
                    if down(VK_LWIN) || down(VK_RWIN) {
                        // A lone Win release opens Start; a dummy key press in
                        // between stops that.
                        tap_dummy_key();
                    }
                    if let Some(tx) = HOTKEY_TX.get() {
                        let _ = tx.lock().unwrap().send(());
                    }
                    return 1;
                }
            } else if (msg == WM_KEYUP || msg == WM_SYSKEYUP)
                && SWALLOW_UP.load(Ordering::SeqCst) == kb.vkCode
            {
                SWALLOW_UP.store(0, Ordering::SeqCst);
                return 1;
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

fn tap_dummy_key() {
    let key = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0xE8, // unassigned
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [key(false), key(true)];
    unsafe {
        SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

/// Install the keyboard hook on its own thread; `tx` gets a message each time
/// the shortcut is pressed.
pub fn spawn_hotkey_listener(tx: Sender<()>) {
    if HOOKED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = HOTKEY_TX.set(Mutex::new(tx));
    std::thread::spawn(|| unsafe {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), GetModuleHandleW(std::ptr::null()), 0);
        if hook.is_null() {
            eprintln!("pouch: couldn't install the keyboard hook");
            return;
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

// ---------------------------------------------------------------------------
// Autostart: HKCU\Software\Microsoft\Windows\CurrentVersion\Run

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "Pouch Clipboard";

pub fn autostart_enabled() -> bool {
    let mut size = 0u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide(RUN_VALUE).as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        ) == 0
    }
}

pub fn set_autostart(on: bool, exe: &str) -> Result<(), String> {
    let status = unsafe {
        if on {
            let cmd = wide(&format!("\"{exe}\" daemon"));
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide(RUN_KEY).as_ptr(),
                wide(RUN_VALUE).as_ptr(),
                REG_SZ,
                cmd.as_ptr() as *const c_void,
                (cmd.len() * 2) as u32,
            )
        } else {
            let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(RUN_VALUE).as_ptr());
            if r == 2 { 0 } else { r } // ERROR_FILE_NOT_FOUND: already off
        }
    };
    if status == 0 {
        Ok(())
    } else {
        Err(format!("registry error {status}"))
    }
}

#[allow(dead_code)]
fn _rect(_: RECT) {}
