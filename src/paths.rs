//! Where Pouch keeps its files.
//!
//! * `~/.local/share/pouch/`  history, images, the encrypted secret vault
//! * `~/.config/pouch/`       settings and custom backgrounds
//! * `$XDG_RUNTIME_DIR/`      the IPC socket, pid file and blur snapshot
//!
//! On Windows: `%APPDATA%\\pouch` for data and settings, `%TEMP%\\pouch` for
//! runtime files.

use std::fs;
use std::path::PathBuf;

/// Create `dir` if needed, private to the user (0700 on Unix).
fn ensure(dir: PathBuf) -> PathBuf {
    if !dir.exists() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
        }
        #[cfg(not(unix))]
        let _ = fs::create_dir_all(&dir);
    }
    dir
}

pub fn data_dir() -> PathBuf {
    let base = dirs::data_dir().unwrap_or_else(|| home().join(".local/share"));
    ensure(base.join("pouch"))
}

#[cfg(windows)]
pub fn config_dir() -> PathBuf {
    // %APPDATA%\pouch holds everything; settings live next to the data.
    ensure(data_dir().join("config"))
}

#[cfg(unix)]
pub fn config_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| home().join(".config"));
    ensure(base.join("pouch"))
}

pub fn runtime_dir() -> PathBuf {
    let base = dirs::runtime_dir().unwrap_or_else(std::env::temp_dir);
    ensure(base.join("pouch"))
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/tmp"))
}

pub fn images_dir() -> PathBuf {
    ensure(data_dir().join("images"))
}
pub fn thumbs_dir() -> PathBuf {
    ensure(data_dir().join("thumbs"))
}
pub fn backgrounds_dir() -> PathBuf {
    ensure(config_dir().join("backgrounds"))
}
pub fn background_cache_dir() -> PathBuf {
    ensure(runtime_dir().join("bg-cache"))
}

pub fn history_file() -> PathBuf {
    data_dir().join("history.json")
}
pub fn secrets_file() -> PathBuf {
    data_dir().join("secrets.json")
}
pub fn emoji_recent_file() -> PathBuf {
    data_dir().join("emoji_recent.json")
}
pub fn lock_file() -> PathBuf {
    data_dir().join(".lock")
}
pub fn settings_file() -> PathBuf {
    config_dir().join("settings.json")
}
pub fn socket_path() -> PathBuf {
    if cfg!(windows) {
        runtime_dir().join("pouch.port")
    } else {
        runtime_dir().join("pouch.sock")
    }
}
pub fn popup_pid_file() -> PathBuf {
    runtime_dir().join("popup.pid")
}
pub fn settings_pid_file() -> PathBuf {
    runtime_dir().join("settings.pid")
}
pub fn snapshot_file() -> PathBuf {
    runtime_dir().join("backdrop.png")
}
pub fn blur_restore_file() -> PathBuf {
    runtime_dir().join("blur-restore")
}
pub fn follow_mouse_file() -> PathBuf {
    runtime_dir().join("follow-mouse-restore")
}
pub fn popup_geometry_file() -> PathBuf {
    runtime_dir().join("popup-geometry.json")
}
