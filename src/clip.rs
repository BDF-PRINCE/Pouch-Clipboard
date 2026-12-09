//! Reading and writing the Wayland clipboard (wlr / ext data-control).

use std::collections::HashSet;
use std::io::Read;

use wl_clipboard_rs::copy::{self, MimeSource, MimeType as CopyMime, Options, Source};
use wl_clipboard_rs::paste::{self, ClipboardType, MimeType as PasteMime, Seat};

pub const PASSWORD_HINT: &str = "x-kde-passwordManagerHint";

/// Longest text Pouch records (a whole book is ~1 MB). Anything bigger is
/// skipped rather than read into memory.
pub const MAX_TEXT_BYTES: u64 = 32 * 1024 * 1024;

const TEXT_TYPES: [&str; 6] =
    ["text/plain;charset=utf-8", "text/plain;charset=UTF-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"];

pub enum Content {
    Text(String),
    Image { mime: String, data: Vec<u8> },
}

pub fn mime_types() -> Result<HashSet<String>, String> {
    paste::get_mime_types(ClipboardType::Regular, Seat::Unspecified).map_err(|e| e.to_string())
}

fn read(mime: &str, limit: u64) -> Result<Vec<u8>, String> {
    let (pipe, _) = paste::get_contents(ClipboardType::Regular, Seat::Unspecified, PasteMime::Specific(mime))
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    pipe.take(limit + 1).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    if buf.len() as u64 > limit {
        return Err("too large".into());
    }
    Ok(buf)
}

/// Read what is on the clipboard right now. `None` for nothing / unsupported /
/// sensitive content.
pub fn read_current(max_image_bytes: u64, want_images: bool) -> Option<Content> {
    let types = mime_types().ok()?;
    if types.is_empty() || types.contains(PASSWORD_HINT) {
        return None;
    }

    // Prefer text when the source offers plain text (office apps also attach a
    // rendered image of the selection), otherwise take an image.
    if let Some(t) = TEXT_TYPES.iter().find(|t| types.contains(**t)) {
        let bytes = read(t, MAX_TEXT_BYTES).ok()?;
        return Some(Content::Text(String::from_utf8_lossy(&bytes).into_owned()));
    }

    if want_images {
        let pick = ["image/gif", "image/png", "image/webp", "image/jpeg", "image/bmp"]
            .iter()
            .find(|m| types.contains(**m))
            .map(|s| s.to_string())
            .or_else(|| types.iter().find(|t| t.starts_with("image/")).cloned());
        if let Some(mime) = pick {
            let data = read(&mime, max_image_bytes).ok()?;
            if !data.is_empty() {
                return Some(Content::Image { mime, data });
            }
        }
    }

    // Anything else that is texty (e.g. text/uri-list from a file manager).
    if let Some(t) = types.iter().find(|t| t.starts_with("text/")) {
        let bytes = read(t, MAX_TEXT_BYTES).ok()?;
        return Some(Content::Text(String::from_utf8_lossy(&bytes).into_owned()));
    }
    None
}

/// Put content on the clipboard. The data is served by a background thread of
/// the calling process (the daemon), so it stays available after the popup closes.
pub fn set(mime: &str, data: Vec<u8>, sensitive: bool) -> Result<(), String> {
    let mut opts = Options::new();
    opts.sensitive(sensitive);
    let source = Source::Bytes(data.into_boxed_slice());
    let result = if mime.starts_with("text/") {
        // Offers text/plain;charset=utf-8, text/plain, UTF8_STRING, STRING, TEXT.
        opts.copy(source, CopyMime::Text)
    } else {
        opts.copy_multi(vec![MimeSource { source, mime_type: CopyMime::Specific(mime.to_string()) }])
    };
    result.map_err(|e| e.to_string())
}

pub fn clear() {
    let _ = copy::clear(copy::ClipboardType::Regular, copy::Seat::All);
}

/// Hash (as `daemon::content_hash`) of what is on the clipboard now, including
/// content marked sensitive.
pub fn current_hash() -> Option<String> {
    let types = mime_types().ok()?;
    let mime = if types.iter().any(|t| t.starts_with("text/") || t == "UTF8_STRING") {
        "text/plain"
    } else {
        types.iter().find(|t| t.starts_with("image/"))?.as_str()
    };
    let (mut pipe, _) =
        paste::get_contents(ClipboardType::Regular, Seat::Unspecified, PasteMime::Specific(mime)).ok()?;
    let mut buf = Vec::new();
    pipe.read_to_end(&mut buf).ok()?;
    Some(crate::daemon::content_hash(mime, &buf))
}

/// Call `on_change` every time the clipboard changes (runs forever).
pub fn watch(mut on_change: impl FnMut()) {
    use std::io::BufRead;
    use std::process::{Command, Stdio};
    use std::time::Duration;
    loop {
        let child = Command::new("wl-paste")
            .args(["--watch", "echo", "changed"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        match child {
            Ok(mut child) => {
                if let Some(out) = child.stdout.take() {
                    for line in std::io::BufReader::new(out).lines() {
                        if line.is_err() {
                            break;
                        }
                        on_change();
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
            }
            Err(e) => {
                eprintln!("pouch: cannot run wl-paste (install wl-clipboard): {e}");
                std::thread::sleep(Duration::from_secs(30));
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
