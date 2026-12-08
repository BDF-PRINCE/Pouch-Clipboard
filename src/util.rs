use std::fs::{self, File, OpenOptions};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use fs2::FileExt;
use sha2::{Digest, Sha256};

/// Write a file so that a crash or power loss leaves either the old or the new
/// contents, never a half-written file: write a temp file, fsync it, rename it
/// over the target, then fsync the directory.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let tmp = dir.join(format!(
        ".{}.tmp-{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        std::process::id()
    ));
    {
        let mut opts = OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Run `f` while holding the data-directory lock, so the daemon and the popup
/// never interleave read-modify-write cycles on the same file.
pub fn with_lock<T>(f: impl FnOnce() -> T) -> T {
    let mut opts = OpenOptions::new();
    opts.create(true).write(true).truncate(false);
    #[cfg(unix)]
    opts.mode(0o600);
    let lock = opts.open(crate::paths::lock_file());
    match lock {
        Ok(file) => {
            let _ = file.lock_exclusive();
            let out = f();
            let _ = FileExt::unlock(&file);
            out
        }
        Err(_) => f(),
    }
}

/// Overwrite a file with zeros before unlinking it (best effort).
pub fn shred(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        if let Ok(mut f) = OpenOptions::new().write(true).open(path) {
            let zeros = vec![0u8; 64 * 1024];
            let mut left = meta.len();
            while left > 0 {
                let n = left.min(zeros.len() as u64) as usize;
                if f.write_all(&zeros[..n]).is_err() {
                    break;
                }
                left -= n as u64;
            }
            let _ = f.sync_all();
        }
    }
    let _ = fs::remove_file(path);
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn new_id() -> String {
    let mut buf = [0u8; 8];
    let _ = getrandom::fill(&mut buf);
    format!(
        "{:x}{}",
        now_ms(),
        buf.iter().map(|b| format!("{b:02x}")).collect::<String>()
    )
}

/// "just now", "5m ago", "2h ago", "3d ago" like the Windows clipboard.
pub fn relative_time(ts_ms: i64) -> String {
    let secs = ((now_ms() - ts_ms) / 1000).max(0);
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86_399 => format!("{}h ago", secs / 3600),
        86_400..=604_799 => format!("{}d ago", secs / 86_400),
        _ => format!("{}w ago", secs / 604_800),
    }
}

/// Is a process with this pid alive and is it one of ours?
#[cfg(windows)]
pub fn pid_alive(pid: i32) -> bool {
    pid > 0 && crate::win::process_is_pouch(pid as u32)
}

/// Stop one of our own processes (the popup).
pub fn kill(pid: i32) {
    #[cfg(unix)]
    unsafe {
        libc::kill(pid, libc::SIGTERM);
    }
    #[cfg(windows)]
    crate::win::terminate(pid as u32);
}

/// Open a URL or folder with the default handler.
pub fn open(target: &str) {
    #[cfg(windows)]
    crate::win::shell_open(target);
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("xdg-open")
            .arg(target)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

/// The command line that opens the popup, quoted for the platform's shell.
pub fn toggle_command() -> String {
    let exe = persistent_exe_path();
    if cfg!(windows) {
        format!("\"{exe}\" toggle")
    } else {
        format!("{} toggle", crate::hypr::sh_quote(&exe))
    }
}

#[cfg(unix)]
pub fn pid_alive(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    let cmdline = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    if cmdline.is_empty() {
        return false;
    }
    String::from_utf8_lossy(&cmdline).contains("pouch")
}

pub fn read_pid(path: &Path) -> Option<i32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// A path that keeps working after Pouch exits and across reboots: the
/// `.AppImage` file when running as an AppImage (its internal mount path
/// changes every launch), otherwise the binary itself.
pub fn persistent_exe_path() -> String {
    std::env::var("APPIMAGE")
        .ok()
        .filter(|p| !p.is_empty())
        .unwrap_or_else(exe_path)
}

pub fn exe_path() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(String::from))
        .unwrap_or_else(|| "pouch".into())
}
