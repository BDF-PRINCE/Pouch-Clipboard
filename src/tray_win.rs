//! Notification-area (tray) icon for Windows, with the same menu as on Linux.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, GetDC, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, PostMessageW, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenu, TranslateMessage, HICON, ICONINFO,
    MF_CHECKED, MF_SEPARATOR, MF_STRING, MSG, SM_CXSMICON, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    WM_APP, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};

use crate::store::{History, Vault};
use crate::win::wide;

pub enum TrayEvent {
    Toggle,
    Settings,
    SetPaused(bool),
    ClearHistory,
    Quit,
}

type Callback = Box<dyn Fn(TrayEvent) + Send + Sync>;

static CB: OnceLock<Callback> = OnceLock::new();
static PAUSED: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static LAST_TIP: AtomicU64 = AtomicU64::new(0);

const WM_TRAY: u32 = WM_APP + 1;
const ID_OPEN: usize = 1;
const ID_SETTINGS: usize = 2;
const ID_PAUSE: usize = 3;
const ID_CLEAR: usize = 4;
const ID_QUIT: usize = 5;

pub fn spawn(cb: impl Fn(TrayEvent) + Send + Sync + 'static) {
    if CB.set(Box::new(cb)).is_err() {
        return;
    }
    std::thread::spawn(|| unsafe { run() });
}

fn emit(ev: TrayEvent) {
    if let Some(cb) = CB.get() {
        cb(ev);
    }
}

unsafe fn run() {
    let hinst = GetModuleHandleW(std::ptr::null());
    let class = wide("PouchTrayWindow");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: hinst,
        lpszClassName: class.as_ptr(),
        ..std::mem::zeroed()
    };
    RegisterClassW(&wc);
    let hwnd = CreateWindowExW(
        0,
        class.as_ptr(),
        wide("Pouch Clipboard").as_ptr(),
        0,
        0,
        0,
        0,
        0,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        hinst,
        std::ptr::null(),
    );
    if hwnd.is_null() {
        eprintln!("pouch: no tray window");
        return;
    }
    TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::SeqCst);
    notify(hwnd, NIM_ADD);

    let mut msg: MSG = std::mem::zeroed();
    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

fn light_taskbar() -> bool {
    let mut value = 0u32;
    let mut size = 4u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").as_ptr(),
            wide("SystemUsesLightTheme").as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut value as *mut u32 as _,
            &mut size,
        ) == 0
            && value == 1
    }
}

unsafe fn make_icon(paused: bool) -> HICON {
    let size = GetSystemMetrics(SM_CXSMICON).clamp(16, 64) as u32;
    let color = if paused {
        [138, 138, 138]
    } else if light_taskbar() {
        [28, 28, 28]
    } else {
        [240, 240, 240]
    };
    let img = crate::brand::glyph(size, color, 0.02).unwrap_or_else(|| image::RgbaImage::new(size, size));

    let mut bmi: BITMAPINFO = std::mem::zeroed();
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: size as i32,
        biHeight: -(size as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..std::mem::zeroed()
    };
    let dc = GetDC(std::ptr::null_mut());
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let color_bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
    ReleaseDC(std::ptr::null_mut(), dc);
    if color_bmp.is_null() || bits.is_null() {
        return std::ptr::null_mut();
    }
    let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
    for (d, p) in dst.as_chunks_mut::<4>().0.iter_mut().zip(img.pixels()) {
        *d = [p.0[2], p.0[1], p.0[0], p.0[3]];
    }
    let mask_bits = vec![0u8; (size.div_ceil(16) * 2 * size) as usize];
    let mask = CreateBitmap(size as i32, size as i32, 1, 1, mask_bits.as_ptr() as _);
    let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color_bmp };
    let icon = CreateIconIndirect(&info);
    DeleteObject(color_bmp);
    DeleteObject(mask);
    icon
}

unsafe fn notify(hwnd: HWND, op: u32) {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    if op != NIM_DELETE {
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = make_icon(PAUSED.load(Ordering::SeqCst));
        let tip = tooltip();
        for (d, s) in nid.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
            *d = s;
        }
    }
    Shell_NotifyIconW(op, &nid);
    if !nid.hIcon.is_null() {
        DestroyIcon(nid.hIcon);
    }
}

fn tooltip() -> String {
    let items = History::load().entries.len();
    let secrets = Vault::load().secrets.len();
    let state = if PAUSED.load(Ordering::SeqCst) { " · paused" } else { "" };
    format!("Pouch Clipboard\n{items} items · {secrets} secrets{state}")
}

unsafe fn show_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    let paused = PAUSED.load(Ordering::SeqCst);
    AppendMenuW(menu, MF_STRING, ID_OPEN, wide("Open clipboard").as_ptr());
    AppendMenuW(menu, MF_STRING, ID_SETTINGS, wide("Settings").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    AppendMenuW(
        menu,
        MF_STRING | if paused { MF_CHECKED } else { 0 },
        ID_PAUSE,
        wide("Pause recording").as_ptr(),
    );
    AppendMenuW(menu, MF_STRING, ID_CLEAR, wide("Clear clipboard history").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    AppendMenuW(menu, MF_STRING, ID_QUIT, wide("Quit Pouch").as_ptr());

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    // Required so the menu closes when clicking elsewhere.
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        hwnd,
        std::ptr::null(),
    ) as usize;
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);

    match cmd {
        ID_OPEN => emit(TrayEvent::Toggle),
        ID_SETTINGS => emit(TrayEvent::Settings),
        ID_PAUSE => {
            let now = !paused;
            PAUSED.store(now, Ordering::SeqCst);
            notify(hwnd, NIM_MODIFY);
            emit(TrayEvent::SetPaused(now));
        }
        ID_CLEAR => {
            emit(TrayEvent::ClearHistory);
            notify(hwnd, NIM_MODIFY);
        }
        ID_QUIT => {
            notify(hwnd, NIM_DELETE);
            emit(TrayEvent::Quit);
        }
        _ => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_TRAY {
        match lparam as u32 & 0xFFFF {
            WM_LBUTTONUP => emit(TrayEvent::Toggle),
            WM_RBUTTONUP => show_menu(hwnd),
            0x0200 /* WM_MOUSEMOVE */ => {
                // Fresh tooltip counts, at most every few seconds.
                let now = crate::util::now_ms() as u64;
                if now.saturating_sub(LAST_TIP.load(Ordering::SeqCst)) > 3000 {
                    LAST_TIP.store(now, Ordering::SeqCst);
                    notify(hwnd, NIM_MODIFY);
                }
            }
            _ => {}
        }
        return 0;
    }
    let tc = TASKBAR_CREATED.load(Ordering::SeqCst);
    if tc != 0 && msg == tc {
        // Explorer restarted: put the icon back.
        notify(hwnd, NIM_ADD);
        return 0;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
