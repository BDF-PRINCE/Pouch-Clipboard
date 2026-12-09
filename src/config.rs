//! User settings, stored as JSON in `~/.config/pouch/settings.json`.
//!
//! Three processes write this file (the daemon never does): the Settings
//! window, and the popup (last tab, skin tone). Every write happens under the
//! data lock and only changes the fields the writer changed, so one never
//! undoes the other.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{paths, util};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    Dark,
    Light,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum PopupPosition {
    /// Next to the mouse pointer, like Win+V next to the caret.
    Cursor,
    Center,
    BottomRight,
    BottomCenter,
    TopRight,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum BackgroundMode {
    /// A flat tinted panel, no blur.
    Solid,
    /// Blur whatever is behind the popup (the desktop / other windows).
    GlobalBlur,
    /// One of the user's own images, blurred by its own amount.
    Image,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum BlurEngine {
    /// Live blur done by the compositor (Hyprland). Follows video, animations, etc.
    Compositor,
    /// A screenshot of the area behind the popup, blurred by Pouch with its own strength.
    Snapshot,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Clipboard,
    Secret,
    Emoji,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct CustomBackground {
    pub name: String,
    /// Absolute path of the copy inside ~/.config/pouch/backgrounds
    pub path: String,
    /// Blur radius in px (0 = sharp)
    pub blur: f32,
    /// 0..1 darkening (or lightening on the light theme) for legibility
    pub dim: f32,
    pub saturation: f32,
}

impl Default for CustomBackground {
    fn default() -> Self {
        Self { name: String::new(), path: String::new(), blur: 18.0, dim: 0.35, saturation: 1.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    // Appearance
    pub theme: Theme,
    pub accent: [u8; 3],
    pub panel_opacity: f32,
    pub card_opacity: f32,
    pub corner_radius: f32,
    pub font_scale: f32,
    pub popup_width: f32,
    pub popup_height: f32,
    pub position: PopupPosition,
    pub show_timestamps: bool,
    pub preview_lines: usize,
    pub open_animation: bool,
    /// Pouch's own motion: transitions, hover fades, entrances.
    pub animations: bool,

    // Background & blur
    pub background: BackgroundMode,
    pub blur_engine: BlurEngine,
    pub global_blur_strength: f32,
    pub global_blur_tint: f32,
    pub override_compositor_blur: bool,
    pub compositor_blur_size: i32,
    pub compositor_blur_passes: i32,
    pub backgrounds: Vec<CustomBackground>,
    pub active_background: usize,

    // Clipboard
    pub max_items: usize,
    pub save_images: bool,
    pub max_image_mb: f32,
    pub ignore_whitespace: bool,
    pub paste_on_select: bool,
    pub close_on_select: bool,
    pub close_on_focus_loss: bool,
    pub terminal_classes: String,

    // Secret vault
    pub secret_clear_seconds: u32,
    pub secret_paste_on_unlock: bool,
    pub secret_hide_from_history: bool,

    // Emoji
    pub emoji_skin_tone: usize,
    pub emoji_size: f32,
    pub emoji_close_on_pick: bool,
    pub emoji_recent_count: usize,

    // Shortcuts
    pub hotkey_mods: Vec<String>,
    pub hotkey_key: String,
    pub bind_hotkey: bool,
    pub take_over_hotkey: bool,

    // General
    pub start_tab: Tab,
    pub remember_tab: bool,
    pub last_tab: Tab,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            accent: [76, 194, 255],
            panel_opacity: 0.72,
            card_opacity: 0.07,
            corner_radius: 8.0,
            font_scale: 1.0,
            popup_width: 360.0,
            popup_height: 470.0,
            position: PopupPosition::Cursor,
            show_timestamps: true,
            preview_lines: 3,
            open_animation: true,
            animations: true,

            background: BackgroundMode::GlobalBlur,
            blur_engine: BlurEngine::Compositor,
            global_blur_strength: 24.0,
            global_blur_tint: 0.55,
            override_compositor_blur: false,
            compositor_blur_size: 8,
            compositor_blur_passes: 3,
            backgrounds: Vec::new(),
            active_background: 0,

            max_items: 0,
            save_images: true,
            max_image_mb: 40.0,
            ignore_whitespace: true,
            paste_on_select: true,
            close_on_select: true,
            close_on_focus_loss: true,
            terminal_classes: "kitty alacritty foot wezterm ghostty konsole org.wezfurlong.wezterm com.mitchellh.ghostty xterm".into(),

            secret_clear_seconds: 30,
            secret_paste_on_unlock: false,
            secret_hide_from_history: true,

            emoji_skin_tone: 0,
            emoji_size: 30.0,
            emoji_close_on_pick: true,
            emoji_recent_count: 24,

            hotkey_mods: vec!["SUPER".into()],
            hotkey_key: "V".into(),
            bind_hotkey: true,
            take_over_hotkey: true,

            start_tab: Tab::Clipboard,
            remember_tab: false,
            last_tab: Tab::Clipboard,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        Self::load_from(&paths::settings_file())
    }

    pub fn load_from(path: &Path) -> Self {
        match crate::store::read_json::<Settings>(path) {
            crate::store::Loaded::Ok(mut s) => {
                s.sanitize();
                s
            }
            _ => Self::default(),
        }
    }

    fn save_to(&self, path: &Path) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        util::atomic_write(path, &json)
    }

    /// Change the settings on disk under the data lock and return the result.
    pub fn update(f: impl FnOnce(&mut Settings)) -> io::Result<Settings> {
        util::with_lock(|| {
            let path = paths::settings_file();
            let mut s = Self::load_from(&path);
            f(&mut s);
            s.sanitize();
            s.save_to(&path)?;
            Ok(s)
        })
    }

    /// Save the fields that differ between `base` (what this window loaded or
    /// last saved) and `new` (what it has now) on top of what is on disk, so
    /// changes another process made meanwhile survive. Returns what was saved.
    pub fn save_changes(base: &Settings, new: &Settings) -> io::Result<Settings> {
        util::with_lock(|| Self::save_changes_at(&paths::settings_file(), base, new))
    }

    pub fn save_changes_at(path: &Path, base: &Settings, new: &Settings) -> io::Result<Settings> {
        let merged = merge(&Self::load_from(path), base, new);
        merged.save_to(path)?;
        Ok(merged)
    }

    pub fn sanitize(&mut self) {
        self.panel_opacity = self.panel_opacity.clamp(0.0, 1.0);
        self.card_opacity = self.card_opacity.clamp(0.0, 0.5);
        self.corner_radius = self.corner_radius.clamp(0.0, 24.0);
        self.font_scale = self.font_scale.clamp(0.75, 1.6);
        self.popup_width = self.popup_width.clamp(300.0, 900.0);
        self.popup_height = self.popup_height.clamp(320.0, 1200.0);
        self.preview_lines = self.preview_lines.clamp(1, 12);
        self.global_blur_strength = self.global_blur_strength.clamp(0.0, 80.0);
        self.global_blur_tint = self.global_blur_tint.clamp(0.0, 1.0);
        self.emoji_size = self.emoji_size.clamp(20.0, 56.0);
        self.emoji_skin_tone = self.emoji_skin_tone.min(5);
        self.emoji_recent_count = self.emoji_recent_count.clamp(1, 64);
        self.max_image_mb = self.max_image_mb.clamp(1.0, 200.0);
        self.compositor_blur_size = self.compositor_blur_size.clamp(1, 40);
        self.compositor_blur_passes = self.compositor_blur_passes.clamp(1, 6);
        self.secret_clear_seconds = self.secret_clear_seconds.min(3600);
        for b in &mut self.backgrounds {
            b.blur = b.blur.clamp(0.0, 60.0);
            b.dim = b.dim.clamp(0.0, 0.9);
            b.saturation = b.saturation.clamp(0.0, 2.0);
        }
        let mut mods: Vec<String> = Vec::new();
        for m in &self.hotkey_mods {
            let m = m.trim().to_uppercase();
            if !m.is_empty() && !mods.contains(&m) {
                mods.push(m);
            }
        }
        self.hotkey_mods = mods;
        if self.hotkey_key.trim().is_empty() {
            self.hotkey_key = "V".into();
        }
        if self.active_background >= self.backgrounds.len() {
            self.active_background = 0;
        }
    }

    /// Hyprland-style key combo, e.g. `SUPER + V`.
    pub fn hotkey_string(&self) -> String {
        let mut parts: Vec<String> = self.hotkey_mods.iter().map(|m| m.to_uppercase()).collect();
        parts.push(self.hotkey_key.clone());
        parts.join(" + ")
    }

    pub fn accent_color(&self) -> egui::Color32 {
        egui::Color32::from_rgb(self.accent[0], self.accent[1], self.accent[2])
    }

    pub fn is_terminal(&self, class: &str) -> bool {
        let class = class.to_lowercase();
        self.terminal_classes.split_whitespace().any(|t| !t.is_empty() && class.contains(&t.to_lowercase()))
    }

    pub fn active_bg(&self) -> Option<&CustomBackground> {
        self.backgrounds.get(self.active_background)
    }
}

/// `disk` with every top-level field that differs between `base` and `new`
/// taken from `new`.
fn merge(disk: &Settings, base: &Settings, new: &Settings) -> Settings {
    let (Ok(Value::Object(mut out)), Ok(Value::Object(base)), Ok(Value::Object(new))) =
        (serde_json::to_value(disk), serde_json::to_value(base), serde_json::to_value(new))
    else {
        return new.clone();
    };
    for (key, value) in new {
        if base.get(&key) != Some(&value) {
            out.insert(key, value);
        }
    }
    let mut merged: Settings = serde_json::from_value(Value::Object(out)).unwrap_or_else(|_| disk.clone());
    merged.sanitize();
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::testing::TempDir;

    #[test]
    fn defaults_survive_a_round_trip_and_missing_fields_default() {
        let s = Settings::default();
        let back: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        let partial: Settings = serde_json::from_str(r#"{"theme":"Light","unknown_field":1}"#).unwrap();
        assert_eq!(partial.theme, Theme::Light);
        assert_eq!(partial.popup_width, Settings::default().popup_width);
    }

    #[test]
    fn sanitize_clamps_out_of_range_values() {
        let mut s = Settings {
            panel_opacity: 7.0,
            font_scale: 0.1,
            popup_width: 10_000.0,
            emoji_skin_tone: 42,
            hotkey_key: "  ".into(),
            hotkey_mods: vec!["super".into(), "SUPER".into(), " ctrl ".into(), String::new()],
            active_background: 3,
            secret_clear_seconds: 1_000_000,
            ..Settings::default()
        };
        s.sanitize();
        assert_eq!(s.panel_opacity, 1.0);
        assert_eq!(s.font_scale, 0.75);
        assert_eq!(s.popup_width, 900.0);
        assert_eq!(s.emoji_skin_tone, 5);
        assert_eq!(s.hotkey_key, "V");
        assert_eq!(s.hotkey_mods, ["SUPER", "CTRL"]);
        assert_eq!(s.active_background, 0);
        assert_eq!(s.secret_clear_seconds, 3600);
        assert_eq!(s.hotkey_string(), "SUPER + CTRL + V");
    }

    #[test]
    fn terminal_classes_match_case_insensitively() {
        let s = Settings::default();
        assert!(s.is_terminal("kitty"));
        assert!(s.is_terminal("com.mitchellh.ghostty"));
        assert!(s.is_terminal("Alacritty"));
        assert!(!s.is_terminal("firefox"));
        assert!(!s.is_terminal(""));
    }

    #[test]
    fn saving_changes_keeps_what_another_process_wrote() {
        let dir = TempDir::new("settings");
        let path = dir.path().join("settings.json");
        // The Settings window opens.
        let base = Settings::load_from(&path);
        // Meanwhile the popup stores the last tab and a skin tone.
        let mut popup = Settings::load_from(&path);
        popup.last_tab = Tab::Emoji;
        popup.emoji_skin_tone = 3;
        Settings::save_changes_at(&path, &Settings::load_from(&path), &popup).unwrap();
        // Now the Settings window saves its own change.
        let mut mine = base.clone();
        mine.theme = Theme::Light;
        let saved = Settings::save_changes_at(&path, &base, &mine).unwrap();
        assert_eq!(saved.theme, Theme::Light);
        assert_eq!(saved.last_tab, Tab::Emoji);
        assert_eq!(saved.emoji_skin_tone, 3);
        assert_eq!(Settings::load_from(&path), saved);
    }

    #[test]
    fn a_damaged_settings_file_reads_as_defaults() {
        let dir = TempDir::new("settings-bad");
        let path = dir.path().join("settings.json");
        std::fs::write(&path, b"[1,2").unwrap();
        assert_eq!(Settings::load_from(&path), Settings::default());
    }
}
