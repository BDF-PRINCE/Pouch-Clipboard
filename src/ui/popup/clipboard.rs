//! The Clipboard tab: history cards with text previews, image thumbnails
//! and animated GIFs.

use super::*;

impl Popup {
    pub(super) fn clipboard_tab(&mut self, ui: &mut Ui) {
        let has_items = !self.history.entries.is_empty();
        if has_items {
            self.list_search(ui, "Search clipboard");
        }
        let rows = self.visible();
        let header = self.section_header(ui, "Clipboard", Some(rows.len()));
        // "Clear all" keeps pinned items, and isn't offered mid-search where
        // it would look like it clears only the matches. It has to be held.
        let clearable = self.history.entries.iter().any(|e| !e.pinned);
        if clearable
            && self.clip_query.is_empty()
            && self.clearing.is_none()
            && self.hold_to_clear(ui, header)
        {
            self.actions.push(Action::ClearAll);
        }

        if has_items && rows.is_empty() {
            self.empty_state(
                ui,
                Icon::Search,
                "No matches",
                "Nothing in your clipboard history matches that.",
            );
            return;
        }
        if !has_items {
            self.empty_state(
                ui,
                Icon::Clipboard,
                "You'll see your clipboard history here",
                "Copy some text or an image to get started.",
            );
            return;
        }

        let history = Rc::clone(&self.history);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let frame = Frame::NONE.inner_margin(Margin {
                left: PAD as i8,
                right: PAD as i8,
                top: 2,
                bottom: PAD as i8,
            });
            frame.show(ui, |ui| {
                // Cards add their own gap so it can fold away with them.
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, &idx) in rows.iter().enumerate() {
                    self.entry_card(ui, &history.entries[idx], i);
                }
            });
        });
    }

    /// The text preview of an entry, laid out once and kept.
    fn preview_galley(&mut self, ui: &Ui, e: &Entry, text: &str, width: f32) -> Arc<Galley> {
        if let Some(g) = self.galleys.get(&e.id) {
            return Arc::clone(g);
        }
        let g = ui.painter().layout_job(self.preview_job(text, width));
        self.galleys.insert(e.id.clone(), Arc::clone(&g));
        g
    }

    pub(super) fn entry_card(&mut self, ui: &mut Ui, e: &Entry, i: usize) {
        let selected = self.selected == Some(i);
        let fs = self.settings.font_scale;
        let width = ui.available_width();
        let text_x = PAD + 28.0 + 12.0;
        let text_w = (width - text_x - PAD - 26.0).max(40.0);
        let ts_h = if self.settings.show_timestamps { 16.0 * fs } else { 0.0 };

        // Height: cached so long histories stay cheap to lay out.
        let height = if let Some(h) = self.heights.get(&e.id) {
            *h
        } else {
            let body_h = match &e.kind {
                EntryKind::Text { text } => self.preview_galley(ui, e, text, text_w).size().y,
                EntryKind::Image { width, height, .. } => {
                    image_display_size(vec2(*width as f32, *height as f32), text_w).y
                }
            };
            let h = (body_h + if ts_h > 0.0 { ts_h + 4.0 } else { 0.0 }).max(28.0) + 22.0;
            self.heights.insert(e.id.clone(), h);
            h
        };

        let ctx = ui.ctx().clone();
        let m = self.card_motion(&ctx, &e.id, i);
        let leaving = self.is_leaving(&e.id);
        let sense = if leaving { Sense::hover() } else { Sense::click() };
        let (slot, resp) = ui.allocate_exact_size(vec2(width, height * m.size), sense);
        ui.add_space(GAP * m.size);
        let rect = Rect::from_min_size(slot.min, vec2(width, height));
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

        // "…" button (Windows shows it on hover) opens the same menu.
        let more_rect = Rect::from_min_size(pos2(rect.right() - 32.0, rect.top() + 8.0), vec2(26.0, 26.0));
        let more = ui.interact(more_rect, ui.scope_id().with(("more", &e.id)), sense);
        let menu_open = self.menu.as_ref().is_some_and(|m| m.target.id() == e.id);

        let id = resp.id;
        let hot = !leaving && (resp.hovered() || more.hovered() || menu_open);
        let hover = motion::hover(&ctx, id.with("hover"), hot);
        let press = motion::hover(&ctx, id.with("press"), resp.is_pointer_button_down_on());
        let sel = motion::presence(&ctx, id.with("sel"), selected, motion::FAST);
        let more_hover = motion::hover(&ctx, id.with("more"), more.hovered());

        let mut card = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        card.multiply_opacity(m.opacity());
        let lift = (1.0 - m.enter) * 16.0;
        let scale = (1.0 - 0.018 * press) * (0.97 + 0.03 * m.size.max(m.leave));
        let tf = motion::scale_about(rect.center(), scale, vec2(m.leave * 28.0, lift));
        card.set_clip_rect(motion::clip_for(tf, slot.expand(3.0).intersect(ui.clip_rect())));
        card.with_visual_transform(tf, |cui| {
            let pal = self.pal;
            let p = cui.painter().clone();
            let fill = mix(mix(pal.card, pal.card_hover, hover), pal.card_press, press);
            p.rect_filled(rect, 6, fill);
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
                let grow = (1.0 - sel) * 3.0;
                p.rect_stroke(
                    rect.expand(1.0 + grow),
                    7,
                    Stroke::new(2.0, pal.text.gamma_multiply(sel)),
                    StrokeKind::Outside,
                );
            }

            // Kind icon
            let icon_rect = Rect::from_min_size(rect.min + vec2(PAD, 11.0), vec2(28.0, 28.0));
            p.rect_filled(icon_rect, 6, mix(pal.subtle_hover, with_alpha(pal.accent, 0.16), hover));
            let kind_icon = if e.is_image() { Icon::Image } else { Icon::Text };
            icons::paint(&p, icon_rect.shrink(6.0), kind_icon, mix(pal.text2, pal.accent, hover));

            let mut y = rect.top() + 11.0;
            match &e.kind {
                EntryKind::Text { text } => {
                    let g = self.preview_galley(cui, e, text, text_w);
                    let gh = g.size().y;
                    p.galley(pos2(rect.left() + text_x, y), g, pal.text);
                    y += gh;
                }
                EntryKind::Image { width, height, mime, .. } => {
                    let size = image_display_size(vec2(*width as f32, *height as f32), text_w);
                    let r = Rect::from_min_size(pos2(rect.left() + text_x, y), size);
                    self.paint_thumb(cui, e, r, mime == "image/gif");
                    y += size.y;
                }
            }
            if self.settings.show_timestamps {
                let g = p.layout_no_wrap(util::relative_time(e.created), regular(11.5 * fs), pal.text3);
                p.galley(pos2(rect.left() + text_x, y + 4.0), g, pal.text3);
            }

            let more_a = if menu_open { 1.0 } else { hover };
            // Pinned: a pin where the "…" button appears on hover.
            if e.pinned && more_a < 1.0 {
                icons::paint(&p, more_rect.shrink(6.0), Icon::Pin, pal.accent.gamma_multiply(1.0 - more_a));
            }
            if more_a > 0.0 {
                if more_hover > 0.0 {
                    p.rect_filled(more_rect, 4, pal.subtle_hover.gamma_multiply(more_hover));
                }
                icons::paint(&p, more_rect.shrink(6.0), Icon::More, pal.text2.gamma_multiply(more_a));
            }
        });

        if leaving {
            return;
        }
        let target = menu::MenuTarget::Entry { id: e.id.clone(), pinned: e.pinned };
        if more.clicked() {
            self.open_menu(&ctx, target, more_rect.left_bottom() + vec2(0.0, 4.0));
        } else if resp.secondary_clicked() {
            let at = ctx.pointer_interact_pos().unwrap_or(rect.center());
            self.open_menu(&ctx, target, at + vec2(2.0, 2.0));
        }

        if resp.clicked() {
            self.actions.push(Action::CopyEntry(e.id.clone()));
        }
    }

    pub(super) fn preview_job(&self, text: &str, width: f32) -> LayoutJob {
        // Only the beginning of very long texts is laid out.
        let mut preview: String = text.chars().take(600).collect();
        preview = preview.replace('\t', "    ").replace('\r', "");
        let preview = preview.trim_matches('\n').to_string();
        let mut job = LayoutJob::single_section(
            preview,
            TextFormat {
                font_id: regular(14.0 * self.settings.font_scale),
                color: self.pal.text,
                ..Default::default()
            },
        );
        job.wrap = TextWrapping {
            max_width: width,
            max_rows: self.settings.preview_lines,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        job
    }

    pub(super) fn paint_thumb(&mut self, ui: &Ui, e: &Entry, rect: Rect, is_gif: bool) {
        let p = ui.painter();
        if !self.thumbs.contains_key(&e.id) && self.thumb_pending.insert(e.id.clone()) {
            // Still thumbnails decode on the loader thread, GIF frames on
            // their own; the still shows until the frames arrive.
            match e.thumb_path() {
                Some(tp) => {
                    if self.thumb_tx.send((e.id.clone(), tp)).is_err() {
                        self.thumb_pending.remove(&e.id);
                        self.thumbs.insert(e.id.clone(), Thumb::Failed);
                    }
                }
                None => {
                    self.thumb_pending.remove(&e.id);
                    self.thumbs.insert(e.id.clone(), Thumb::Failed);
                }
            }
            if is_gif && self.gif_pending.insert(e.id.clone()) {
                let tx = self.gif_tx.clone();
                let id = e.id.clone();
                let path = e.image_path();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let frames = path.and_then(|p| imaging::decode_gif(&p));
                    let _ = tx.send((id, frames));
                    ctx.request_repaint();
                });
            }
        }
        // Thumbnails fade (and settle) in as they arrive.
        let born = match self.thumb_born.get(&e.id) {
            Some(at) => motion::ease_out_cubic(motion::since(ui.ctx(), *at, 0.0, motion::NORMAL)),
            None => 0.0,
        };
        let tint = Color32::WHITE.gamma_multiply(born);
        let img_rect = Rect::from_center_size(rect.center(), rect.size() * (0.97 + 0.03 * born));
        if born < 1.0 {
            p.rect_filled(rect, 4, self.pal.subtle_hover.gamma_multiply(1.0 - born));
        }
        match self.thumbs.get(&e.id) {
            Some(Thumb::Still(tex)) => {
                egui::Image::new((tex.id(), rect.size())).corner_radius(4).tint(tint).paint_at(ui, img_rect);
            }
            Some(Thumb::Gif(frames, total)) => {
                let t = self.started.elapsed().as_millis() as u64 % total.as_millis().max(1) as u64;
                let mut acc = 0u64;
                let mut idx = 0;
                for (i, (_, d)) in frames.iter().enumerate() {
                    acc += d.as_millis() as u64;
                    if t < acc {
                        idx = i;
                        break;
                    }
                }
                let (tex, _) = &frames[idx];
                egui::Image::new((tex.id(), rect.size())).corner_radius(4).tint(tint).paint_at(ui, img_rect);
                // Wake exactly when the next frame is due, not before.
                let next = acc.saturating_sub(t).max(10);
                ui.ctx().request_repaint_after(Duration::from_millis(next));
            }
            Some(Thumb::Failed) => {
                p.rect_filled(rect, 4, self.pal.subtle_hover);
                icons::paint(
                    p,
                    Rect::from_center_size(rect.center(), vec2(22.0, 22.0)),
                    Icon::Image,
                    self.pal.text3,
                );
            }
            None => {}
        }
        if is_gif {
            let g = p.layout_no_wrap("GIF".into(), medium(10.0), Color32::WHITE);
            let badge = Rect::from_min_size(
                rect.right_bottom() - vec2(g.size().x + 14.0, g.size().y + 10.0),
                g.size() + vec2(10.0, 4.0),
            );
            p.rect_filled(badge, 3, Color32::from_black_alpha(170));
            p.galley(badge.min + vec2(5.0, 2.0), g, Color32::WHITE);
        }
    }

    pub(super) fn empty_state(&self, ui: &mut Ui, icon: Icon, title: &str, body: &str) {
        let ctx = ui.ctx().clone();
        let avail = ui.available_rect_before_wrap();
        let center = pos2(avail.center().x, avail.top() + avail.height() * 0.38);
        let p = ui.painter();
        // The icon pops in on a soft accent halo; the words follow.
        let pop = motion::ease_out_back(motion::since(&ctx, self.list_epoch, 0.05, motion::SLOW + 0.1));
        let t1 = motion::ease_out_cubic(motion::since(&ctx, self.list_epoch, 0.14, motion::SLOW));
        let t2 = motion::ease_out_cubic(motion::since(&ctx, self.list_epoch, 0.22, motion::SLOW));
        let halo = with_alpha(self.pal.accent, if self.pal.dark { 0.14 } else { 0.10 });
        p.circle_filled(center, 34.0 * pop.max(0.0), halo.gamma_multiply(pop.clamp(0.0, 1.0)));
        icons::paint(
            p,
            Rect::from_center_size(center, vec2(40.0, 40.0) * pop.max(0.0)),
            icon,
            mix(self.pal.text3, self.pal.accent, 0.35),
        );
        let g = p.layout(
            title.to_string(),
            medium(14.0 * self.settings.font_scale),
            self.pal.text,
            avail.width() - 48.0,
        );
        let ty = center.y + 44.0 + (1.0 - t1) * 8.0;
        let gh = g.size().y;
        p.galley(pos2(center.x - g.size().x / 2.0, ty), g, self.pal.text.gamma_multiply(t1));
        let b = p.layout(
            body.to_string(),
            regular(12.5 * self.settings.font_scale),
            self.pal.text2,
            avail.width() - 64.0,
        );
        let by = center.y + 44.0 + gh + 6.0 + (1.0 - t2) * 8.0;
        p.galley(pos2(center.x - b.size().x / 2.0, by), b, self.pal.text2.gamma_multiply(t2));
    }
}
