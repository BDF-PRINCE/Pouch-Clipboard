//! The Clipboard, Secret vault and Emoji pages.

use super::*;

impl SettingsApp {
    pub(super) fn page_clipboard(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Clipboard");
        let mut s = self.s.clone();

        self.group(ui, "History");
        let mut unlimited = s.max_items == 0;
        self.row(
            ui,
            Some(Icon::Clipboard),
            "Unlimited history",
            "Keep every item until you remove it",
            |ui| {
                toggle(ui, &pal, &mut unlimited);
            },
        );
        if unlimited {
            s.max_items = 0;
        } else {
            if s.max_items == 0 {
                s.max_items = 200;
            }
            self.row(ui, None, "Keep the newest", "Older items are removed automatically", |ui| {
                ui.add(egui::DragValue::new(&mut s.max_items).range(5..=100_000).speed(5.0).suffix(" items"));
            });
        }
        self.row(ui, Some(Icon::Image), "Save images", "Store copied images and GIFs in the history", |ui| {
            toggle(ui, &pal, &mut s.save_images);
        });
        if s.save_images {
            self.row(ui, None, "Largest image to keep", "Bigger images are skipped", |ui| {
                slider(ui, &mut s.max_image_mb, 1.0..=200.0, " MB");
            });
        }
        self.row(
            ui,
            Some(Icon::Text),
            "Ignore blank text",
            "Don't record copies that are only spaces or line breaks",
            |ui| {
                toggle(ui, &pal, &mut s.ignore_whitespace);
            },
        );

        self.group(ui, "When you pick an item");
        self.row(
            ui,
            Some(Icon::Copy),
            "Paste it right away",
            "Like Win+V: copies the item and presses Ctrl+V in the window you were using",
            |ui| {
                toggle(ui, &pal, &mut s.paste_on_select);
            },
        );
        self.row(
            ui,
            Some(Icon::Keyboard),
            "Terminals (use Ctrl+Shift+V)",
            "Window classes that paste with Ctrl+Shift+V, separated by spaces",
            |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut s.terminal_classes)
                        .desired_width(260.0)
                        .margin(vec2(8.0, 6.0)),
                );
            },
        );
        self.row(ui, None, "Close the popup after picking", "", |ui| {
            toggle(ui, &pal, &mut s.close_on_select);
        });
        self.row(ui, None, "Close when clicking elsewhere", "The popup closes when it loses focus", |ui| {
            toggle(ui, &pal, &mut s.close_on_focus_loss);
        });
        self.s = s;

        self.group(ui, "Clear");
        let n = self.stats.history_items;
        let confirm = self.confirm_clear.map(|t| t.elapsed() < Duration::from_secs(4)).unwrap_or(false);
        let mut clicked = false;
        self.row(
            ui,
            Some(Icon::Trash),
            "Clear clipboard history",
            &format!("{n} items. Secrets are not affected."),
            |ui| {
                clicked = danger_button(ui, if confirm { "Click again to clear" } else { "Clear" }).clicked();
            },
        );
        if clicked {
            if confirm {
                let msg = match History::mutate(|h| std::mem::take(&mut h.entries)) {
                    Ok(removed) => {
                        removed.iter().for_each(|e| e.delete_files(false));
                        "Clipboard history cleared".to_string()
                    }
                    Err(e) => format!("Couldn't clear the history: {e}"),
                };
                self.confirm_clear = None;
                self.status = Some((msg, Instant::now()));
                self.refresh_stats();
            } else {
                self.confirm_clear = Some(Instant::now());
            }
        }
    }

    pub(super) fn page_secret(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Secret vault");
        self.info_card(
            ui,
            Icon::Lock,
            "Every secret has its own password. The password is never stored: it derives a key with Argon2id (64 MiB, 3 passes) and the content is sealed with XChaCha20-Poly1305. Only the title is visible. The vault file is written atomically with a backup copy, so restarts and crashes can't damage it.",
        );
        let mut s = self.s.clone();
        self.group(ui, "When you unlock a secret");
        let mut clear = s.secret_clear_seconds > 0;
        self.row(
            ui,
            Some(Icon::Clock),
            "Clear the clipboard afterwards",
            "Removes the secret from the clipboard after a while",
            |ui| {
                toggle(ui, &pal, &mut clear);
            },
        );
        if clear {
            if s.secret_clear_seconds == 0 {
                s.secret_clear_seconds = 30;
            }
            self.row(ui, None, "Clear after", "", |ui| {
                slider(ui, &mut s.secret_clear_seconds, 5..=600, " s");
            });
        } else {
            s.secret_clear_seconds = 0;
        }
        self.row(
            ui,
            Some(Icon::Copy),
            "Paste it right away",
            "Close the popup and paste into the window you were using",
            |ui| {
                toggle(ui, &pal, &mut s.secret_paste_on_unlock);
            },
        );
        self.row(
            ui,
            Some(Icon::EyeOff),
            "Hide from other clipboard managers",
            "Marks the copy as a password (x-kde-passwordManagerHint) so cliphist and others skip it",
            |ui| {
                toggle(ui, &pal, &mut s.secret_hide_from_history);
            },
        );
        self.s = s;

        self.group(ui, "Vault");
        let count = self.stats.secrets;
        let path = paths::secrets_file();
        let mut export = false;
        self.row(ui, Some(Icon::Folder), &format!("{count} secrets"), &path.display().to_string(), |ui| {
            export =
                button(ui, &pal, if self.export_rx.is_some() { "Saving…" } else { "Back up vault…" }, false)
                    .clicked();
        });
        if export && self.export_rx.is_none() {
            let (tx, rx) = channel();
            self.export_rx = Some(rx);
            std::thread::spawn(move || {
                let dest = rfd::FileDialog::new()
                    .set_title("Save an encrypted copy of the vault")
                    .set_file_name("pouch-secrets-backup.json")
                    .save_file();
                let _ = tx.send(dest);
            });
        }
    }

    pub(super) fn page_emoji(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Emoji");
        let mut s = self.s.clone();
        let ctx = ui.ctx().clone();
        let mut tone = s.emoji_skin_tone;
        let hands: Vec<&'static str> =
            (0..6).map(|i| crate::ui::emoji::with_tone(emojis::get("✋").unwrap(), i)).collect();
        let emoji = &mut self.emoji;
        row_with(&pal, ui, Some(Icon::Smiley), "Default skin tone", "Used for people and hand emoji", |ui| {
            for i in (0..6).rev() {
                let (r, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                if tone == i {
                    ui.painter().rect_filled(r, 4, pal.card_hover);
                    ui.painter().rect_stroke(r, 4, Stroke::new(1.5, pal.accent), StrokeKind::Inside);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, 4, pal.subtle_hover);
                }
                let (tex, _) = emoji.get(&ctx, hands[i]);
                if let Some(t) = tex {
                    egui::Image::new((t.id(), vec2(24.0, 24.0)))
                        .paint_at(ui, Rect::from_center_size(r.center(), vec2(24.0, 24.0)));
                } else {
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, hands[i], regular(20.0), pal.text);
                }
                if resp.clicked() {
                    tone = i;
                }
            }
        });
        s.emoji_skin_tone = tone;
        self.row(ui, None, "Emoji size", "", |ui| {
            slider(ui, &mut s.emoji_size, 20.0..=48.0, " px");
        });
        self.row(
            ui,
            None,
            "Close after picking",
            "Picking an emoji copies it (and pastes it if \"Paste it right away\" is on)",
            |ui| {
                toggle(ui, &pal, &mut s.emoji_close_on_pick);
            },
        );
        self.row(
            ui,
            Some(Icon::Clock),
            "Recently used",
            "How many emoji \"Most recently used\" keeps",
            |ui| {
                slider(ui, &mut s.emoji_recent_count, 8..=64, "");
            },
        );
        let mut clear = false;
        self.row(ui, None, "Clear recently used", "", |ui| {
            clear = button(ui, &pal, "Clear", false).clicked();
        });
        if clear {
            let _ = std::fs::remove_file(paths::emoji_recent_file());
            self.status = Some(("Recently used emoji cleared".into(), Instant::now()));
        }
        if !self.emoji.available() {
            self.info_card(ui, Icon::Info, "Noto Color Emoji wasn't found, so emoji are drawn in monochrome. Install noto-fonts-emoji for color.");
        }
        self.s = s;
    }
}
