//! Clipboard history and the secret vault on disk.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{paths, util};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum EntryKind {
    Text {
        text: String,
    },
    Image {
        /// File name inside the images dir (original bytes)
        file: String,
        /// File name inside the thumbs dir (PNG preview)
        thumb: String,
        mime: String,
        width: u32,
        height: u32,
        bytes: u64,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub created: i64,
    pub hash: String,
    #[serde(flatten)]
    pub kind: EntryKind,
}

impl Entry {
    pub fn is_image(&self) -> bool {
        matches!(self.kind, EntryKind::Image { .. })
    }

    pub fn image_path(&self) -> Option<PathBuf> {
        match &self.kind {
            EntryKind::Image { file, .. } => Some(paths::images_dir().join(file)),
            _ => None,
        }
    }

    pub fn thumb_path(&self) -> Option<PathBuf> {
        match &self.kind {
            EntryKind::Image { thumb, .. } => Some(paths::thumbs_dir().join(thumb)),
            _ => None,
        }
    }

    /// Delete the files that belong to this entry.
    pub fn delete_files(&self, secure: bool) {
        for p in [self.image_path(), self.thumb_path()].into_iter().flatten() {
            if secure {
                util::shred(&p);
            } else {
                let _ = fs::remove_file(p);
            }
        }
    }

    /// (mime, bytes) of the entry's content.
    pub fn content(&self) -> Option<(String, Vec<u8>)> {
        match &self.kind {
            EntryKind::Text { text } => {
                Some(("text/plain;charset=utf-8".into(), text.as_bytes().to_vec()))
            }
            EntryKind::Image { mime, .. } => {
                let bytes = fs::read(self.image_path()?).ok()?;
                Some((mime.clone(), bytes))
            }
        }
    }
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct History {
    #[serde(default)]
    pub entries: Vec<Entry>,
}

impl History {
    pub fn load() -> Self {
        fs::read(paths::history_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let json = serde_json::to_vec(self).unwrap_or_default();
        util::atomic_write(&paths::history_file(), &json)
    }

    /// Load, change and save the history under the shared lock.
    pub fn mutate<T>(f: impl FnOnce(&mut History) -> T) -> T {
        util::with_lock(|| {
            let mut h = History::load();
            let out = f(&mut h);
            let _ = h.save();
            out
        })
    }

    pub fn find(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn remove(&mut self, id: &str) -> Option<Entry> {
        let idx = self.entries.iter().position(|e| e.id == id)?;
        Some(self.entries.remove(idx))
    }

    /// Move an existing entry with this hash to the top. Returns true if found.
    pub fn bump_hash(&mut self, hash: &str) -> bool {
        if let Some(idx) = self.entries.iter().position(|e| e.hash == hash) {
            let mut e = self.entries.remove(idx);
            e.created = util::now_ms();
            self.entries.insert(0, e);
            true
        } else {
            false
        }
    }

    pub fn bump_id(&mut self, id: &str) -> bool {
        if let Some(idx) = self.entries.iter().position(|e| e.id == id) {
            let mut e = self.entries.remove(idx);
            e.created = util::now_ms();
            self.entries.insert(0, e);
            true
        } else {
            false
        }
    }

    /// Enforce the history limit (0 = unlimited). Returns the dropped entries.
    pub fn truncate(&mut self, max: usize) -> Vec<Entry> {
        if max == 0 || self.entries.len() <= max {
            return Vec::new();
        }
        self.entries.split_off(max)
    }
}

pub fn history_mtime() -> Option<std::time::SystemTime> {
    fs::metadata(paths::history_file()).ok()?.modified().ok()
}

pub fn secrets_mtime() -> Option<std::time::SystemTime> {
    fs::metadata(paths::secrets_file()).ok()?.modified().ok()
}

// ---------------------------------------------------------------------------
// Secret vault

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct KdfParams {
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Secret {
    pub id: String,
    pub title: String,
    pub created: i64,
    /// "text" or "image", only used to pick the icon; the real type is inside
    /// the encrypted payload.
    pub kind: String,
    pub kdf: KdfParams,
    pub salt: String,
    pub nonce: String,
    pub ciphertext: String,
    #[serde(default = "one")]
    pub version: u32,
}

fn one() -> u32 {
    1
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Vault {
    #[serde(default)]
    pub secrets: Vec<Secret>,
}

impl Vault {
    fn backup_path() -> PathBuf {
        paths::secrets_file().with_extension("json.bak")
    }

    /// Load the vault. If the main file is unreadable, fall back to the backup
    /// copy so a crash mid-write can never lose secrets.
    pub fn load() -> Self {
        let parse = |p: PathBuf| -> Option<Vault> {
            let bytes = fs::read(p).ok()?;
            serde_json::from_slice(&bytes).ok()
        };
        parse(paths::secrets_file())
            .or_else(|| parse(Self::backup_path()))
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let main = paths::secrets_file();
        // Keep the last good version as a backup before replacing it.
        if let Ok(old) = fs::read(&main) {
            if serde_json::from_slice::<Vault>(&old).is_ok() {
                let _ = util::atomic_write(&Self::backup_path(), &old);
            }
        }
        let json = serde_json::to_vec_pretty(self).unwrap_or_default();
        util::atomic_write(&main, &json)
    }

    pub fn mutate<T>(f: impl FnOnce(&mut Vault) -> T) -> std::io::Result<T> {
        util::with_lock(|| {
            let mut v = Vault::load();
            let out = f(&mut v);
            v.save()?;
            Ok(out)
        })
    }

    pub fn find(&self, id: &str) -> Option<&Secret> {
        self.secrets.iter().find(|s| s.id == id)
    }
}

// ---------------------------------------------------------------------------
// Recently used emoji

pub fn load_recent_emoji() -> Vec<String> {
    fs::read(paths::emoji_recent_file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn push_recent_emoji(e: &str, max: usize) {
    let mut list = load_recent_emoji();
    list.retain(|x| x != e);
    list.insert(0, e.to_string());
    list.truncate(max.max(1));
    let _ = util::atomic_write(
        &paths::emoji_recent_file(),
        &serde_json::to_vec(&list).unwrap_or_default(),
    );
}
