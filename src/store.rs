//! Clipboard history and the secret vault on disk.
//!
//! Both are JSON files written with [`util::atomic_write`]. A file that exists
//! but can't be parsed is never silently replaced: the history moves it aside
//! (`history.json.corrupt-<time>`) before starting fresh, and the vault falls
//! back to its backup or refuses to write at all.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{paths, util};

/// Result of reading a JSON file.
#[derive(Debug)]
pub enum Loaded<T> {
    Missing,
    Ok(T),
    /// The file exists but couldn't be read or parsed.
    Corrupt(String),
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Loaded<T> {
    match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(v) => Loaded::Ok(v),
            Err(e) => Loaded::Corrupt(e.to_string()),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Loaded::Missing,
        Err(e) => Loaded::Corrupt(e.to_string()),
    }
}

/// Move a damaged file out of the way so it can't be overwritten.
fn quarantine(path: &Path) -> io::Result<PathBuf> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let dest = path.with_file_name(format!("{name}.corrupt-{}", util::now_ms()));
    fs::rename(path, &dest)?;
    Ok(dest)
}

/// Something that changes whenever a file is replaced, cheap to compare.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FileStamp {
    modified: Option<std::time::SystemTime>,
    len: u64,
    ino: u64,
}

pub fn file_stamp(path: &Path) -> Option<FileStamp> {
    let m = fs::metadata(path).ok()?;
    #[cfg(unix)]
    let ino = std::os::unix::fs::MetadataExt::ino(&m);
    #[cfg(not(unix))]
    let ino = 0;
    Some(FileStamp { modified: m.modified().ok(), len: m.len(), ino })
}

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
    /// Pinned entries survive "Clear all" and the history limit.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
    #[serde(flatten)]
    pub kind: EntryKind,
}

fn is_false(b: &bool) -> bool {
    !*b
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

    /// Delete the files that belong to this entry (`secure`: overwrite first,
    /// see [`util::shred`]).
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
            EntryKind::Text { text } => Some(("text/plain;charset=utf-8".into(), text.as_bytes().to_vec())),
            EntryKind::Image { mime, .. } => {
                let bytes = fs::read(self.image_path()?).ok()?;
                Some((mime.clone(), bytes))
            }
        }
    }
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct History {
    #[serde(default)]
    pub entries: Vec<Entry>,
}

impl History {
    /// Read the history for display. A damaged file reads as empty (the next
    /// [`History::mutate`] moves it aside).
    pub fn load() -> Self {
        Self::load_from(&paths::history_file())
    }

    pub fn load_from(path: &Path) -> Self {
        match read_json(path) {
            Loaded::Ok(h) => h,
            _ => Self::default(),
        }
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        let json = serde_json::to_vec(self).map_err(io::Error::other)?;
        util::atomic_write(path, &json)
    }

    /// Load, change and save the history under the shared lock.
    pub fn mutate<T>(f: impl FnOnce(&mut History) -> T) -> io::Result<T> {
        util::with_lock(|| Self::mutate_unlocked(&paths::history_file(), f))
    }

    /// The body of [`History::mutate`], for a caller that already holds the lock.
    pub fn mutate_unlocked<T>(path: &Path, f: impl FnOnce(&mut History) -> T) -> io::Result<T> {
        let mut h = match read_json(path) {
            Loaded::Ok(h) => h,
            Loaded::Missing => History::default(),
            Loaded::Corrupt(why) => {
                let moved = quarantine(path)?;
                eprintln!("pouch: history.json was damaged ({why}); kept it as {}", moved.display());
                History::default()
            }
        };
        let out = f(&mut h);
        h.save_to(path)?;
        Ok(out)
    }

    pub fn find(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn remove(&mut self, id: &str) -> Option<Entry> {
        let idx = self.entries.iter().position(|e| e.id == id)?;
        Some(self.entries.remove(idx))
    }

    fn bump_where(&mut self, pred: impl Fn(&Entry) -> bool) -> bool {
        let Some(idx) = self.entries.iter().position(pred) else { return false };
        let mut e = self.entries.remove(idx);
        e.created = util::now_ms();
        self.entries.insert(0, e);
        true
    }

    /// Move an existing entry with this content hash to the top. Returns true if found.
    pub fn bump_hash(&mut self, hash: &str) -> bool {
        self.bump_where(|e| e.hash == hash)
    }

    /// Move the entry with this id to the top. Returns true if found.
    pub fn bump_id(&mut self, id: &str) -> bool {
        self.bump_where(|e| e.id == id)
    }

    /// Enforce the history limit (0 = unlimited) on unpinned entries; pinned
    /// ones are always kept and don't count. Returns the dropped entries.
    pub fn truncate(&mut self, max: usize) -> Vec<Entry> {
        if max == 0 || self.entries.iter().filter(|e| !e.pinned).count() <= max {
            return Vec::new();
        }
        let mut unpinned = 0;
        let (keep, dropped) = std::mem::take(&mut self.entries).into_iter().partition(|e| {
            if e.pinned {
                return true;
            }
            unpinned += 1;
            unpinned <= max
        });
        self.entries = keep;
        dropped
    }

    /// Remove every unpinned entry. Returns the removed entries.
    pub fn clear_unpinned(&mut self) -> Vec<Entry> {
        let (keep, removed) = std::mem::take(&mut self.entries).into_iter().partition(|e| e.pinned);
        self.entries = keep;
        removed
    }

    /// Flip an entry's pin. Returns the new state, or None if it's gone.
    pub fn toggle_pin(&mut self, id: &str) -> Option<bool> {
        let e = self.entries.iter_mut().find(|e| e.id == id)?;
        e.pinned = !e.pinned;
        Some(e.pinned)
    }
}

pub fn history_stamp() -> Option<FileStamp> {
    file_stamp(&paths::history_file())
}

pub fn secrets_stamp() -> Option<FileStamp> {
    file_stamp(&paths::secrets_file())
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

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Vault {
    #[serde(default)]
    pub secrets: Vec<Secret>,
}

/// Where a vault lives: the main file and its backup copy.
pub struct VaultFiles {
    pub main: PathBuf,
    pub backup: PathBuf,
}

impl VaultFiles {
    pub fn default_location() -> Self {
        let main = paths::secrets_file();
        let backup = main.with_extension("json.bak");
        Self { main, backup }
    }
}

impl Vault {
    /// Read the vault for display, falling back to the backup copy.
    pub fn load() -> Self {
        Self::load_from(&VaultFiles::default_location())
    }

    pub fn load_from(files: &VaultFiles) -> Self {
        match read_json(&files.main) {
            Loaded::Ok(v) => v,
            _ => match read_json(&files.backup) {
                Loaded::Ok(v) => v,
                _ => Self::default(),
            },
        }
    }

    /// Read the vault before changing it. Never returns an empty vault in
    /// place of one that exists but can't be read.
    fn load_for_write(files: &VaultFiles) -> io::Result<Self> {
        match read_json(&files.main) {
            Loaded::Ok(v) => Ok(v),
            Loaded::Missing => match read_json(&files.backup) {
                Loaded::Ok(v) => Ok(v),
                _ => Ok(Self::default()),
            },
            Loaded::Corrupt(why) => match read_json(&files.backup) {
                Loaded::Ok(v) => {
                    let moved = quarantine(&files.main)?;
                    eprintln!(
                        "pouch: secrets.json was damaged ({why}); restored the backup and kept the damaged file as {}",
                        moved.display()
                    );
                    Ok(v)
                }
                _ => Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "{} is damaged ({why}) and there is no usable backup; Pouch won't overwrite it",
                        files.main.display()
                    ),
                )),
            },
        }
    }

    fn save_to(&self, files: &VaultFiles) -> io::Result<()> {
        // Keep the last good version as a backup before replacing it.
        if let Ok(old) = fs::read(&files.main) {
            if serde_json::from_slice::<Vault>(&old).is_ok() {
                util::atomic_write(&files.backup, &old)?;
            }
        }
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        util::atomic_write(&files.main, &json)
    }

    /// Load, change and save the vault under the shared lock.
    pub fn mutate<T>(f: impl FnOnce(&mut Vault) -> T) -> io::Result<T> {
        util::with_lock(|| Self::mutate_unlocked(&VaultFiles::default_location(), f))
    }

    /// The body of [`Vault::mutate`], for a caller that already holds the lock.
    pub fn mutate_unlocked<T>(files: &VaultFiles, f: impl FnOnce(&mut Vault) -> T) -> io::Result<T> {
        let mut v = Self::load_for_write(files)?;
        let out = f(&mut v);
        v.save_to(files)?;
        Ok(out)
    }

    pub fn find(&self, id: &str) -> Option<&Secret> {
        self.secrets.iter().find(|s| s.id == id)
    }
}

// ---------------------------------------------------------------------------
// Recently used emoji

pub fn load_recent_emoji() -> Vec<String> {
    match read_json(&paths::emoji_recent_file()) {
        Loaded::Ok(v) => v,
        _ => Vec::new(),
    }
}

/// Put `e` first in the recently used list, keeping at most `max` entries.
pub fn push_recent(list: &mut Vec<String>, e: &str, max: usize) {
    list.retain(|x| x != e);
    list.insert(0, e.to_string());
    list.truncate(max.max(1));
}

pub fn push_recent_emoji(e: &str, max: usize) -> io::Result<()> {
    let mut list = load_recent_emoji();
    push_recent(&mut list, e, max);
    let json = serde_json::to_vec(&list).map_err(io::Error::other)?;
    util::atomic_write(&paths::emoji_recent_file(), &json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::testing::TempDir;

    fn text(id: &str, hash: &str) -> Entry {
        Entry {
            id: id.into(),
            created: 0,
            hash: hash.into(),
            pinned: false,
            kind: EntryKind::Text { text: id.into() },
        }
    }

    fn pinned(id: &str) -> Entry {
        Entry { pinned: true, ..text(id, id) }
    }

    fn secret(id: &str) -> Secret {
        Secret {
            id: id.into(),
            title: id.into(),
            created: 0,
            kind: "text".into(),
            kdf: KdfParams { m_cost: 8, t_cost: 1, p_cost: 1 },
            salt: String::new(),
            nonce: String::new(),
            ciphertext: String::new(),
            version: 1,
        }
    }

    #[test]
    fn json_format_is_stable() {
        // Files written by earlier versions must keep loading.
        let json = r#"{"entries":[
            {"id":"a","created":1,"hash":"h1","type":"text","text":"hello"},
            {"id":"b","created":2,"hash":"h2","type":"image","file":"b.png","thumb":"b.png",
             "mime":"image/png","width":4,"height":3,"bytes":99}]}"#;
        let h: History = serde_json::from_str(json).unwrap();
        assert_eq!(h.entries[0].kind, EntryKind::Text { text: "hello".into() });
        assert!(h.entries[1].is_image());
        let back: History = serde_json::from_slice(&serde_json::to_vec(&h).unwrap()).unwrap();
        assert_eq!(back, h);

        let s: Secret = serde_json::from_str(
            r#"{"id":"x","title":"t","created":0,"kind":"text","kdf":{"m_cost":1,"t_cost":1,"p_cost":1},
                "salt":"","nonce":"","ciphertext":""}"#,
        )
        .unwrap();
        assert_eq!(s.version, 1, "missing version defaults to 1");
    }

    #[test]
    fn bump_truncate_remove() {
        let mut h = History { entries: vec![text("a", "1"), text("b", "2"), text("c", "3")] };
        assert!(h.bump_hash("3"));
        assert_eq!(h.entries[0].id, "c");
        assert!(h.entries[0].created > 0);
        assert!(h.bump_id("b"));
        assert_eq!(h.entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["b", "c", "a"]);
        assert!(!h.bump_hash("nope"));

        assert!(h.truncate(0).is_empty(), "0 means unlimited");
        let dropped = h.truncate(2);
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].id, "a");
        assert_eq!(h.remove("c").unwrap().id, "c");
        assert!(h.remove("c").is_none());
        assert_eq!(h.find("b").unwrap().id, "b");
    }

    #[test]
    fn pins_survive_truncate_and_clear() {
        let mut h = History {
            entries: vec![text("a", "1"), pinned("p1"), text("b", "2"), text("c", "3"), pinned("p2")],
        };
        let dropped = h.truncate(2);
        assert_eq!(dropped.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["c"]);
        assert_eq!(h.entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["a", "p1", "b", "p2"]);

        assert_eq!(h.toggle_pin("a"), Some(true));
        assert_eq!(h.toggle_pin("p1"), Some(false));
        assert_eq!(h.toggle_pin("nope"), None);

        let removed = h.clear_unpinned();
        assert_eq!(removed.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["p1", "b"]);
        assert_eq!(h.entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["a", "p2"]);

        // The flag is only written when set, and old files read as unpinned.
        let json = serde_json::to_string(&History { entries: vec![text("x", "x"), pinned("y")] }).unwrap();
        assert_eq!(json.matches("pinned").count(), 1);
        let back: History = serde_json::from_str(&json).unwrap();
        assert!(!back.entries[0].pinned && back.entries[1].pinned);
    }

    #[test]
    fn history_mutate_round_trip() {
        let dir = TempDir::new("hist");
        let path = dir.path().join("history.json");
        History::mutate_unlocked(&path, |h| h.entries.push(text("a", "1"))).unwrap();
        History::mutate_unlocked(&path, |h| h.entries.insert(0, text("b", "2"))).unwrap();
        let h = History::load_from(&path);
        assert_eq!(h.entries.len(), 2);
        assert_eq!(h.entries[0].id, "b");
    }

    #[test]
    fn damaged_history_is_kept_aside_not_overwritten() {
        let dir = TempDir::new("hist-corrupt");
        let path = dir.path().join("history.json");
        fs::write(&path, b"{ not json").unwrap();
        assert!(History::load_from(&path).entries.is_empty());
        History::mutate_unlocked(&path, |h| h.entries.push(text("new", "n"))).unwrap();
        let kept: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("history.json.corrupt-"))
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(fs::read(dir.path().join(&kept[0])).unwrap(), b"{ not json");
        assert_eq!(History::load_from(&path).entries.len(), 1);
    }

    #[test]
    fn vault_keeps_a_backup_and_recovers_from_it() {
        let dir = TempDir::new("vault");
        let files =
            VaultFiles { main: dir.path().join("secrets.json"), backup: dir.path().join("secrets.json.bak") };
        Vault::mutate_unlocked(&files, |v| v.secrets.push(secret("one"))).unwrap();
        Vault::mutate_unlocked(&files, |v| v.secrets.push(secret("two"))).unwrap();
        // The backup holds the previous version.
        let backup: Vault = serde_json::from_slice(&fs::read(&files.backup).unwrap()).unwrap();
        assert_eq!(backup.secrets.len(), 1);

        // Damage the main file: reads fall back, and the next write restores
        // from the backup and keeps the damaged file.
        fs::write(&files.main, b"garbage").unwrap();
        assert_eq!(Vault::load_from(&files).secrets.len(), 1);
        Vault::mutate_unlocked(&files, |v| v.secrets.push(secret("three"))).unwrap();
        let v = Vault::load_from(&files);
        assert_eq!(v.secrets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["one", "three"]);
        assert!(fs::read_dir(dir.path()).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("secrets.json.corrupt-")));
    }

    #[test]
    fn vault_refuses_to_overwrite_when_nothing_is_readable() {
        let dir = TempDir::new("vault-bad");
        let files =
            VaultFiles { main: dir.path().join("secrets.json"), backup: dir.path().join("secrets.json.bak") };
        fs::write(&files.main, b"garbage").unwrap();
        fs::write(&files.backup, b"also garbage").unwrap();
        let err = Vault::mutate_unlocked(&files, |v| v.secrets.clear()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read(&files.main).unwrap(), b"garbage", "the damaged file is untouched");
    }

    #[test]
    fn recent_list_moves_to_front_and_caps() {
        let mut list = vec!["a".to_string(), "b".into(), "c".into()];
        push_recent(&mut list, "c", 3);
        assert_eq!(list, ["c", "a", "b"]);
        push_recent(&mut list, "d", 2);
        assert_eq!(list, ["d", "c"]);
        push_recent(&mut list, "e", 0);
        assert_eq!(list, ["e"], "keeps at least one");
    }

    #[test]
    fn file_stamp_changes_when_replaced() {
        let dir = TempDir::new("stamp");
        let path = dir.path().join("f");
        assert!(file_stamp(&path).is_none());
        util::atomic_write(&path, b"one").unwrap();
        let a = file_stamp(&path);
        util::atomic_write(&path, b"three").unwrap();
        assert_ne!(a, file_stamp(&path));
    }
}
