//! Modal dialogs: seal an item into the vault, unlock a secret, confirm a
//! delete. Key derivation runs on a worker thread so the UI never freezes.

use super::*;

impl Popup {
    pub(super) fn dialog_busy(&self) -> bool {
        matches!(self.dialog, Some(Dialog::Seal { busy: true, .. }) | Some(Dialog::Unlock { busy: true, .. }))
    }

    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        if self.dialog.is_none() {
            return;
        }
        let pal = self.pal;
        let width = (self.settings.popup_width - 48.0).min(300.0);
        let mut close = false;
        let mut submit = false;
        let mut shake_x = 0.0;
        if let Some(Dialog::Unlock { shake: Some(t), .. }) = &self.dialog {
            let e = t.elapsed().as_secs_f32();
            if e < 0.4 {
                shake_x = (e * 45.0).sin() * 7.0 * (1.0 - e / 0.4);
                ctx.request_repaint();
            }
        }
        let area = egui::Modal::default_area(Id::unique("pouch-dialog"))
            .anchor(Align2::CENTER_CENTER, vec2(shake_x, 0.0));
        // The backdrop fades in (egui's area fade) while the dialog springs
        // up from slightly smaller and lower.
        let modal = egui::Modal::new(Id::unique("pouch-dialog"))
            .area(area)
            .backdrop_color(pal.backdrop)
            .frame(Frame::NONE);
        let card = Frame::NONE
            .fill(pal.menu)
            .stroke(Stroke::new(1.0, pal.stroke))
            .corner_radius(8)
            .inner_margin(Margin::same(20))
            .shadow(ctx.global_style().visuals.window_shadow);
        let pop = motion::ease_out_back(motion::since(ctx, self.dialog_at, 0.0, motion::SLOW - 0.04));
        let center = ctx.content_rect().center() + vec2(shake_x, 0.0);
        let tf = motion::scale_about(center, 0.9 + 0.1 * pop, vec2(0.0, (1.0 - pop) * 14.0));
        let fs = self.settings.font_scale;
        let enter = ctx.input(|i| i.key_pressed(Key::Enter));
        let resp = modal.show(ctx, |ui| {
            ui.with_visual_transform(tf, |ui| {
                card.show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    match self.dialog.as_mut().unwrap() {
                        Dialog::Seal { title, pw, pw2, show, error, busy, focused, .. } => {
                            // Title-less: just the fields.
                            field_label(ui, "Title", Some((title.chars().count(), TITLE_MAX)), &pal);
                            let t = ui.add_enabled(
                                !*busy,
                                egui::TextEdit::singleline(title)
                                    .hint_text("Give this secret a name")
                                    .char_limit(TITLE_MAX)
                                    .desired_width(f32::INFINITY)
                                    .margin(vec2(10.0, 8.0))
                                    .font(regular(14.0 * fs)),
                            );
                            if !*focused {
                                t.request_focus();
                                *focused = true;
                            }
                            ui.add_space(4.0);
                            field_label(ui, "Password", Some((pw.chars().count(), PASSWORD_MAX)), &pal);
                            password_field(ui, pw, show, "Password", *busy, &pal, fs);
                            ui.add_space(4.0);
                            field_label(ui, "Confirm password", None, &pal);
                            password_field(ui, pw2, show, "Type it again", *busy, &pal, fs);
                            if !pw2.is_empty() && pw != pw2 {
                                ui.label(
                                    egui::RichText::new("Passwords don't match").color(pal.danger).size(12.0),
                                );
                            } else if let Some(e) = error {
                                ui.label(egui::RichText::new(e.as_str()).color(pal.danger).size(12.0));
                            }
                            ui.add_space(10.0);
                            let (c, ok) = dialog_buttons(
                                ui,
                                &pal,
                                if *busy { "Encrypting…" } else { "Save" },
                                *busy,
                                false,
                            );
                            close = c;
                            submit = ok || (enter && !*busy);
                        }
                        Dialog::Unlock { title, pw, show, error, busy, focused, mode, .. } => {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                                ui.painter().rect_filled(r, 6, with_alpha(pal.accent, 0.18));
                                icons::paint(ui.painter(), r.shrink(7.0), Icon::Lock, pal.accent);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    ui.label(
                                        egui::RichText::new(title.as_str())
                                            .font(medium(14.0 * fs))
                                            .color(pal.text),
                                    );
                                    let sub = match mode {
                                        UnlockMode::Copy => "Enter its password to copy it",
                                        UnlockMode::MoveToClipboard => {
                                            "Enter its password to move it to Clipboard"
                                        }
                                    };
                                    ui.label(egui::RichText::new(sub).size(12.0 * fs).color(pal.text2));
                                });
                            });
                            ui.add_space(8.0);
                            let r = password_field(ui, pw, show, "Password", *busy, &pal, fs);
                            if !*focused {
                                r.request_focus();
                                *focused = true;
                            }
                            if let Some(e) = error {
                                ui.label(egui::RichText::new(e.as_str()).color(pal.danger).size(12.0));
                            }
                            ui.add_space(10.0);
                            let label = if *busy {
                                "Unlocking…"
                            } else if *mode == UnlockMode::Copy {
                                "Unlock"
                            } else {
                                "Move"
                            };
                            let (c, ok) = dialog_buttons(ui, &pal, label, *busy, false);
                            close = c;
                            submit = ok || (enter && !*busy);
                        }
                        Dialog::ConfirmDelete { title, .. } => {
                            ui.label(
                                egui::RichText::new(format!("Are you sure to delete {title}?"))
                                    .font(medium(15.0 * fs))
                                    .color(pal.text),
                            );
                            ui.label(
                                egui::RichText::new(
                                    "This secret will be gone for good. It can't be recovered.",
                                )
                                .size(12.5 * fs)
                                .color(pal.text2),
                            );
                            ui.add_space(12.0);
                            let (c, ok) = dialog_buttons(ui, &pal, "Delete", false, true);
                            close = c;
                            submit = ok || enter;
                        }
                    }
                })
            })
        });
        if resp.should_close() && !self.dialog_busy() {
            close = true;
        }
        if close && !self.dialog_busy() {
            self.wipe_dialog();
            self.dialog = None;
        } else if submit {
            self.submit_dialog(ctx);
        }
    }

    pub(super) fn wipe_dialog(&mut self) {
        match &mut self.dialog {
            Some(Dialog::Seal { pw, pw2, .. }) => {
                pw.zeroize();
                pw2.zeroize();
            }
            Some(Dialog::Unlock { pw, .. }) => pw.zeroize(),
            _ => {}
        }
    }

    pub(super) fn submit_dialog(&mut self, ctx: &egui::Context) {
        match self.dialog.as_mut() {
            Some(Dialog::Seal { entry_id, title, pw, pw2, error, busy, .. }) => {
                let t = title.trim().to_string();
                if t.is_empty() {
                    *error = Some("Enter a title".into());
                    return;
                }
                if self.vault.secrets.iter().any(|s| s.title == t) {
                    *error = Some("A secret with this title already exists".into());
                    return;
                }
                if pw.is_empty() {
                    *error = Some("Enter a password".into());
                    return;
                }
                if pw != pw2 {
                    *error = Some("Passwords don't match".into());
                    return;
                }
                let Some(entry) = self.history.find(entry_id).cloned() else {
                    *error = Some("This item no longer exists".into());
                    return;
                };
                *error = None;
                *busy = true;
                let password = pw.clone();
                let (tx, rx) = channel();
                self.work_rx = Some(rx);
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let mut password = password;
                    let result = match entry.content() {
                        Some((mime, mut data)) => {
                            let r = crypto::seal(&t, &password, &mime, &data).map_err(|e| e.to_string());
                            data.zeroize();
                            r
                        }
                        None => Err("This item's content is missing".into()),
                    };
                    password.zeroize();
                    let _ = tx.send(Work::Sealed { entry, result });
                    ctx.request_repaint();
                });
            }
            Some(Dialog::Unlock { secret_id, pw, error, busy, mode, .. }) => {
                if pw.is_empty() {
                    *error = Some("Enter the password".into());
                    return;
                }
                let Some(secret) = self.vault.find(secret_id).cloned() else {
                    *error = Some("This secret no longer exists".into());
                    return;
                };
                *error = None;
                *busy = true;
                let password = pw.clone();
                let mode = *mode;
                let (tx, rx) = channel();
                self.work_rx = Some(rx);
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let mut password = password;
                    let result = crypto::open(&secret, &password);
                    password.zeroize();
                    let _ = tx.send(Work::Opened { secret, mode, result });
                    ctx.request_repaint();
                });
            }
            Some(Dialog::ConfirmDelete { secret_id, title }) => {
                // The card folds away, then the secret is deleted.
                let (id, title) = (secret_id.clone(), title.clone());
                self.dialog = None;
                self.leave(id, LeaveOp::DeleteSecret { title });
            }
            None => {}
        }
    }

    pub(super) fn poll_work(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.work_rx else { return };
        let Ok(work) = rx.try_recv() else { return };
        self.work_rx = None;
        match work {
            Work::Sealed { entry, result } => match result {
                Ok(secret) => {
                    let title = secret.title.clone();
                    match Vault::mutate(|v| v.secrets.insert(0, secret)) {
                        Ok(()) => {
                            let removed = History::mutate(|h| h.remove(&entry.id));
                            entry.delete_files(true);
                            let _ = ipc::send(&Request::ClearIfHash { hash: entry.hash.clone() });
                            self.wipe_dialog();
                            self.dialog = None;
                            self.reload_history();
                            self.reload_vault();
                            match removed {
                                Ok(_) => self.toast(format!("Moved \"{title}\" to Secret"), false),
                                Err(e) => self.toast(
                                    format!("Saved to Secret, but couldn't remove it from Clipboard: {e}"),
                                    true,
                                ),
                            }
                        }
                        Err(e) => self.dialog_error(format!("Couldn't save the vault: {e}")),
                    }
                }
                Err(e) => self.dialog_error(e),
            },
            Work::Opened { secret, mode, result } => match result {
                Ok(plain) => {
                    let data = B64.encode(&plain.data[..]);
                    let paste = mode == UnlockMode::Copy && self.settings.secret_paste_on_unlock;
                    let req = Request::CopyRaw {
                        mime: plain.mime.clone(),
                        data,
                        secret: mode == UnlockMode::Copy,
                        add_to_history: mode == UnlockMode::MoveToClipboard,
                        paste,
                    };
                    let sent = ipc::send(&req);
                    drop(plain);
                    match sent {
                        Ok(r) if r.ok => {
                            self.wipe_dialog();
                            self.dialog = None;
                            if mode == UnlockMode::MoveToClipboard {
                                let id = secret.id.clone();
                                let removed = Vault::mutate(|v| v.secrets.retain(|s| s.id != id));
                                self.reload_vault();
                                self.reload_history();
                                match removed {
                                    Ok(()) => {
                                        self.toast(format!("Moved \"{}\" to Clipboard", secret.title), false)
                                    }
                                    Err(e) => self
                                        .toast(format!("Copied, but couldn't remove the secret: {e}"), true),
                                }
                            } else if paste {
                                self.close();
                            } else {
                                let secs = self.settings.secret_clear_seconds;
                                let msg = if secs > 0 {
                                    format!("Copied — clears in {secs}s")
                                } else {
                                    "Copied".to_string()
                                };
                                self.toast(msg, false);
                            }
                        }
                        Ok(r) => self.dialog_error(r.error.unwrap_or_else(|| "Copy failed".into())),
                        Err(_) => self.dialog_error("Pouch's background service isn't running".into()),
                    }
                }
                Err(CryptoError::WrongPassword) => {
                    if let Some(Dialog::Unlock { error, busy, shake, pw, .. }) = &mut self.dialog {
                        *error = Some("Incorrect password".into());
                        *busy = false;
                        *shake = Some(Instant::now());
                        pw.zeroize();
                        pw.clear();
                    }
                }
                Err(e) => self.dialog_error(e.to_string()),
            },
        }
        ctx.request_repaint();
    }

    pub(super) fn dialog_error(&mut self, msg: String) {
        match &mut self.dialog {
            Some(Dialog::Seal { error, busy, .. }) | Some(Dialog::Unlock { error, busy, .. }) => {
                *error = Some(msg);
                *busy = false;
            }
            _ => self.toast(msg, true),
        }
    }
}

fn field_label(ui: &mut Ui, label: &str, counter: Option<(usize, usize)>, pal: &Palette) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(12.5).color(pal.text2));
        if let Some((n, max)) = counter {
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(egui::RichText::new(format!("{n}/{max}")).size(11.5).color(pal.text3));
            });
        }
    });
}

fn password_field(
    ui: &mut Ui,
    value: &mut String,
    show: &mut bool,
    hint: &str,
    busy: bool,
    pal: &Palette,
    fs: f32,
) -> egui::Response {
    let w = ui.available_width();
    let resp = ui.add_enabled(
        !busy,
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .password(!*show)
            .char_limit(PASSWORD_MAX)
            .desired_width(w)
            .margin(Margin { left: 10, right: 36, top: 8, bottom: 8 })
            .font(regular(14.0 * fs)),
    );
    let eye = Rect::from_center_size(pos2(resp.rect.right() - 18.0, resp.rect.center().y), vec2(26.0, 26.0));
    let er = ui.interact(eye, resp.id.with("eye"), Sense::click());
    if er.hovered() {
        ui.painter().rect_filled(eye, 4, pal.subtle_hover);
    }
    icons::paint(ui.painter(), eye.shrink(5.0), if *show { Icon::EyeOff } else { Icon::Eye }, pal.text2);
    if er.on_hover_text(if *show { "Hide password" } else { "Show password" }).clicked() {
        *show = !*show;
    }
    resp
}

/// [Cancel] [Primary] row. Returns (cancel clicked, primary clicked).
fn dialog_buttons(ui: &mut Ui, pal: &Palette, primary: &str, busy: bool, danger: bool) -> (bool, bool) {
    let mut cancel = false;
    let mut ok = false;
    let w = (ui.available_width() - 8.0) / 2.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let c = ui.add_enabled(
            !busy,
            egui::Button::new(egui::RichText::new("Cancel").color(pal.text))
                .fill(pal.field)
                .stroke(Stroke::new(1.0, pal.stroke))
                .corner_radius(4)
                .min_size(vec2(w, 32.0)),
        );
        cancel = c.clicked();
        let fill = if danger {
            if pal.dark {
                Color32::from_rgb(196, 43, 28)
            } else {
                pal.danger
            }
        } else {
            pal.accent
        };
        let text_color = if danger { Color32::WHITE } else { pal.on_accent };
        let b = ui.add_enabled(
            !busy,
            egui::Button::new(egui::RichText::new(primary).color(text_color))
                .fill(fill)
                .corner_radius(4)
                .min_size(vec2(w, 32.0)),
        );
        ok = b.clicked();
        if busy {
            let c = pos2(b.rect.left() + 18.0, b.rect.center().y);
            motion::spinner(ui.painter(), c, 6.0, text_color, ui.ctx());
        }
    });
    (cancel, ok)
}
