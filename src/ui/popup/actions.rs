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
            Action::Remove(id) => {
                match History::mutate(|h| h.remove(&id)) {
                    Ok(Some(e)) => e.delete_files(false),
                    Ok(None) => {}
                    Err(e) => self.toast(format!("Couldn't remove it: {e}"), true),
                }
                self.reload_history();
            }
            Action::ClearAll => {
                match History::mutate(|h| std::mem::take(&mut h.entries)) {
                    Ok(removed) => removed.iter().for_each(|e| e.delete_files(false)),
                    Err(e) => self.toast(format!("Couldn't clear the history: {e}"), true),
                }
                self.reload_history();
                self.selected = None;
            }
            Action::AskSeal(id) => {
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
        if t > 2.2 {
            self.toast = None;
            return;
        }
        let alpha = if t < 0.15 {
            t / 0.15
        } else if t > 1.8 {
            (2.2 - t) / 0.4
        } else {
            1.0
        };
        let p = ui.painter();
        let color = if *error { self.pal.danger } else { self.pal.text };
        let g = p.layout(msg.clone(), regular(13.0), with_alpha(color, alpha), full.width() - 60.0);
        let size = g.size() + vec2(28.0, 14.0);
        let rect =
            Rect::from_center_size(pos2(full.center().x, full.bottom() - 30.0 - (1.0 - alpha) * 6.0), size);
        p.rect_filled(rect, 6, with_alpha(self.pal.menu, alpha * 0.98));
        p.rect_stroke(rect, 6, Stroke::new(1.0, with_alpha(self.pal.stroke, alpha)), StrokeKind::Inside);
        p.galley(rect.min + vec2(14.0, 7.0), g, color);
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
