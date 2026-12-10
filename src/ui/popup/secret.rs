//! The Secret tab: one locked card per vault entry.

use super::*;

impl Popup {
    pub(super) fn secret_tab(&mut self, ui: &mut Ui) {
        if !self.vault.secrets.is_empty() {
            self.list_search(ui, "Search secrets");
        }
        let rows = self.visible();
        self.section_header(ui, "Secret", Some(rows.len()));
        if !self.vault.secrets.is_empty() && rows.is_empty() {
            self.empty_state(ui, Icon::Search, "No matches", "No secret has a title like that.");
            return;
        }
        if self.vault.secrets.is_empty() {
            self.empty_state(
                ui,
                Icon::Lock,
                "No secrets yet",
                "Right-click an item in Clipboard and choose \"Move to secret\". It will be encrypted with its own password.",
            );
            return;
        }
        let vault = Rc::clone(&self.vault);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            Frame::NONE
                .inner_margin(Margin { left: PAD as i8, right: PAD as i8, top: 2, bottom: PAD as i8 })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (i, &idx) in rows.iter().enumerate() {
                        self.secret_card(ui, &vault.secrets[idx], i);
                    }
                });
        });
    }

    pub(super) fn secret_card(&mut self, ui: &mut Ui, s: &Secret, i: usize) {
        let selected = self.selected == Some(i);
        let width = ui.available_width();
        let ctx = ui.ctx().clone();
        let m = self.card_motion(&ctx, &s.id, i);
        let leaving = self.is_leaving(&s.id);
        let sense = if leaving { Sense::hover() } else { Sense::click() };
        let (slot, resp) = ui.allocate_exact_size(vec2(width, 50.0 * m.size), sense);
        ui.add_space(GAP * m.size);
        let rect = Rect::from_min_size(slot.min, vec2(width, 50.0));
        if selected {
            self.selected_rect = Some(rect);
        }
        if selected && self.scroll_to_selected {
            ui.scroll_to_rect(rect, None);
            self.scroll_to_selected = false;
        }
        if !ui.is_rect_visible(slot) || m.size <= 0.001 {
            return;
        }
        let id = resp.id;
        let hover = motion::hover(
            &ctx,
            id.with("hover"),
            !leaving && (resp.hovered() || self.menu.as_ref().is_some_and(|m| m.target.id() == s.id)),
        );
        let press = motion::hover(&ctx, id.with("press"), resp.is_pointer_button_down_on());
        let sel = motion::presence(&ctx, id.with("sel"), selected, motion::FAST);

        let mut card = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        card.multiply_opacity(m.opacity());
        let scale = (1.0 - 0.018 * press) * (0.97 + 0.03 * m.size.max(m.leave));
        let tf = motion::scale_about(rect.center(), scale, vec2(m.leave * 28.0, (1.0 - m.enter) * 16.0));
        card.set_clip_rect(motion::clip_for(tf, slot.expand(3.0).intersect(ui.clip_rect())));
        card.with_visual_transform(tf, |cui| {
            let pal = self.pal;
            let p = cui.painter().clone();
            p.rect_filled(rect, 6, mix(mix(pal.card, pal.card_hover, hover), pal.card_press, press));
            if hover > 0.0 {
                if let Some(ptr) = ctx.pointer_latest_pos() {
                    let light = if pal.dark { mix(Color32::WHITE, pal.accent, 0.35) } else { pal.accent };
                    let strength = if pal.dark { 0.10 } else { 0.08 };
                    motion::spotlight(&p, rect, 6.0, ptr, with_alpha(light, strength), hover);
                }
            }
            let edge =
                mix(pal.stroke, with_alpha(pal.accent, if pal.dark { 0.38 } else { 0.30 }), hover * 0.7);
            p.rect_stroke(rect, 6, Stroke::new(1.0, edge), StrokeKind::Inside);
            if sel > 0.0 {
                p.rect_stroke(
                    rect.expand(1.0 + (1.0 - sel) * 3.0),
                    7,
                    Stroke::new(2.0, pal.text.gamma_multiply(sel)),
                    StrokeKind::Outside,
                );
            }
            let icon_rect =
                Rect::from_min_size(pos2(rect.left() + PAD, rect.center().y - 14.0), vec2(28.0, 28.0));
            p.rect_filled(icon_rect, 6, with_alpha(pal.accent, 0.18 + 0.10 * hover));
            // The lock lifts a little on hover, as if about to open.
            let lift = Rect::from_center_size(
                icon_rect.center() - vec2(0.0, 1.5 * hover),
                icon_rect.shrink(6.0).size(),
            );
            icons::paint(&p, lift, Icon::Lock, pal.accent);

            // Title only: precisely nothing under it.
            let max_w = width - PAD - 28.0 - 12.0 - 40.0;
            let mut job = LayoutJob::single_section(
                s.title.clone(),
                TextFormat {
                    font_id: medium(14.0 * self.settings.font_scale),
                    color: pal.text,
                    ..Default::default()
                },
            );
            job.wrap = TextWrapping {
                max_width: max_w,
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            };
            let g = p.layout_job(job);
            p.galley(pos2(icon_rect.right() + 12.0, rect.center().y - g.size().y / 2.0), g, pal.text);

            // Auto-pinned
            let pin = Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(16.0, 16.0));
            icons::paint(&p, pin, Icon::Pin, mix(pal.text2, pal.accent, hover));
        });
        if leaving {
            return;
        }

        if resp.secondary_clicked() {
            let at = ctx.pointer_interact_pos().unwrap_or(rect.center());
            self.open_menu(&ctx, menu::MenuTarget::Secret { id: s.id.clone() }, at + vec2(2.0, 2.0));
        }
        if resp.clicked() {
            self.actions.push(Action::AskUnlock(s.id.clone(), UnlockMode::Copy));
        }
    }
}
