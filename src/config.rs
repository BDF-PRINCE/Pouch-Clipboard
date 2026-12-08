//! User settings, stored as JSON in `~/.config/pouch/settings.json`.

use serde::{Deserialize, Serialize};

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
        Self {
            name: String::new(),
            path: String::new(),
            blur: 18.0,
            dim: 0.35,
            saturation: 1.0,
        }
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
        std::fs::read(paths::settings_file())
            .ok()
            .and_then(|b| serde_json::from_slice::<Settings>(&b).ok())
            .map(|mut s| {
                s.sanitize();
                s
            })
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let json = serde_json::to_vec_pretty(self).unwrap_or_default();
        util::atomic_write(&paths::settings_file(), &json)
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
        self.terminal_classes
            .split_whitespace()
            .any(|t| !t.is_empty() && class.contains(&t.to_lowercase()))
    }

    pub fn active_bg(&self) -> Option<&CustomBackground> {
        self.backgrounds.get(self.active_background)
    }
}
