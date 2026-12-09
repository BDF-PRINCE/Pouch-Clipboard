//! Small helpers shared by every part of Pouch: safe file writes, the data
//! lock, ids, time and size formatting, and process helpers.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use fs2::FileExt;
use sha2::{Digest, Sha256};

/// Write a file so that a crash or power loss leaves either the old or the new
/// contents, never a half-written file: write a temp file, fsync it, rename it
/// over the target, then fsync the directory.
///
/// A new file is created private to the user (0600 on Unix). An existing
/// file keeps its permissions. A symlink is followed, so the file it points to
/// is replaced and the link itself stays in place.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = path.parent().unwrap_or(Path::new("."));
    let tmp = dir.join(format!(
        ".{}.tmp-{}-{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let existing = fs::metadata(&path).ok().map(|m| m.permissions());
    let result = (|| {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        if let Some(perms) = existing {
            f.set_permissions(perms)?;
        }
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Run `f` while holding the data-directory lock, so the daemon, the popup and
/// the Settings window never interleave read-modify-write cycles on the same
/// file.
pub fn with_lock<T>(f: impl FnOnce() -> T) -> T {
    with_lock_at(&crate::paths::lock_file(), f)
}

/// [`with_lock`] with an explicit lock file.
pub fn with_lock_at<T>(lock_path: &Path, f: impl FnOnce() -> T) -> T {
    let mut opts = OpenOptions::new();
    opts.create(true).write(true).truncate(false);
    #[cfg(unix)]
    opts.mode(0o600);
    match opts.open(lock_path) {
        Ok(file) => {
            if let Err(e) = file.lock_exclusive() {
                eprintln!("pouch: couldn't take the data lock ({e}); continuing without it");
            }
            let out = f();
            let _ = FileExt::unlock(&file);
            out
        }
        Err(e) => {
            eprintln!("pouch: couldn't open the data lock ({e}); continuing without it");
            f()
        }
    }
}

/// Lock a mutex, recovering the data if another thread panicked while holding
/// it. Pouch's shared state stays usable after such a panic, so one failed
/// request never takes the whole service down.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Overwrite a file with zeros before unlinking it.
///
/// Best effort only: on copy-on-write filesystems (btrfs, ZFS, APFS) and on
/// SSDs the old blocks can survive the overwrite. It still makes casual
/// recovery from a plain ext4 disk much harder.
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
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// A unique, roughly time-ordered id: milliseconds in hex plus 64 random bits.
pub fn new_id() -> String {
    let mut buf = [0u8; 8];
    if getrandom::fill(&mut buf).is_err() {
        // No OS randomness: fall back to a process-unique counter.
        static FALLBACK: AtomicU64 = AtomicU64::new(1);
        buf = (FALLBACK.fetch_add(1, Ordering::Relaxed) ^ std::process::id() as u64).to_le_bytes();
    }
    format!("{:x}{}", now_ms(), hex(&buf))
}

/// "just now", "5m ago", "2h ago", "3d ago" like the Windows clipboard.
pub fn relative_time(ts_ms: i64) -> String {
    relative_time_at(ts_ms, now_ms())
}

fn relative_time_at(ts_ms: i64, now: i64) -> String {
    let secs = ((now - ts_ms) / 1000).max(0);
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

/// Is a process with this pid alive and is it one of ours? The pid files live
/// in a private runtime folder, so this only guards against a stale pid that
/// the system has since handed to an unrelated program.
#[cfg(unix)]
pub fn pid_alive(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    let cmdline = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    cmdline_is_pouch(&cmdline)
}

/// Does a `/proc/<pid>/cmdline` (NUL-separated) belong to a Pouch binary?
#[cfg(unix)]
fn cmdline_is_pouch(cmdline: &[u8]) -> bool {
    let Some(argv0) = cmdline.split(|b| *b == 0).next().filter(|a| !a.is_empty()) else {
        return false;
    };
    let argv0 = String::from_utf8_lossy(argv0);
    let name = Path::new(argv0.as_ref()).file_name().and_then(|n| n.to_str()).unwrap_or("");
    name.to_lowercase().starts_with("pouch")
}

/// Stop one of our own processes (the popup).
pub fn kill(pid: i32) {
    #[cfg(unix)]
    // SAFETY: kill(2) has no memory-safety preconditions; the pid was checked
    // with `pid_alive` by the caller.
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
    std::env::var("APPIMAGE").ok().filter(|p| !p.is_empty()).unwrap_or_else(exe_path)
}

pub fn exe_path() -> String {
    std::env::current_exe().ok().and_then(|p| p.to_str().map(String::from)).unwrap_or_else(|| "pouch".into())
}

#[cfg(test)]
pub mod testing {
    use std::path::PathBuf;

    /// A fresh, empty folder under the system temp dir, removed on drop.
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("pouch-test-{tag}-{}", super::new_id()));
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
        pub fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::TempDir;
    use super::*;

    #[test]
    fn atomic_write_replaces_contents_and_leaves_no_temp_files() {
        let dir = TempDir::new("atomic");
        let file = dir.path().join("a.json");
        atomic_write(&file, b"one").unwrap();
        atomic_write(&file, b"two").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"two");
        let names: Vec<_> = fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names.len(), 1, "temp files left behind: {names:?}");
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_keeps_permissions_and_symlinks() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = TempDir::new("perms");
        let new = dir.path().join("new");
        atomic_write(&new, b"x").unwrap();
        assert_eq!(fs::metadata(&new).unwrap().permissions().mode() & 0o777, 0o600);

        let shared = dir.path().join("shared");
        fs::write(&shared, b"old").unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o644)).unwrap();
        let link = dir.path().join("link");
        symlink(&shared, &link).unwrap();
        atomic_write(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(&shared).unwrap(), b"new");
        assert_eq!(fs::metadata(&shared).unwrap().permissions().mode() & 0o777, 0o644);
    }

    #[test]
    fn lock_recovers_from_poison() {
        let m = std::sync::Arc::new(Mutex::new(1));
        let m2 = m.clone();
        let _ = std::thread::spawn(move || {
            let _g = m2.lock().unwrap();
            panic!("poison it");
        })
        .join();
        assert!(m.is_poisoned());
        *lock(&m) += 1;
        assert_eq!(*lock(&m), 2);
    }

    #[test]
    fn relative_time_buckets() {
        let now = 10_000_000_000;
        assert_eq!(relative_time_at(now, now), "just now");
        assert_eq!(relative_time_at(now + 5_000, now), "just now"); // clock skew
        assert_eq!(relative_time_at(now - 5 * 60_000, now), "5m ago");
        assert_eq!(relative_time_at(now - 2 * 3_600_000, now), "2h ago");
        assert_eq!(relative_time_at(now - 3 * 86_400_000, now), "3d ago");
        assert_eq!(relative_time_at(now - 14 * 86_400_000, now), "2w ago");
    }

    #[test]
    fn human_bytes_units() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1023), "1023 B");
        assert_eq!(human_bytes(1536), "1.5 KB");
        assert_eq!(human_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(human_bytes(u64::MAX), "17179869184.0 GB");
    }

    #[test]
    fn ids_are_unique_and_hex() {
        let ids: std::collections::HashSet<_> = (0..1000).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 1000);
        assert!(ids.iter().all(|id| id.chars().all(|c| c.is_ascii_hexdigit())));
    }

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[cfg(unix)]
    #[test]
    fn recognises_pouch_command_lines() {
        assert!(cmdline_is_pouch(b"/home/u/.local/bin/pouch\0ui\0"));
        assert!(cmdline_is_pouch(b"pouch\0daemon\0"));
        assert!(!cmdline_is_pouch(b"/usr/bin/vim\0pouch.txt\0"));
        assert!(!cmdline_is_pouch(b""));
    }
}
