//! What happens when the user picks something: copy, paste, remove, open a
//! dialog, close.

use super::*;

impl Popup {
    pub(super) fn run_action(&mut self, action: Action) {
        match action {
            Action::Close => self.close(),
            Action::OpenSettings => {
                if ipc::send(&Request::OpenSettings).is_err() {
                    let _ = std::process::Command::new(util::exe_path()).arg("settings-ui").spawn();
                }
                self.close();
            }
            Action::CopyEntry(id) => {
                let close = self.settings.close_on_select;
                let paste = self.settings.paste_on_select && close;
                match ipc::send(&Request::CopyEntry { id: id.clone(), paste }) {
                    Ok(r) if r.ok => {}
                    Ok(r) => {
                        self.toast(r.error.unwrap_or_else(|| "Copy failed".into()), true);
                        return;
                    }
                    Err(_) => {
                        // Daemon not running: fall back to wl-copy.
                        if let Some(e) = self.history.find(&id) {
                            if let Some((mime, data)) = e.content() {
                                fallback_copy(&mime, &data);
                            }
                        }
                    }
                }
                if close {
                    self.close();
                } else {
                    self.toast("Copied", false);
                    self.reload_history();
                }
            }
            // The card folds away first; `finish_leaving` removes the item.
            Action::Remove(id) => self.leave(id, LeaveOp::RemoveEntry),
            Action::TogglePin(id) => match History::mutate(|h| h.toggle_pin(&id)) {
                Ok(Some(pinned)) => {
                    self.toast(if pinned { "Pinned" } else { "Unpinned" }, false);
                    self.reload_history();
                    // Keep the same entry selected now that it moved.
                    if let Some(sel) = self.selected {
                        let rows = self.visible();
                        self.selected =
                            rows.iter().position(|&i| self.history.entries[i].id == id).or(Some(sel));
                        self.scroll_to_selected = true;
                    }
                }
                Ok(None) => {}
                Err(e) => self.toast(format!("Couldn't pin it: {e}"), true),
            },
            Action::ClearAll => {
                if self.clearing.is_none() {
                    self.clearing_ids =
                        self.history.entries.iter().filter(|e| !e.pinned).map(|e| e.id.clone()).collect();
                    self.clearing = Some(Instant::now());
                    self.selected = None;
                    if !motion::enabled() {
                        self.finish_leaving();
                    }
                }
            }
            Action::AskSeal(id) => {
                self.dialog_at = Instant::now();
                self.dialog = Some(Dialog::Seal {
                    entry_id: id,
                    title: String::new(),
                    pw: String::new(),
                    pw2: String::new(),
                    show: false,
                    error: None,
                    busy: false,
                    focused: false,
                });
            }
            Action::AskUnlock(id, mode) => {
                if let Some(s) = self.vault.find(&id) {
                    self.dialog_at = Instant::now();
                    self.dialog = Some(Dialog::Unlock {
                        secret_id: id,
                        title: s.title.clone(),
                        mode,
                        pw: String::new(),
                        show: false,
                        error: None,
                        busy: false,
                        shake: None,
                        focused: false,
                    });
                }
            }
            Action::AskDelete(id) => {
                if let Some(s) = self.vault.find(&id) {
                    self.dialog_at = Instant::now();
                    self.dialog = Some(Dialog::ConfirmDelete { secret_id: id, title: s.title.clone() });
                }
            }
            Action::PickEmoji(e) => {
                if let Err(err) = store::push_recent_emoji(&e, self.settings.emoji_recent_count) {
                    eprintln!("pouch: couldn't save recent emoji: {err}");
                }
                self.emoji_recent = store::load_recent_emoji();
                let close = self.settings.emoji_close_on_pick;
                let paste = close && self.settings.paste_on_select;
                let req = Request::CopyRaw {
                    mime: "text/plain;charset=utf-8".into(),
                    data: B64.encode(e.as_bytes()),
                    secret: false,
                    add_to_history: false,
                    paste,
                };
                if ipc::send(&req).is_err() {
                    fallback_copy("text/plain", e.as_bytes());
                }
                if close {
                    self.close();
                } else {
                    self.toast(format!("Copied {e}"), false);
                }
            }
        }
    }

    pub(super) fn paint_toast(&mut self, ui: &Ui, full: Rect) {
        let Some((msg, at, error)) = &self.toast else { return };
        let t = at.elapsed().as_secs_f32();
        let life = 2.4;
        if t > life {
            self.toast = None;
            return;
        }
        // Springs up into place, then sinks and fades away.
        let rise = motion::spring((t / 0.45).min(1.0));
        let out = motion::ease_in_out_cubic(((t - (life - 0.35)) / 0.35).clamp(0.0, 1.0));
        let alpha = (t / 0.12).min(1.0) * (1.0 - out);
        let p = ui.painter();
        let accent = if *error { self.pal.danger } else { self.pal.accent };
        let g = p.layout(msg.clone(), regular(13.0), self.pal.text, full.width() - 80.0);
        let size = g.size() + vec2(48.0, 16.0);
        let y = full.bottom() - 30.0 + (1.0 - rise) * 26.0 + out * 10.0;
        let rect = Rect::from_center_size(pos2(full.center().x, y), size * (0.92 + 0.08 * rise.min(1.0)));
        let shadow = egui::epaint::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(((if self.pal.dark { 90.0 } else { 30.0 }) * alpha) as u8),
        };
        p.add(shadow.as_shape(rect, CornerRadius::same(8)));
        p.rect_filled(rect, 8, self.pal.menu.gamma_multiply(alpha));
        motion::glow(
            p,
            rect,
            8.0,
            pos2(rect.left() + 18.0, rect.center().y),
            vec2(80.0, 40.0),
            with_alpha(accent, 0.18 * alpha),
        );
        p.rect_stroke(rect, 8, Stroke::new(1.0, self.pal.stroke.gamma_multiply(alpha)), StrokeKind::Inside);
        let icon = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(13.0, 13.0));
        icons::paint(p, icon, if *error { Icon::Info } else { Icon::Check }, accent.gamma_multiply(alpha));
        p.galley(
            pos2(rect.left() + 32.0, rect.center().y - g.size().y / 2.0),
            g,
            self.pal.text.gamma_multiply(alpha),
        );
        ui.ctx().request_repaint();
    }
}

#[cfg(windows)]
fn fallback_copy(mime: &str, data: &[u8]) {
    let _ = crate::clip::set(mime, data.to_vec(), false);
}

#[cfg(unix)]
fn fallback_copy(mime: &str, data: &[u8]) {
    use std::io::Write;
    let mut cmd = std::process::Command::new("wl-copy");
    if mime.starts_with("image/") {
        cmd.args(["--type", mime]);
    }
    if let Ok(mut child) = cmd.stdin(std::process::Stdio::piped()).spawn() {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(data);
        }
        let _ = child.wait();
    }
}
