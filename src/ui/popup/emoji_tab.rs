//! The Emoji tab: search, skin tones, categories and recently used.

use super::*;

/// One grid's worth of emoji: (the emoji to insert, its name for the tooltip).
type Items = Rc<Vec<(String, String)>>;

/// The emoji lists, built once per skin tone / search instead of every frame.
#[derive(Default)]
pub(super) struct EmojiCache {
    tone: Option<usize>,
    categories: Vec<(emoji::Category, Items)>,
    search: Option<(String, usize, Items)>,
}

impl EmojiCache {
    fn categories(&mut self, tone: usize) -> &[(emoji::Category, Items)] {
        if self.tone != Some(tone) {
            self.tone = Some(tone);
            self.categories = emoji::categories()
                .into_iter()
                .map(|cat| {
                    let items = cat
                        .group
                        .emojis()
                        .filter(|e| matches!(e.skin_tone(), Some(emojis::SkinTone::Default) | None))
                        .map(|e| (emoji::with_tone(e, tone).to_string(), e.name().to_string()))
                        .collect();
                    (cat, Rc::new(items))
                })
                .collect();
        }
        &self.categories
    }

    fn search(&mut self, query: &str, tone: usize) -> Items {
        match &self.search {
            Some((q, t, items)) if q == query && *t == tone => Rc::clone(items),
            _ => {
                let items: Items = Rc::new(
                    emojis::iter()
                        .filter(|e| emoji::matches(e, query))
                        .map(|e| (emoji::with_tone(e, tone).to_string(), e.name().to_string()))
                        .collect(),
                );
                self.search = Some((query.to_string(), tone, Rc::clone(&items)));
                items
            }
        }
    }
}

impl Popup {
    pub(super) fn emoji_tab(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let fs = self.settings.font_scale;
        // Search row
        let row = Rect::from_min_size(
            ui.cursor().min + vec2(PAD, 2.0),
            vec2(ui.available_width() - PAD * 2.0, 34.0),
        );
        let search_rect = Rect::from_min_max(row.min, pos2(row.right() - 42.0, row.bottom()));
        let mut search_ui = ui.new_child(egui::UiBuilder::new().max_rect(search_rect));
        let te = egui::TextEdit::singleline(&mut self.emoji_query)
            .hint_text("Search emoji")
            .desired_width(search_rect.width())
            .margin(Margin { left: 32, right: 8, top: 7, bottom: 7 })
            .font(regular(14.0 * fs));
        let resp = search_ui.add(te);
        if self.dialog.is_none() && !resp.has_focus() && ui.ctx().memory(|m| m.focused().is_none()) {
            resp.request_focus();
        }
        icons::paint(
            ui.painter(),
            Rect::from_center_size(pos2(search_rect.left() + 17.0, search_rect.center().y), vec2(15.0, 15.0)),
            Icon::Search,
            pal.text2,
        );
        if resp.changed() {
            self.emoji_scroll_to = None;
        }

        // Skin tone button
        let tone_rect = Rect::from_min_max(pos2(row.right() - 36.0, row.top()), row.max);
        let tone_resp = ui.interact(tone_rect, ui.scope_id().with("tone"), Sense::click());
        if tone_resp.hovered() || self.skin_picker {
            ui.painter().rect_filled(tone_rect, 4, pal.subtle_hover);
        }
        let hand =
            emojis::get("✋").map(|e| emoji::with_tone(e, self.settings.emoji_skin_tone)).unwrap_or("✋");
        self.paint_emoji(ui, hand, tone_rect.shrink(7.0));
        if tone_resp.on_hover_text("Skin tone").clicked() {
            self.skin_picker = !self.skin_picker;
        }
        ui.advance_cursor_after_rect(row.expand2(vec2(0.0, 4.0)));

        if self.skin_picker {
            let r = Rect::from_min_size(
                ui.cursor().min + vec2(PAD, 2.0),
                vec2(ui.available_width() - PAD * 2.0, 40.0),
            );
            ui.painter().rect_filled(r, 6, pal.card);
            let cell = (r.width() / 6.0).min(44.0);
            for i in 0..6 {
                let c = Rect::from_min_size(
                    pos2(r.left() + 4.0 + cell * i as f32, r.top() + 2.0),
                    vec2(cell - 4.0, 36.0),
                );
                let resp = ui.interact(c, ui.scope_id().with(("tone", i)), Sense::click());
                if resp.hovered() || self.settings.emoji_skin_tone == i {
                    ui.painter().rect_filled(c, 4, pal.card_hover);
                }
                if self.settings.emoji_skin_tone == i {
                    ui.painter().rect_stroke(c, 4, Stroke::new(1.5, pal.accent), StrokeKind::Inside);
                }
                let e = emoji::with_tone(emojis::get("✋").unwrap(), i);
                self.paint_emoji(ui, e, Rect::from_center_size(c.center(), vec2(24.0, 24.0)));
                if resp.clicked() {
                    self.settings.emoji_skin_tone = i;
                    self.skin_picker = false;
                    if let Err(e) = Settings::update(|s| s.emoji_skin_tone = i) {
                        eprintln!("pouch: couldn't save the skin tone: {e}");
                    }
                }
            }
            ui.advance_cursor_after_rect(r.expand2(vec2(0.0, 4.0)));
        }

        let tone = self.settings.emoji_skin_tone;
        let cats: Vec<(emoji::Category, Items)> = self.emoji_cache.categories(tone).to_vec();
        let bar_h = 42.0;
        let avail = ui.available_rect_before_wrap();
        let list_rect = Rect::from_min_max(avail.min, pos2(avail.right(), avail.bottom() - bar_h));
        let bar_rect = Rect::from_min_max(pos2(avail.left(), avail.bottom() - bar_h), avail.max);

        let cell = self.settings.emoji_size + 12.0;
        let query = self.emoji_query.clone();
        let mut header_tops: Vec<(usize, f32)> = Vec::new();
        let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
        egui::ScrollArea::vertical().id_salt("emoji-scroll").auto_shrink([false, false]).show(
            &mut list_ui,
            |ui| {
                Frame::NONE
                    .inner_margin(Margin {
                        left: (PAD - 4.0) as i8,
                        right: (PAD - 4.0) as i8,
                        top: 0,
                        bottom: 8,
                    })
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        let cols = ((ui.available_width() / cell).floor() as usize).max(1);
                        if !query.trim().is_empty() {
                            let found = self.emoji_cache.search(&query, tone);
                            if found.is_empty() {
                                ui.add_space(30.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(egui::RichText::new("No emoji found").color(pal.text2));
                                });
                            }
                            self.emoji_grid(ui, &found, cols, cell);
                            return;
                        }
                        if !self.emoji_recent.is_empty() {
                            let r = self.emoji_section_title(ui, "Most recently used");
                            if self.emoji_scroll_to == Some(0) {
                                ui.scroll_to_rect(r, Some(Align::TOP));
                                self.emoji_scroll_to = None;
                            }
                            header_tops.push((0, r.top()));
                            let items: Vec<(String, String)> = self
                                .emoji_recent
                                .iter()
                                .map(|e| {
                                    (
                                        e.clone(),
                                        emojis::get(e).map(|x| x.name().to_string()).unwrap_or_default(),
                                    )
                                })
                                .collect();
                            self.emoji_grid(ui, &items, cols, cell);
                        }
                        for (ci, (cat, items)) in cats.iter().enumerate() {
                            let r = self.emoji_section_title(ui, cat.label);
                            if self.emoji_scroll_to == Some(ci + 1) {
                                ui.scroll_to_rect(r, Some(Align::TOP));
                                self.emoji_scroll_to = None;
                            }
                            header_tops.push((ci + 1, r.top()));
                            self.emoji_grid(ui, items, cols, cell);
                        }
                    });
            },
        );
        // Which category is at the top of the view?
        if query.trim().is_empty() {
            let top = list_rect.top() + 24.0;
            if let Some((idx, _)) = header_tops.iter().rev().find(|(_, y)| *y <= top) {
                self.emoji_active_cat = *idx;
            } else if let Some((idx, _)) = header_tops.first() {
                self.emoji_active_cat = *idx;
            }
        }

        // Category bar at the bottom, like the Windows emoji panel.
        let p = ui.painter();
        p.line_segment(
            [bar_rect.left_top() + vec2(PAD, 0.0), bar_rect.right_top() - vec2(PAD, 0.0)],
            Stroke::new(1.0, pal.divider),
        );
        let n = cats.len() + 1;
        let w = (bar_rect.width() - PAD) / n as f32;
        for i in 0..n {
            let c = Rect::from_min_size(
                pos2(bar_rect.left() + PAD / 2.0 + w * i as f32, bar_rect.top() + 4.0),
                vec2(w, bar_h - 8.0),
            );
            let resp = ui.interact(c, ui.scope_id().with(("cat", i)), Sense::click());
            let active = query.trim().is_empty() && self.emoji_active_cat == i;
            if resp.hovered() {
                ui.painter().rect_filled(c.shrink2(vec2(2.0, 0.0)), 4, pal.subtle_hover);
            }
            let ir = Rect::from_center_size(c.center(), vec2(20.0, 20.0));
            if i == 0 {
                icons::paint(ui.painter(), ir.shrink(1.0), Icon::Clock, pal.text2);
            } else {
                self.paint_emoji(ui, cats[i - 1].0.icon, ir);
            }
            if active {
                let pill = Rect::from_center_size(pos2(c.center().x, c.bottom() - 1.0), vec2(14.0, 3.0));
                ui.painter().rect_filled(pill, 2, pal.accent);
            }
            let label = if i == 0 { "Most recently used" } else { cats[i - 1].0.label };
            if resp.on_hover_text(label).clicked() {
                self.emoji_query.clear();
                self.emoji_scroll_to = Some(i);
            }
        }
        ui.advance_cursor_after_rect(avail);
    }

    pub(super) fn emoji_section_title(&self, ui: &mut Ui, title: &str) -> Rect {
        let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 30.0));
        ui.painter().text(
            pos2(rect.left() + 4.0, rect.center().y + 3.0),
            Align2::LEFT_CENTER,
            title,
            medium(12.5 * self.settings.font_scale),
            self.pal.text2,
        );
        ui.advance_cursor_after_rect(rect);
        rect
    }

    pub(super) fn emoji_grid(&mut self, ui: &mut Ui, items: &[(String, String)], cols: usize, cell: f32) {
        let pal = self.pal;
        for row in items.chunks(cols) {
            let (row_rect, _) = ui.allocate_exact_size(vec2(cols as f32 * cell, cell), Sense::hover());
            if !ui.is_rect_visible(row_rect) {
                continue;
            }
            for (i, (e, name)) in row.iter().enumerate() {
                let c = Rect::from_min_size(
                    pos2(row_rect.left() + i as f32 * cell, row_rect.top()),
                    vec2(cell, cell),
                );
                let resp = ui.interact(c, ui.scope_id().with(("emoji", e)), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(c.shrink(2.0), 4, pal.card_hover);
                }
                let size = self.settings.emoji_size;
                self.paint_emoji(ui, e, Rect::from_center_size(c.center(), vec2(size, size)));
                let resp = if name.is_empty() { resp } else { resp.on_hover_text(name) };
                if resp.clicked() {
                    self.actions.push(Action::PickEmoji(e.clone()));
                }
            }
        }
    }

    pub(super) fn paint_emoji(&mut self, ui: &Ui, e: &str, rect: Rect) {
        if self.emoji.available() {
            let (tex, pending) = self.emoji.get(ui.ctx(), e);
            if let Some(tex) = tex {
                egui::Image::new((tex.id(), rect.size())).paint_at(ui, rect);
                return;
            }
            if pending {
                ui.ctx().request_repaint();
                return;
            }
        }
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            e,
            regular(rect.height() * 0.8),
            self.pal.text,
        );
    }
}
