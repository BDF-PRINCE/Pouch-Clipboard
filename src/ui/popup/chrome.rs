//! The popup's frame: background, top bar (tabs, settings, close) and
//! keyboard shortcuts.

use super::*;

const TAB_W: f32 = 42.0;

/// The search box of a list tab.
pub(super) fn search_id(tab: Tab) -> Id {
    Id::unique(("pouch-search", tab_index(tab)))
}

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
        let i = tab_index(self.tab) as f32;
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
        let tab_step = std::mem::take(&mut self.tab_step);
        let (esc, up, down, enter, del, find, pin, menu_key, typed, tabs) = ctx.input(|i| {
            let ctrl = i.modifiers.command;
            let tabs = if ctrl && i.key_pressed(Key::Num1) {
                Some(Tab::Clipboard)
            } else if ctrl && i.key_pressed(Key::Num2) {
                Some(Tab::Secret)
            } else if ctrl && i.key_pressed(Key::Num3) {
                Some(Tab::Emoji)
            } else {
                None
            };
            let typed = i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if !t.trim().is_empty()));
            (
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Delete),
                ctrl && i.key_pressed(Key::F),
                ctrl && i.key_pressed(Key::P),
                i.modifiers.shift && i.key_pressed(Key::F10),
                typed,
                tabs,
            )
        });
        if esc {
            if self.menu.is_some() {
                self.close_menu();
            } else if self.skin_picker {
                self.skin_picker = false;
            } else if self.dialog.is_some() {
                if !self.dialog_busy() {
                    self.dialog = None;
                }
            } else if !self.query().is_empty() {
                // Esc clears the search first, then closes.
                self.query_mut().clear();
                self.selected = None;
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
        } else if tab_step != 0 {
            self.set_tab(tab_after(self.tab, tab_step));
        }

        // Typing (or Ctrl+F) goes to the search box; the arrow keys go back
        // to the list, so Delete and Enter act on the selected card.
        let search = search_id(self.tab);
        let searching = ctx.memory(|m| m.has_focus(search));
        if self.tab != Tab::Emoji && !searching && (find || (typed && ctx.memory(|m| m.focused().is_none())))
        {
            ctx.memory_mut(|m| m.request_focus(search));
        }
        if (up || down) && searching {
            ctx.memory_mut(|m| m.surrender_focus(search));
        }

        let rows = self.visible();
        let len = rows.len();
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
        // Enter while searching picks the first match.
        let target = self.selected.or(if enter && !self.query().is_empty() { Some(0) } else { None });
        let Some(&idx) = target.and_then(|s| rows.get(s)) else { return };
        // Shift+F10 opens the selected item's menu, as on Windows.
        if menu_key && self.selected.is_some() {
            let target = match self.tab {
                Tab::Clipboard => {
                    let e = &self.history.entries[idx];
                    Some(menu::MenuTarget::Entry { id: e.id.clone(), pinned: e.pinned })
                }
                Tab::Secret => Some(menu::MenuTarget::Secret { id: self.vault.secrets[idx].id.clone() }),
                Tab::Emoji => None,
            };
            if let (Some(t), Some(r)) = (target, self.selected_rect) {
                self.open_menu(ctx, t, r.left_top() + vec2(40.0, 28.0));
                return;
            }
        }
        match self.tab {
            Tab::Clipboard => {
                let id = self.history.entries[idx].id.clone();
                if enter {
                    self.actions.push(Action::CopyEntry(id));
                } else if pin && self.selected.is_some() {
                    self.actions.push(Action::TogglePin(id));
                } else if del && !searching && self.selected.is_some() {
                    self.actions.push(Action::Remove(id));
                }
            }
            Tab::Secret => {
                if enter {
                    let id = self.vault.secrets[idx].id.clone();
                    self.actions.push(Action::AskUnlock(id, UnlockMode::Copy));
                }
            }
            Tab::Emoji => {}
        }
    }

    /// The search row of the Clipboard and Secret tabs. Returns true when
    /// the search text changed.
    pub(super) fn list_search(&mut self, ui: &mut Ui, hint: &str) -> bool {
        let pal = self.pal;
        let fs = self.settings.font_scale;
        let id = search_id(self.tab);
        let rect = Rect::from_min_size(
            ui.cursor().min + vec2(PAD, 2.0),
            vec2(ui.available_width() - PAD * 2.0, 34.0),
        );
        let has_text = !self.query().is_empty();
        let mut search_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let te = egui::TextEdit::singleline(self.query_mut())
            .id(id)
            .hint_text(hint)
            .desired_width(rect.width())
            .margin(Margin { left: 32, right: if has_text { 32 } else { 8 }, top: 7, bottom: 7 })
            .font(regular(14.0 * fs));
        let mut changed = search_ui.add(te).changed();
        icons::paint(
            ui.painter(),
            Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), vec2(15.0, 15.0)),
            Icon::Search,
            pal.text2,
        );
        if has_text {
            let x = Rect::from_center_size(pos2(rect.right() - 17.0, rect.center().y), vec2(24.0, 24.0));
            let resp = ui.interact(x, id.with("clear"), Sense::click());
            let h = motion::hover(ui.ctx(), resp.id.with("hover"), resp.hovered());
            if h > 0.0 {
                ui.painter().rect_filled(x, 4, pal.subtle_hover.gamma_multiply(h));
            }
            icons::paint(ui.painter(), x.shrink(7.0), Icon::Close, pal.text2);
            if resp.on_hover_text("Clear search (Esc)").clicked() {
                self.query_mut().clear();
                changed = true;
            }
        }
        ui.advance_cursor_after_rect(rect.expand2(vec2(0.0, 4.0)));
        if changed {
            self.selected = None;
        }
        changed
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

    /// "Clear all", which has to be held down for [`HOLD_TIME`]: water fills
    /// it from the left while it's held and drains back when let go. Returns
    /// true once it's full.
    pub(super) fn hold_to_clear(&mut self, ui: &mut Ui, header: Rect) -> bool {
        let ctx = ui.ctx().clone();
        let pal = self.pal;
        let hint_left = self.clear_hint.map(|at| 1.6 - at.elapsed().as_secs_f32()).unwrap_or(0.0);
        let hinting = self.clear_hold > 0.0 || hint_left > 0.0;
        let label = if hinting { "Hold to clear" } else { "Clear all" };
        let g = ui.painter().layout_no_wrap(label.into(), regular(13.0 * self.settings.font_scale), pal.text);
        let r = Rect::from_min_size(
            pos2(header.right() - PAD - g.size().x - 16.0, header.center().y - 14.0),
            vec2(g.size().x + 16.0, 28.0),
        );
        let resp = ui.interact(r, ui.scope_id().with("clear-all"), Sense::click());
        // Tracked from the raw pointer, not egui's click/drag guess (which
        // gives up on a press that doesn't move for a while): pressed on the
        // button, still down, still over it. Sliding off counts as letting go.
        let (pressed, down, pos) =
            ctx.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.interact_pos()));
        let over = pos.is_some_and(|p| r.contains(p));
        if pressed && resp.contains_pointer() && self.clear_press.is_none() {
            self.clear_press = Some((Instant::now(), self.clear_hold));
        }
        if !down || !over {
            self.clear_press = None;
        }
        let holding = self.clear_press.is_some();
        let dt = ctx.input(|i| i.stable_dt).min(1.0 / 30.0);
        self.clear_hold = match self.clear_press {
            // Measured in real time, so it's always exactly HOLD_TIME.
            Some((at, from)) => {
                self.clear_hint = Some(Instant::now());
                (from + at.elapsed().as_secs_f32() / HOLD_TIME).min(1.0)
            }
            None if motion::enabled() => (self.clear_hold - dt / 0.35).max(0.0),
            None => 0.0,
        };

        let p = ui.painter();
        let h = motion::hover(&ctx, resp.id.with("hover"), resp.hovered());
        let track = motion::presence(&ctx, resp.id.with("track"), hinting, motion::FAST);
        let bg = mix(pal.subtle_hover.gamma_multiply(h), with_alpha(pal.accent, 0.10), track);
        p.rect_filled(r, 4, bg);
        let t = self.started.elapsed().as_secs_f32();
        paint_water(p, r, 4.0, self.clear_hold, t, pal.accent);
        if track > 0.0 {
            p.rect_stroke(r, 4, Stroke::new(1.0, with_alpha(pal.accent, 0.45 * track)), StrokeKind::Inside);
        }
        p.galley(r.center() - g.size() / 2.0, g, pal.text);

        if holding || self.clear_hold > 0.0 {
            ctx.request_repaint();
        } else if hint_left > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f32(hint_left));
        } else {
            self.clear_hint = None;
        }
        if holding && self.clear_hold >= 1.0 {
            self.clear_press = None;
            self.clear_hold = 0.0;
            self.clear_hint = None;
            return true;
        }
        false
    }
}

/// Liquid filling `rect` from the left up to `level` (0 → 1): a rippling
/// front with a lighter wave just ahead of it, clipped to the rounded corners.
fn paint_water(p: &egui::Painter, rect: Rect, radius: f32, level: f32, time: f32, color: Color32) {
    if level <= 0.0 {
        return;
    }
    const ROWS: u32 = 18;
    let front = rect.left() + rect.width() * level;
    // Calm when nearly empty or full, choppiest in between.
    let amp = 2.6 * (level * (1.0 - level) * 4.0).clamp(0.3, 1.0);
    // How far a rounded corner cuts into row `y`.
    let inset = |y: f32| {
        let d = (y - rect.top()).min(rect.bottom() - y);
        if d >= radius {
            0.0
        } else {
            radius - (radius * radius - (radius - d).powi(2)).max(0.0).sqrt()
        }
    };
    let deep = with_alpha(color, 0.55);
    let light = with_alpha(mix(color, Color32::WHITE, 0.35), 0.75);
    // (strength, speed, phase, lead): the back wave runs a little ahead.
    for (strength, speed, phase, lead) in [(0.45, 4.4, 1.9, 3.0), (1.0, 3.0, 0.0, 0.0)] {
        let mut mesh = egui::Mesh::default();
        for i in 0..=ROWS {
            let f = i as f32 / ROWS as f32;
            let y = rect.top() + rect.height() * f;
            let k = f * std::f32::consts::TAU;
            let wave =
                amp * (0.7 * (k + time * speed + phase).sin() + 0.3 * (2.0 * k - time * speed * 0.6).sin());
            let ins = inset(y);
            let l = rect.left() + ins;
            let r =
                (front + lead * level.min(1.0 - level).max(0.0) * 2.0 + wave).clamp(l, rect.right() - ins);
            mesh.colored_vertex(pos2(l, y), deep.gamma_multiply(strength));
            mesh.colored_vertex(pos2(r, y), light.gamma_multiply(strength));
        }
        for i in 0..ROWS {
            let a = i * 2;
            mesh.add_triangle(a, a + 1, a + 2);
            mesh.add_triangle(a + 1, a + 3, a + 2);
        }
        p.add(mesh);
    }
}
