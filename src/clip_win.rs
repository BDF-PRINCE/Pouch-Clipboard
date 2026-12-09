//! Reading and writing the Windows clipboard.

use std::io::Cursor;
use std::time::Duration;

use crate::win::wide;
use arboard::{Clipboard, ImageData, SetExtWindows};
use windows_sys::Win32::System::DataExchange::{
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, RegisterClipboardFormatW,
};

/// Longest text Pouch records; see the Linux module.
pub const MAX_TEXT_BYTES: u64 = 32 * 1024 * 1024;

pub enum Content {
    Text(String),
    Image { mime: String, data: Vec<u8> },
}

/// Password managers (and Pouch's own secret copies) mark their content with
/// these formats so clipboard managers leave it alone.
fn marked_private() -> bool {
    ["ExcludeClipboardContentFromMonitorProcessing", "Clipboard Viewer Ignore"].iter().any(|name| unsafe {
        let fmt = RegisterClipboardFormatW(wide(name).as_ptr());
        fmt != 0 && IsClipboardFormatAvailable(fmt) != 0
    })
}

fn encode_png(img: &ImageData) -> Option<Vec<u8>> {
    let buf = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.to_vec())?;
    let mut out = Vec::new();
    buf.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
    Some(out)
}

fn read_any(max_image_bytes: u64, want_images: bool) -> Option<Content> {
    let mut cb = Clipboard::new().ok()?;
    if let Ok(text) = cb.get_text() {
        if text.len() as u64 > crate::clip::MAX_TEXT_BYTES {
            return None;
        }
        return Some(Content::Text(text));
    }
    if want_images {
        if let Ok(img) = cb.get_image() {
            if (img.bytes.len() as u64) <= max_image_bytes.saturating_mul(8) {
                let data = encode_png(&img)?;
                if (data.len() as u64) <= max_image_bytes {
                    return Some(Content::Image { mime: "image/png".into(), data });
                }
            }
            return None;
        }
    }
    // Files copied in Explorer: keep their paths, like a file manager's uri-list.
    if let Ok(files) = cb.get().file_list() {
        if !files.is_empty() {
            let text = files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\r\n");
            return Some(Content::Text(text));
        }
    }
    None
}

/// Read what is on the clipboard right now. `None` for nothing / unsupported /
/// private content.
pub fn read_current(max_image_bytes: u64, want_images: bool) -> Option<Content> {
    if marked_private() {
        return None;
    }
    read_any(max_image_bytes, want_images)
}

/// Hash (as `daemon::content_hash`) of what is on the clipboard now, including
/// content marked private.
pub fn current_hash() -> Option<String> {
    Some(match read_any(u64::MAX / 16, true)? {
        Content::Text(t) => crate::daemon::content_hash("text/plain", t.as_bytes()),
        Content::Image { mime, data } => crate::daemon::content_hash(&mime, &data),
    })
}

/// Put content on the clipboard. `sensitive` keeps it out of Windows' own
/// clipboard history, cloud sync and other clipboard managers.
pub fn set(mime: &str, data: Vec<u8>, sensitive: bool) -> Result<(), String> {
    let mut cb = Clipboard::new().map_err(|e| e.to_string())?;
    let mut set = cb.set();
    if sensitive {
        set = set.exclude_from_history().exclude_from_cloud().exclude_from_monitoring();
    }
    if mime.starts_with("image/") {
        let img = image::load_from_memory(&data).map_err(|e| e.to_string())?.to_rgba8();
        set.image(ImageData {
            width: img.width() as usize,
            height: img.height() as usize,
            bytes: img.into_raw().into(),
        })
    } else {
        set.text(String::from_utf8_lossy(&data).into_owned())
    }
    .map_err(|e| e.to_string())
}

pub fn clear() {
    if let Ok(mut cb) = Clipboard::new() {
        let _ = cb.clear();
    }
}

/// Call `on_change` every time the clipboard changes (runs forever).
pub fn watch(mut on_change: impl FnMut()) {
    let mut last = unsafe { GetClipboardSequenceNumber() };
    loop {
        std::thread::sleep(Duration::from_millis(250));
        let now = unsafe { GetClipboardSequenceNumber() };
        if now != last {
            // Let the source app finish writing every format.
            std::thread::sleep(Duration::from_millis(60));
            last = unsafe { GetClipboardSequenceNumber() };
            on_change();
        }
    }
}
