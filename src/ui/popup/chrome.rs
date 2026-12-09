//! The popup's frame: background, top bar (tabs, settings, close) and
//! keyboard shortcuts.

use super::*;

const TAB_W: f32 = 42.0;

impl Popup {
    pub(super) fn paint_background(&self, ui: &Ui, rect: Rect) {
        let p = ui.painter();
        let r = CornerRadius::same(self.settings.corner_radius.round() as u8);
        let pal = &self.pal;
        let tint_dark = |a: f32| {
            if pal.dark {
                Color32::from_rgba_unmultiplied(28, 28, 28, (a * 255.0) as u8)
            } else {
                Color32::from_rgba_unmultiplied(245, 245, 245, (a * 255.0) as u8)
            }
        };
        match (&self.backdrop, self.settings.background) {
            (Some(tex), BackgroundMode::Image) => {
                egui::Image::new((tex.id(), rect.size())).corner_radius(r).paint_at(ui, rect);
                let dim = self.settings.active_bg().map(|b| b.dim).unwrap_or(0.3);
                p.rect_filled(rect, r, tint_dark(dim));
            }
            (Some(tex), BackgroundMode::GlobalBlur) => {
                egui::Image::new((tex.id(), rect.size())).corner_radius(r).paint_at(ui, rect);
                p.rect_filled(rect, r, tint_dark(self.settings.global_blur_tint));
            }
            (None, BackgroundMode::GlobalBlur) => {
                // Live compositor blur shows through the translucent tint.
                p.rect_filled(rect, r, tint_dark(self.settings.global_blur_tint));
            }
            _ => {
                p.rect_filled(rect, r, pal.panel);
            }
        }
        // Ambient light: a soft accent glow that drifts to sit above the active tab.
        let ctx = ui.ctx();
        let glow_x =
            motion::tween(ctx, Id::unique("popup-glow-x"), self.tab_x(), 0.5, motion::ease_in_out_cubic);
        let opened = motion::ease_out_cubic(motion::since(ctx, self.started, 0.05, 0.6));
        let strength = if pal.dark { 0.16 } else { 0.10 } * opened;
        motion::glow(
            p,
            rect,
            self.settings.corner_radius,
            pos2(rect.left() + glow_x, rect.top() - 30.0),
            vec2(rect.width() * 0.62, 150.0),
            with_alpha(pal.accent, strength),
        );
        p.rect_stroke(rect.shrink(0.5), r, Stroke::new(1.0, pal.stroke), StrokeKind::Inside);
    }

    /// Center x of the active tab button, relative to the popup's left edge.
    fn tab_x(&self) -> f32 {
        let i = match self.tab {
            Tab::Clipboard => 0.0,
            Tab::Secret => 1.0,
            Tab::Emoji => 2.0,
        };
        // Bar inset + half a button, then one button + item spacing per tab.
        8.0 + TAB_W / 2.0 + i * (TAB_W + 8.0)
    }

    pub(super) fn top_bar(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let bar = Rect::from_min_size(ui.min_rect().min, vec2(ui.available_width(), 46.0));
        let mut bar_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bar.shrink2(vec2(8.0, 6.0)))
                .layout(egui::Layout::left_to_right(Align::Center)),
        );
        let tabs = [
            (Tab::Clipboard, Icon::Clipboard, "Clipboard"),
            (Tab::Secret, Icon::Lock, "Secret"),
            (Tab::Emoji, Icon::Smiley, "Emoji"),
        ];
        let ctx = ui.ctx().clone();
        // The selection (card + accent pill) glides between tabs; the pill
        // stretches while it travels, like Windows 11's.
        let active_x = bar_ui.cursor().min.x + (self.tab_x() - 8.0 - TAB_W / 2.0);
        let sel_x = motion::tween(
            &ctx,
            Id::unique("tab-sel-x"),
            active_x,
            motion::NORMAL + 0.04,
            motion::ease_out_cubic,
        );
        let travel = (sel_x - active_x).abs();
        let first = bar_ui.cursor().min;
        let sel_rect = Rect::from_min_size(
            pos2(sel_x, first.y + (bar_ui.available_height() - 34.0) / 2.0),
            vec2(TAB_W, 34.0),
        );
        bar_ui.painter().rect_filled(sel_rect, 4, pal.card);
        let pill_w = 16.0 + (travel * 0.6).min(26.0);
        let pill =
            Rect::from_center_size(pos2(sel_rect.center().x, sel_rect.bottom() - 1.5), vec2(pill_w, 3.0));
        bar_ui.painter().rect_filled(pill, 2, pal.accent);

        let mut picked = None;
        for (tab, icon, label) in tabs {
            let (rect, resp) = bar_ui.allocate_exact_size(vec2(TAB_W, 34.0), Sense::click());
            let active = self.tab == tab;
            let h = motion::hover(&ctx, resp.id.with("hover"), resp.hovered() && !active);
            if h > 0.0 {
                bar_ui.painter().rect_filled(rect, 4, pal.subtle_hover.gamma_multiply(h));
            }
            let on = motion::presence(&ctx, resp.id.with("on"), active, motion::NORMAL);
            let press = motion::hover(&ctx, resp.id.with("press"), resp.is_pointer_button_down_on());
            let size = 18.0 * (1.0 - 0.12 * press) * (1.0 + 0.06 * on);
            let ir = Rect::from_center_size(rect.center() - vec2(0.0, 1.0 + on), vec2(size, size));
            icons::paint(bar_ui.painter(), ir, icon, mix(pal.text2, pal.text, on));
            if resp.clicked() {
                picked = Some(tab);
            }
            resp.on_hover_text(label);
        }
        if let Some(t) = picked {
            self.set_tab(t);
        }

        bar_ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let close = icons::icon_button(ui, Icon::Close, vec2(34.0, 34.0), pal.text, pal.subtle_hover);
            if close.on_hover_text("Close (Esc)").clicked() {
                self.actions.push(Action::Close);
            }
            let gear = icons::icon_button(ui, Icon::Gear, vec2(34.0, 34.0), pal.text, pal.subtle_hover);
            if gear.on_hover_text("Settings").clicked() {
                self.actions.push(Action::OpenSettings);
            }
        });
        ui.advance_cursor_after_rect(bar);
    }

    pub(super) fn keyboard(&mut self, ctx: &egui::Context) {
        let (esc, up, down, enter, del, tabs) = ctx.input(|i| {
            let ctrl = i.modifiers.ctrl;
            let tabs = if ctrl && i.key_pressed(Key::Num1) {
                Some(Tab::Clipboard)
            } else if ctrl && i.key_pressed(Key::Num2) {
                Some(Tab::Secret)
            } else if ctrl && i.key_pressed(Key::Num3) {
                Some(Tab::Emoji)
            } else {
                None
            };
            (
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Delete),
                tabs,
            )
        });
        if esc {
            if self.skin_picker {
                self.skin_picker = false;
            } else if self.dialog.is_some() {
                if !self.dialog_busy() {
                    self.dialog = None;
                }
            } else {
                self.actions.push(Action::Close);
            }
            return;
        }
        if self.dialog.is_some() {
            return;
        }
        if let Some(t) = tabs {
            self.set_tab(t);
        }
        let len = match self.tab {
            Tab::Clipboard => self.history.entries.len(),
            Tab::Secret => self.vault.secrets.len(),
            Tab::Emoji => 0,
        };
        if len == 0 {
            return;
        }
        if down {
            self.selected = Some(self.selected.map(|s| (s + 1).min(len - 1)).unwrap_or(0));
        }
        if up {
            self.selected = Some(self.selected.map(|s| s.saturating_sub(1)).unwrap_or(0));
        }
        if up || down {
            self.scroll_to_selected = true;
        }
        if let Some(sel) = self.selected {
            if enter {
                match self.tab {
                    Tab::Clipboard => {
                        if let Some(e) = self.history.entries.get(sel) {
                            self.actions.push(Action::CopyEntry(e.id.clone()));
                        }
                    }
                    Tab::Secret => {
                        if let Some(s) = self.vault.secrets.get(sel) {
                            self.actions.push(Action::AskUnlock(s.id.clone(), UnlockMode::Copy));
                        }
                    }
                    Tab::Emoji => {}
                }
            }
            if del && self.tab == Tab::Clipboard {
                if let Some(e) = self.history.entries.get(sel) {
                    self.actions.push(Action::Remove(e.id.clone()));
                }
            }
        }
    }

    pub(super) fn section_header(&self, ui: &mut Ui, title: &str, count: Option<usize>) -> Rect {
        let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 34.0));
        let p = ui.painter();
        let galley =
            p.layout_no_wrap(title.to_string(), medium(14.0 * self.settings.font_scale), self.pal.text);
        let tpos = pos2(rect.left() + PAD + 2.0, rect.center().y - galley.size().y / 2.0);
        let tw = galley.size().x;
        p.galley(tpos, galley, self.pal.text);
        if let Some(n) = count {
            // The count rolls smoothly when items come and go.
            let shown = motion::tween(
                ui.ctx(),
                Id::unique(("count", title)),
                n as f32,
                motion::NORMAL,
                motion::ease_out_cubic,
            );
            let n = shown.round() as usize;
            let txt = p.layout_no_wrap(n.to_string(), regular(11.0), self.pal.text2);
            let bw = txt.size().x + 12.0;
            let badge =
                Rect::from_min_size(pos2(tpos.x + tw + 8.0, rect.center().y - 9.0), vec2(bw.max(20.0), 18.0));
            p.rect_filled(badge, 9, self.pal.card_hover);
            p.galley(badge.center() - txt.size() / 2.0, txt, self.pal.text2);
        }
        ui.advance_cursor_after_rect(rect);
        rect
    }

    pub(super) fn text_link(&self, ui: &mut Ui, rect: Rect, label: &str) -> egui::Response {
        let p = ui.painter();
        let g = p.layout_no_wrap(label.to_string(), regular(13.0 * self.settings.font_scale), self.pal.text);
        let r = Rect::from_min_size(
            pos2(rect.right() - PAD - g.size().x - 16.0, rect.center().y - 14.0),
            vec2(g.size().x + 16.0, 28.0),
        );
        let resp = ui.interact(r, ui.scope_id().with(label), Sense::click());
        let h = motion::hover(ui.ctx(), resp.id.with("hover"), resp.hovered());
        if h > 0.0 {
            ui.painter().rect_filled(r, 4, self.pal.subtle_hover.gamma_multiply(h));
        }
        ui.painter().galley(r.center() - g.size() / 2.0, g, self.pal.text);
        resp
    }
}
