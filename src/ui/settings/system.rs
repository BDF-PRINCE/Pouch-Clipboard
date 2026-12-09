//! The Shortcuts, Startup & data and About pages, and autostart.

use super::*;

impl SettingsApp {
    pub(super) fn page_shortcuts(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Shortcuts");
        let mut s = self.s.clone();

        self.group(ui, "Open Pouch");
        // Key caps preview
        Frame::NONE
            .fill(pal.card)
            .stroke(Stroke::new(1.0, pal.stroke))
            .corner_radius(6)
            .inner_margin(Margin::same(18))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let combo = s.hotkey_string();
                    for (i, part) in combo.split(" + ").enumerate() {
                        if i > 0 {
                            ui.label(egui::RichText::new("+").size(16.0).color(pal.text2));
                        }
                        keycap(ui, &pal, part);
                    }
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    for m in ["SUPER", "CTRL", "ALT", "SHIFT"] {
                        let mut on = s.hotkey_mods.iter().any(|x| x == m);
                        let label = match m {
                            "SUPER" => "Super (Win)",
                            "CTRL" => "Ctrl",
                            "ALT" => "Alt",
                            _ => "Shift",
                        };
                        let b = egui::Button::new(egui::RichText::new(label).color(if on {
                            pal.on_accent
                        } else {
                            pal.text
                        }))
                        .fill(if on { pal.accent } else { pal.field })
                        .stroke(Stroke::new(1.0, if on { Color32::TRANSPARENT } else { pal.stroke }))
                        .corner_radius(4)
                        .min_size(vec2(80.0, 30.0));
                        if ui.add(b).clicked() {
                            on = !on;
                            s.hotkey_mods.retain(|x| x != m);
                            if on {
                                s.hotkey_mods.push(m.to_string());
                                let order = ["SUPER", "CTRL", "ALT", "SHIFT"];
                                s.hotkey_mods.sort_by_key(|x| order.iter().position(|o| o == x));
                            }
                        }
                    }
                    ui.label(egui::RichText::new("+").color(pal.text2));
                    egui::ComboBox::from_id_salt("key")
                        .width(90.0)
                        .selected_text(s.hotkey_key.clone())
                        .height(320.0)
                        .show_ui(ui, |ui| {
                            for k in key_names() {
                                ui.selectable_value(&mut s.hotkey_key, k.clone(), k);
                            }
                        });
                });
            });
        ui.add_space(4.0);
        let (bind_title, bind_desc) = if cfg!(windows) {
            ("Listen for this shortcut", "Pouch catches it system-wide. With Win + V it replaces Windows' own clipboard history while Pouch runs.")
        } else {
            (
                "Register the shortcut with Hyprland",
                "Binds it at runtime through hyprctl. Your config files are not edited.",
            )
        };
        self.row(ui, Some(Icon::Keyboard), bind_title, bind_desc, |ui| {
            toggle(ui, &pal, &mut s.bind_hotkey);
        });

        let combo = s.hotkey_string();
        if self.hyprland && self.conflicts.0 != combo {
            self.conflicts = (combo.clone(), hypr::conflicting_binds(&s.hotkey_mods, &s.hotkey_key));
        }
        if s.bind_hotkey && !cfg!(windows) {
            let desc = if self.conflicts.1.is_empty() {
                "Nothing else uses this shortcut right now.".to_string()
            } else {
                format!("Also bound to: {}", self.conflicts.1.join(", "))
            };
            self.row(ui, None, "Take over this shortcut", &desc, |ui| {
                toggle(ui, &pal, &mut s.take_over_hotkey);
            });
            if !self.conflicts.1.is_empty() && s.take_over_hotkey {
                self.info_card(ui, Icon::Info, &format!("While Pouch runs, {combo} opens Pouch instead. Your own bind comes back if you turn this off and reload Hyprland (or change the shortcut)."));
            }
        }
        if !self.hyprland && !cfg!(windows) {
            self.info_card(ui, Icon::Info, "Not on Hyprland: add a shortcut in your desktop's keyboard settings that runs the command below.");
        }
        let cmd = util::toggle_command();
        let mut copy = false;
        self.row(ui, None, "Command to open the popup", &cmd, |ui| {
            copy = button(ui, &pal, "Copy", false).clicked();
        });
        if copy {
            let _ = ipc::send(&Request::CopyRaw {
                mime: "text/plain;charset=utf-8".into(),
                data: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, cmd.as_bytes()),
                secret: false,
                add_to_history: false,
                paste: false,
            });
            self.status = Some(("Command copied".into(), Instant::now()));
        }
        self.s = s;

        self.group(ui, "Inside the popup");
        for (keys, what) in [
            ("Esc", "Close the popup (or the open dialog)"),
            ("↑ / ↓", "Move between items"),
            ("Enter", "Paste the selected item / unlock the selected secret"),
            ("Delete", "Remove the selected clipboard item"),
            ("Ctrl + 1 / 2 / 3", "Clipboard / Secret / Emoji"),
            ("Right-click", "Item options"),
        ] {
            self.row(ui, None, what, "", |ui| {
                for (i, k) in keys.split(" + ").collect::<Vec<_>>().iter().rev().enumerate() {
                    if i > 0 {
                        ui.label("+");
                    }
                    keycap(ui, &pal, k);
                }
            });
        }
    }

    pub(super) fn page_startup(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Startup & data");
        self.group(ui, "Background service");
        let running = self.daemon_ok;
        let mut start = false;
        let mut restart = false;
        self.row(
            ui,
            Some(Icon::Rocket),
            if running { "Pouch is running" } else { "Pouch isn't running" },
            "The service records the clipboard and opens the popup",
            |ui| {
                if running {
                    restart = button(ui, &pal, "Restart", false).clicked();
                } else {
                    start = button(ui, &pal, "Start", true).clicked();
                }
            },
        );
        if start {
            crate::daemon::spawn_detached();
            self.status = Some(("Starting…".into(), Instant::now()));
        }
        if restart {
            std::thread::spawn(|| {
                let _ = ipc::send(&Request::Quit);
                for _ in 0..40 {
                    std::thread::sleep(Duration::from_millis(50));
                    if !ipc::daemon_running() {
                        break;
                    }
                }
                crate::daemon::spawn_detached();
            });
            self.status = Some(("Restarting…".into(), Instant::now()));
        }

        let auto = self.stats.autostart.clone();
        let mut want = auto == AutoStart::On;
        let desc = match auto {
            AutoStart::On if cfg!(windows) => "Starts when you sign in (Startup apps)".to_string(),
            AutoStart::Off if cfg!(windows) => "Adds Pouch to your Startup apps".to_string(),
            AutoStart::On => "Starts with Hyprland (~/.config/hypr/config/pouch.lua)".to_string(),
            AutoStart::Off => {
                "Adds ~/.config/hypr/config/pouch.lua and a require line to hyprland.lua (a backup is kept)"
                    .to_string()
            }
            AutoStart::Unsupported(ref why) => why.clone(),
        };
        let supported = !matches!(auto, AutoStart::Unsupported(_));
        let start_title =
            if cfg!(windows) { "Start Pouch when you sign in" } else { "Start Pouch with Hyprland" };
        self.row(ui, None, start_title, &desc, |ui| {
            ui.add_enabled_ui(supported, |ui| {
                toggle(ui, &pal, &mut want);
            });
        });
        if supported && want != (auto == AutoStart::On) {
            let r = set_autostart(want);
            self.status = Some((
                match r {
                    Ok(()) if want => "Pouch will start automatically".into(),
                    Ok(()) => "Removed from startup".into(),
                    Err(e) => format!("Couldn't change startup: {e}"),
                },
                Instant::now(),
            ));
            self.refresh_stats();
        }

        self.group(ui, "Where your data lives");
        let summary = format!(
            "{} items, {} of images",
            self.stats.history_items,
            util::human_bytes(self.stats.image_bytes)
        );
        let dirs = [
            ("Clipboard history & secrets", paths::data_dir(), summary),
            ("Settings & backgrounds", paths::config_dir(), "settings.json, backgrounds/".to_string()),
        ];
        for (title, dir, desc) in dirs {
            let mut open = false;
            self.row(ui, Some(Icon::Folder), title, &format!("{} — {desc}", dir.display()), |ui| {
                open = button(ui, &pal, "Open", false).clicked();
            });
            if open {
                util::open(&dir.to_string_lossy());
            }
        }
    }

    pub(super) fn page_about(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        // Everything on this page is centered.
        let card = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
            Frame::NONE
                .fill(pal.card)
                .stroke(Stroke::new(1.0, pal.stroke))
                .corner_radius(6)
                .inner_margin(Margin::same(20))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| add(ui));
                });
        };
        let logo = self.logo.clone();
        let mut open_github = false;
        let mut open_kofi = false;
        ui.vertical_centered(|ui| {
            ui.add_space(8.0);
            ui.label(egui::RichText::new("About").font(medium(28.0)).color(pal.text));
            ui.add_space(14.0);

            card(ui, &mut |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                ui.painter().rect_filled(r, 12, with_alpha(pal.accent, 0.2));
                paint_logo(ui, &logo, r.shrink(12.0));
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Pouch Clipboard").font(medium(20.0)).color(pal.text));
                ui.label(
                    egui::RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                        .size(13.0)
                        .color(pal.text2),
                );
            });
            ui.add_space(4.0);

            card(ui, &mut |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::Code, pal.text);
                ui.label(egui::RichText::new("My GitHub").size(14.0).color(pal.text));
                if link(ui, &pal, "BDF-PRINCE").clicked() {
                    open_github = true;
                }
            });
            ui.add_space(4.0);

            card(ui, &mut |ui| {
                ui.label(egui::RichText::new("Support this project").font(medium(14.0)).color(pal.text));
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new("Enjoying Pouch? A coffee keeps it going.")
                        .size(13.0)
                        .color(pal.text2),
                );
                ui.add_space(8.0);
                if kofi_button(ui).clicked() {
                    open_kofi = true;
                }
            });
        });
        if open_github {
            open_url(GITHUB_URL);
        }
        if open_kofi {
            open_url(KOFI_URL);
        }
    }
}

// ---------------------------------------------------------------------------
// Hyprland autostart (only touched when the user flips the switch)

#[derive(Clone, PartialEq)]
pub(super) enum AutoStart {
    On,
    Off,
    #[cfg_attr(windows, allow(dead_code))]
    Unsupported(String),
}

#[cfg(unix)]
pub(super) fn hypr_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_default().join("hypr")
}

#[cfg(windows)]
pub(super) fn autostart_state() -> AutoStart {
    if crate::win::autostart_enabled() {
        AutoStart::On
    } else {
        AutoStart::Off
    }
}

#[cfg(windows)]
pub(super) fn set_autostart(on: bool) -> Result<(), String> {
    crate::win::set_autostart(on, &util::persistent_exe_path())
}

#[cfg(unix)]
pub(super) fn autostart_state() -> AutoStart {
    let main = hypr_dir().join("hyprland.lua");
    let Ok(text) = std::fs::read_to_string(&main) else {
        return AutoStart::Unsupported(
            "Only Hyprland Lua configs are supported. Add `exec-once = pouch daemon` to your config instead."
                .into(),
        );
    };
    let file = hypr_dir().join("config").join("pouch.lua");
    if file.exists() && text.lines().any(|l| l.trim() == REQUIRE_LINE) {
        AutoStart::On
    } else {
        AutoStart::Off
    }
}

#[cfg(unix)]
const REQUIRE_LINE: &str = "require(\"config/pouch\")";

/// `hyprland.lua` with Pouch's require line appended, or `None` if it's
/// already there.
#[cfg(unix)]
fn add_require(text: &str) -> Option<String> {
    if text.lines().any(|l| l.trim() == REQUIRE_LINE) {
        return None;
    }
    let mut new = text.to_string();
    if !new.is_empty() && !new.ends_with('\n') {
        new.push('\n');
    }
    new.push_str(REQUIRE_LINE);
    new.push('\n');
    Some(new)
}

/// `hyprland.lua` without Pouch's require line, or `None` if it isn't there.
/// Every other line, including its line ending, is kept exactly.
#[cfg(unix)]
fn remove_require(text: &str) -> Option<String> {
    let kept: String = text.split_inclusive('\n').filter(|l| l.trim() != REQUIRE_LINE).collect();
    (kept.len() != text.len()).then_some(kept)
}

/// Turn autostart on or off. The user's `hyprland.lua` is backed up before
/// every change and replaced atomically, so a crash can't truncate it.
#[cfg(unix)]
pub(super) fn set_autostart(on: bool) -> Result<(), String> {
    let main = hypr_dir().join("hyprland.lua");
    let text = std::fs::read_to_string(&main).map_err(|e| e.to_string())?;
    let file = hypr_dir().join("config").join("pouch.lua");
    let new = if on {
        let dir = file.parent().ok_or("bad config path")?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let snippet = hypr::autostart_snippet(&util::persistent_exe_path());
        util::atomic_write(&file, snippet.as_bytes()).map_err(|e| e.to_string())?;
        add_require(&text)
    } else {
        let _ = std::fs::remove_file(&file);
        remove_require(&text)
    };
    if let Some(new) = new {
        util::atomic_write(&main.with_extension("lua.pouch-backup"), text.as_bytes())
            .map_err(|e| e.to_string())?;
        util::atomic_write(&main, new.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn require_line_is_added_once_and_removed_cleanly() {
        let original = "-- my config\nhl.config({})\r\nlocal x = 1";
        let added = add_require(original).unwrap();
        assert_eq!(added, format!("{original}\n{REQUIRE_LINE}\n"));
        assert!(add_require(&added).is_none(), "never added twice");
        let removed = remove_require(&added).unwrap();
        assert_eq!(removed, format!("{original}\n"), "other lines (and CRLF) untouched");
        assert!(remove_require(original).is_none());
        assert_eq!(add_require("").unwrap(), format!("{REQUIRE_LINE}\n"));
    }
}
