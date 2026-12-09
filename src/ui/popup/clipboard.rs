//! The Clipboard tab: history cards with text previews, image thumbnails
//! and animated GIFs.

use super::*;

impl Popup {
    pub(super) fn clipboard_tab(&mut self, ui: &mut Ui) {
        let header = self.section_header(ui, "Clipboard", Some(self.history.entries.len()));
        if !self.history.entries.is_empty() && self.text_link(ui, header, "Clear all").clicked() {
            self.actions.push(Action::ClearAll);
        }

        if self.history.entries.is_empty() {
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
                ui.spacing_mut().item_spacing.y = 6.0;
                for (i, e) in history.entries.iter().enumerate() {
                    self.entry_card(ui, e, self.selected == Some(i));
                }
            });
        });
    }

    pub(super) fn entry_card(&mut self, ui: &mut Ui, e: &Entry, selected: bool) {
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
                EntryKind::Text { text } => {
                    let g = ui.painter().layout_job(self.preview_job(text, text_w));
                    g.size().y
                }
                EntryKind::Image { width, height, .. } => {
                    image_display_size(vec2(*width as f32, *height as f32), text_w).y
                }
            };
            let h = (body_h + if ts_h > 0.0 { ts_h + 4.0 } else { 0.0 }).max(28.0) + 22.0;
            self.heights.insert(e.id.clone(), h);
            h
        };

        let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let pal = self.pal;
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

        // Kind icon
        let icon_rect = Rect::from_min_size(rect.min + vec2(PAD, 11.0), vec2(28.0, 28.0));
        p.rect_filled(icon_rect, 6, pal.subtle_hover);
        let kind_icon = if e.is_image() { Icon::Image } else { Icon::Text };
        icons::paint(&p, icon_rect.shrink(6.0), kind_icon, pal.text2);

        let body_top = rect.top() + 11.0;
        let mut y = body_top;
        match &e.kind {
            EntryKind::Text { text } => {
                let g = p.layout_job(self.preview_job(text, text_w));
                let gh = g.size().y;
                p.galley(pos2(rect.left() + text_x, y), g, pal.text);
                y += gh;
            }
            EntryKind::Image { width, height, mime, .. } => {
                let size = image_display_size(vec2(*width as f32, *height as f32), text_w);
                let r = Rect::from_min_size(pos2(rect.left() + text_x, y), size);
                self.paint_thumb(ui, e, r, mime == "image/gif");
                y += size.y;
            }
        }
        if self.settings.show_timestamps {
            let g = p.layout_no_wrap(util::relative_time(e.created), regular(11.5 * fs), pal.text3);
            p.galley(pos2(rect.left() + text_x, y + 4.0), g, pal.text3);
        }

        // "…" button (Windows shows it on hover) opens the same menu.
        let more_rect = Rect::from_min_size(pos2(rect.right() - 32.0, rect.top() + 8.0), vec2(26.0, 26.0));
        let more = ui.interact(more_rect, ui.scope_id().with(("more", &e.id)), Sense::click());
        if resp.hovered()
            || more.hovered()
            || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&more))
        {
            if more.hovered() {
                p.rect_filled(more_rect, 4, pal.subtle_hover);
            }
            icons::paint(&p, more_rect.shrink(6.0), Icon::More, pal.text2);
        }
        let id = e.id.clone();
        egui::Popup::menu(&more).show(|ui| self.entry_menu(ui, &id));
        resp.context_menu(|ui| self.entry_menu(ui, &id));

        if resp.clicked() {
            self.actions.push(Action::CopyEntry(e.id.clone()));
        }
    }

    pub(super) fn entry_menu(&mut self, ui: &mut Ui, id: &str) {
        ui.set_min_width(190.0);
        if menu_item(ui, &self.pal, Icon::Copy, "Copy", false) {
            self.actions.push(Action::CopyEntry(id.to_string()));
            ui.close();
        }
        if menu_item(ui, &self.pal, Icon::MoveToSecret, "Move to secret", false) {
            self.actions.push(Action::AskSeal(id.to_string()));
            ui.close();
        }
        if menu_item(ui, &self.pal, Icon::Trash, "Remove", false) {
            self.actions.push(Action::Remove(id.to_string()));
            ui.close();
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
        if !self.thumbs.contains_key(&e.id) {
            // GIF frames decode on a worker thread; the still thumbnail shows
            // until they arrive (they replace it in `logic`).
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
            let thumb = match e.thumb_path().and_then(|tp| image::open(tp).ok()) {
                Some(img) => Thumb::Still(crate::ui::texture_from_rgba(
                    ui.ctx(),
                    &format!("thumb-{}", e.id),
                    &img.to_rgba8(),
                )),
                None => Thumb::Failed,
            };
            self.thumbs.insert(e.id.clone(), thumb);
        }
        match self.thumbs.get(&e.id) {
            Some(Thumb::Still(tex)) => {
                egui::Image::new((tex.id(), rect.size())).corner_radius(4).paint_at(ui, rect);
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
                let (tex, d) = &frames[idx];
                egui::Image::new((tex.id(), rect.size())).corner_radius(4).paint_at(ui, rect);
                ui.ctx().request_repaint_after(*d / 2);
            }
            _ => {
                p.rect_filled(rect, 4, self.pal.subtle_hover);
                icons::paint(
                    p,
                    Rect::from_center_size(rect.center(), vec2(22.0, 22.0)),
                    Icon::Image,
                    self.pal.text3,
                );
            }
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
        let avail = ui.available_rect_before_wrap();
        let center = pos2(avail.center().x, avail.top() + avail.height() * 0.38);
        let p = ui.painter();
        icons::paint(p, Rect::from_center_size(center, vec2(40.0, 40.0)), icon, self.pal.text3);
        let g = p.layout(
            title.to_string(),
            medium(14.0 * self.settings.font_scale),
            self.pal.text,
            avail.width() - 48.0,
        );
        let ty = center.y + 34.0;
        let gh = g.size().y;
        p.galley(pos2(center.x - g.size().x / 2.0, ty), g, self.pal.text);
        let b = p.layout(
            body.to_string(),
            regular(12.5 * self.settings.font_scale),
            self.pal.text2,
            avail.width() - 64.0,
        );
        p.galley(pos2(center.x - b.size().x / 2.0, ty + gh + 6.0), b, self.pal.text2);
    }
}
