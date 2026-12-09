//! The Secret tab: one locked card per vault entry.

use super::*;

impl Popup {
    pub(super) fn secret_tab(&mut self, ui: &mut Ui) {
        self.section_header(ui, "Secret", Some(self.vault.secrets.len()));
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
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for (i, s) in vault.secrets.iter().enumerate() {
                        self.secret_card(ui, s, self.selected == Some(i));
                    }
                });
        });
    }

    pub(super) fn secret_card(&mut self, ui: &mut Ui, s: &Secret, selected: bool) {
        let pal = self.pal;
        let width = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 50.0), Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let fill = if resp.is_pointer_button_down_on() {
            pal.card_press
        } else if resp.hovered() || resp.context_menu_opened() {
            pal.card_hover
        } else {
            pal.card
        };
        let p = ui.painter().clone();
        p.rect_filled(rect, 6, fill);
        p.rect_stroke(rect, 6, Stroke::new(1.0, pal.stroke), StrokeKind::Inside);
        if selected {
            p.rect_stroke(rect.expand(1.0), 7, Stroke::new(2.0, pal.text), StrokeKind::Outside);
        }
        let icon_rect =
            Rect::from_min_size(pos2(rect.left() + PAD, rect.center().y - 14.0), vec2(28.0, 28.0));
        p.rect_filled(icon_rect, 6, with_alpha(pal.accent, 0.18));
        icons::paint(&p, icon_rect.shrink(6.0), Icon::Lock, pal.accent);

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
        icons::paint(&p, pin, Icon::Pin, pal.text2);

        let id = s.id.clone();
        let pal2 = self.pal;
        resp.context_menu(|ui| {
            ui.set_min_width(200.0);
            if menu_item(ui, &pal2, Icon::MoveToClipboard, "Move to clipboard", false) {
                self.actions.push(Action::AskUnlock(id.clone(), UnlockMode::MoveToClipboard));
                ui.close();
            }
            if menu_item(ui, &pal2, Icon::Trash, "Delete", true) {
                self.actions.push(Action::AskDelete(id.clone()));
                ui.close();
            }
        });
        if resp.clicked() {
            self.actions.push(Action::AskUnlock(s.id.clone(), UnlockMode::Copy));
        }
    }
}
