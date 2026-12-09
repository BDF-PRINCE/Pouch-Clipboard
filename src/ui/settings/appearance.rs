//! The Appearance and Background & blur pages, with the live preview.

use super::*;

impl SettingsApp {
    pub(super) fn page_appearance(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Appearance");
        let mut s = self.s.clone();

        self.group(ui, "Theme");
        self.row(ui, Some(Icon::Palette), "Mode", "Dark or light, like Windows' app mode", |ui| {
            segmented(ui, &pal, &mut s.theme, &[(Theme::Dark, "Dark"), (Theme::Light, "Light")]);
        });
        self.row(ui, None, "Accent color", "Indicators, toggles and buttons", |ui| {
            let mut rgb = s.accent;
            egui::color_picker::color_edit_button_srgb(ui, &mut rgb);
            s.accent = rgb;
            ui.add_space(6.0);
            for c in ACCENTS.iter().rev() {
                let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                let col = Color32::from_rgb(c[0], c[1], c[2]);
                ui.painter().rect_filled(r, 4, col);
                if s.accent == *c {
                    ui.painter().rect_stroke(
                        r.expand(2.0),
                        5,
                        Stroke::new(2.0, pal.text),
                        StrokeKind::Outside,
                    );
                }
                if resp.clicked() {
                    s.accent = *c;
                }
            }
        });

        self.group(ui, "Popup");
        self.row(
            ui,
            None,
            "Panel opacity",
            "How solid the popup is in Solid mode (lower = see-through)",
            |ui| {
                slider(ui, &mut s.panel_opacity, 0.2..=1.0, "");
            },
        );
        self.row(ui, None, "Card opacity", "How strongly item cards stand out from the panel", |ui| {
            slider(ui, &mut s.card_opacity, 0.0..=0.25, "");
        });
        self.row(ui, None, "Corner radius", "Windows 11 uses 8 px", |ui| {
            slider(ui, &mut s.corner_radius, 0.0..=20.0, " px");
        });
        self.row(ui, None, "Text size", "Scales all text in the popup", |ui| {
            slider(ui, &mut s.font_scale, 0.8..=1.4, "×");
        });
        self.row(ui, None, "Popup size", "Width × height in logical pixels", |ui| {
            ui.add(egui::DragValue::new(&mut s.popup_height).range(320.0..=1200.0).speed(2.0).suffix(" px"));
            ui.label("×");
            ui.add(egui::DragValue::new(&mut s.popup_width).range(300.0..=900.0).speed(2.0).suffix(" px"));
        });
        self.row(
            ui,
            None,
            "Where the popup opens",
            "Centered on the pointer opens it right where you are",
            |ui| {
                egui::ComboBox::from_id_salt("pos")
                    .width(170.0)
                    .selected_text(position_label(s.position))
                    .show_ui(ui, |ui| {
                        for p in [
                            PopupPosition::Cursor,
                            PopupPosition::Center,
                            PopupPosition::BottomRight,
                            PopupPosition::BottomCenter,
                            PopupPosition::TopRight,
                        ] {
                            ui.selectable_value(&mut s.position, p, position_label(p));
                        }
                    });
            },
        );
        self.row(ui, None, "Open animation", "Hyprland's pop-in animation when the popup appears", |ui| {
            toggle(ui, &pal, &mut s.open_animation);
        });
        self.row(
            ui,
            None,
            "Animations",
            "Smooth transitions, hover light and motion inside Pouch. Turn off for an instant, still interface",
            |ui| {
                toggle(ui, &pal, &mut s.animations);
            },
        );

        self.group(ui, "Items");
        self.row(
            ui,
            Some(Icon::Clock),
            "Show time copied",
            "\"just now\", \"2m ago\" under each item",
            |ui| {
                toggle(ui, &pal, &mut s.show_timestamps);
            },
        );
        self.row(ui, Some(Icon::Text), "Preview lines", "How many lines of text each item shows", |ui| {
            slider(ui, &mut s.preview_lines, 1..=10, "");
        });
        self.row(ui, None, "Open on tab", "Which tab the popup shows first", |ui| {
            ui.add_enabled_ui(!s.remember_tab, |ui| {
                egui::ComboBox::from_id_salt("tab")
                    .width(130.0)
                    .selected_text(tab_label(s.start_tab))
                    .show_ui(ui, |ui| {
                        for t in [Tab::Clipboard, Tab::Secret, Tab::Emoji] {
                            ui.selectable_value(&mut s.start_tab, t, tab_label(t));
                        }
                    });
            });
        });
        self.row(ui, None, "Remember last tab", "Reopen on the tab you used last", |ui| {
            toggle(ui, &pal, &mut s.remember_tab);
        });
        self.s = s;
    }

    pub(super) fn page_background(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.page_title(ui, "Background & blur");

        // Live preview + mode tiles
        ui.horizontal_top(|ui| {
            self.preview_card(ui);
            ui.add_space(12.0);
            ui.vertical(|ui| {
                let modes = [
                    (BackgroundMode::GlobalBlur, Icon::Blur, "Global blur", "Blurs whatever is behind the popup: your wallpaper and windows. Ignores custom images."),
                    (BackgroundMode::Image, Icon::Image, "Custom image", "One of your own images, each with its own blur, dim and saturation."),
                    (BackgroundMode::Solid, Icon::Palette, "Solid", "A flat tinted panel. Uses Panel opacity from Appearance."),
                ];
                for (mode, icon, title, desc) in modes {
                    let selected = self.s.background == mode;
                    let resp = Frame::NONE
                        .fill(if selected { pal.card_hover } else { pal.card })
                        .stroke(Stroke::new(if selected { 1.5 } else { 1.0 }, if selected { pal.accent } else { pal.stroke }))
                        .corner_radius(6)
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                                icons::paint(ui.painter(), r, icon, if selected { pal.accent } else { pal.text });
                                ui.add_space(6.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.label(egui::RichText::new(title).font(medium(14.0)).color(pal.text));
                                    ui.add(egui::Label::new(egui::RichText::new(desc).size(12.0).color(pal.text2)).wrap());
                                });
                            });
                        })
                        .response
                        .interact(Sense::click());
                    if resp.clicked() {
                        self.s.background = mode;
                    }
                    ui.add_space(4.0);
                }
            });
        });

        let mut s = self.s.clone();
        match s.background {
            BackgroundMode::GlobalBlur => {
                self.group(ui, "Global blur");
                let engine_desc = if cfg!(windows) {
                    "Live: Windows 11 acrylic, blurred in real time. Snapshot: Pouch blurs a capture of the area, with its own strength."
                } else {
                    "Live: the compositor blurs in real time (video, animations). Snapshot: Pouch blurs a capture of the area, with its own strength."
                };
                self.row(ui, Some(Icon::Blur), "Blur engine", engine_desc, |ui| {
                    segmented(
                        ui,
                        &pal,
                        &mut s.blur_engine,
                        &[(BlurEngine::Compositor, "Live"), (BlurEngine::Snapshot, "Snapshot")],
                    );
                });
                if s.blur_engine == BlurEngine::Snapshot {
                    self.row(ui, None, "Blur strength", "Radius of Pouch's own blur", |ui| {
                        slider(ui, &mut s.global_blur_strength, 0.0..=80.0, " px");
                    });
                }
                self.row(
                    ui,
                    None,
                    "Tint",
                    "How much of the panel color sits on top of the blur (acrylic tint)",
                    |ui| {
                        slider(ui, &mut s.global_blur_tint, 0.0..=1.0, "");
                    },
                );
                if s.blur_engine == BlurEngine::Compositor && cfg!(windows) {
                    self.info_card(ui, Icon::Info, "Acrylic needs Windows 11. On Windows 10 Pouch uses the solid panel instead; pick Snapshot for a blur there.");
                } else if s.blur_engine == BlurEngine::Compositor {
                    if !self.hyprland {
                        self.info_card(ui, Icon::Info, "Live blur needs a compositor that blurs translucent windows (Hyprland, KDE, Wayfire). Use Snapshot elsewhere.");
                    }
                    self.row(ui, None, "Set Hyprland's blur strength", "Hyprland has one blur strength for every window, so this changes it for all of them while Pouch runs. Off restores it.", |ui| {
                        toggle(ui, &pal, &mut s.override_compositor_blur);
                    });
                    if s.override_compositor_blur {
                        self.row(ui, None, "Blur size", "decoration.blur.size", |ui| {
                            slider(ui, &mut s.compositor_blur_size, 1..=30, "");
                        });
                        self.row(
                            ui,
                            None,
                            "Blur passes",
                            "decoration.blur.passes (more = smoother, heavier)",
                            |ui| {
                                slider(ui, &mut s.compositor_blur_passes, 1..=6, "");
                            },
                        );
                    }
                }
            }
            BackgroundMode::Image => {
                self.group(ui, "Your backgrounds");
                self.backgrounds_grid(ui, &mut s);
                if let Some(bg) = s.backgrounds.get_mut(s.active_background) {
                    let name = bg.name.clone();
                    self.group(ui, &format!("\"{name}\""));
                    self.row(ui, Some(Icon::Blur), "Blur", "Blur for this image only", |ui| {
                        slider(ui, &mut bg.blur, 0.0..=60.0, " px");
                    });
                    self.row(
                        ui,
                        None,
                        "Dim",
                        "Darkens (or lightens on the light theme) for legible text",
                        |ui| {
                            slider(ui, &mut bg.dim, 0.0..=0.9, "");
                        },
                    );
                    self.row(ui, None, "Saturation", "0 = grayscale, 1 = original, 2 = vivid", |ui| {
                        slider(ui, &mut bg.saturation, 0.0..=2.0, "");
                    });
                    let mut remove = false;
                    self.row(ui, Some(Icon::Trash), "Remove this background", "", |ui| {
                        if button(ui, &pal, "Remove", false).clicked() {
                            remove = true;
                        }
                    });
                    if remove {
                        let idx = s.active_background;
                        let bg = s.backgrounds.remove(idx);
                        let _ = std::fs::remove_file(&bg.path);
                        s.active_background = 0;
                    }
                }
            }
            BackgroundMode::Solid => {
                self.group(ui, "Solid");
                self.row(
                    ui,
                    None,
                    "Panel opacity",
                    "Lower values let the desktop show through (without blur)",
                    |ui| {
                        slider(ui, &mut s.panel_opacity, 0.2..=1.0, "");
                    },
                );
            }
        }
        self.s = s;
    }

    pub(super) fn backgrounds_grid(&mut self, ui: &mut Ui, s: &mut Settings) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let mut select = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
            for (i, bg) in s.backgrounds.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(150.0, 96.0), Sense::click());
                let tex = self
                    .bg_thumbs
                    .entry(bg.path.clone())
                    .or_insert_with(|| {
                        image::open(&bg.path).ok().map(|img| {
                            let t = img
                                .resize_to_fill(300, 192, image::imageops::FilterType::Triangle)
                                .to_rgba8();
                            crate::ui::texture_from_rgba(&ctx, &format!("bg-{}", bg.path), &t)
                        })
                    })
                    .clone();
                if let Some(tex) = tex {
                    egui::Image::new((tex.id(), r.size())).corner_radius(6).paint_at(ui, r);
                } else {
                    ui.painter().rect_filled(r, 6, pal.card);
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        "Missing file",
                        regular(12.0),
                        pal.danger,
                    );
                }
                if i == s.active_background {
                    ui.painter().rect_stroke(
                        r.expand(2.0),
                        8,
                        Stroke::new(2.0, pal.accent),
                        StrokeKind::Outside,
                    );
                } else if resp.hovered() {
                    ui.painter().rect_stroke(
                        r.expand(1.0),
                        7,
                        Stroke::new(1.0, pal.text2),
                        StrokeKind::Outside,
                    );
                }
                if resp.on_hover_text(&bg.name).clicked() {
                    select = Some(i);
                }
            }
            // Add tile
            let (r, resp) = ui.allocate_exact_size(vec2(150.0, 96.0), Sense::click());
            ui.painter().rect_filled(r, 6, if resp.hovered() { pal.card_hover } else { pal.card });
            ui.painter().rect_stroke(r, 6, Stroke::new(1.0, pal.stroke), StrokeKind::Inside);
            icons::paint(
                ui.painter(),
                Rect::from_center_size(r.center() - vec2(0.0, 10.0), vec2(20.0, 20.0)),
                Icon::Plus,
                pal.text,
            );
            ui.painter().text(
                r.center() + vec2(0.0, 16.0),
                Align2::CENTER_CENTER,
                if self.file_rx.is_some() { "Choosing…" } else { "Add image" },
                regular(12.5),
                pal.text,
            );
            if resp.clicked() && self.file_rx.is_none() {
                let (tx, rx) = channel();
                self.file_rx = Some(rx);
                std::thread::spawn(move || {
                    let picked = rfd::FileDialog::new()
                        .set_title("Choose a background image")
                        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp", "gif"])
                        .pick_file();
                    let _ = tx.send(picked);
                });
            }
        });
        if let Some(i) = select {
            s.active_background = i;
        }
        if s.backgrounds.is_empty() {
            ui.add_space(6.0);
            self.info_card(ui, Icon::Image, "Add an image to use it as the popup background. Each image keeps its own blur, dim and saturation.");
        }
    }

    pub(super) fn add_background(&mut self, src: &std::path::Path) {
        let name = src.file_stem().and_then(|s| s.to_str()).unwrap_or("background").to_string();
        let ext = src.extension().and_then(|s| s.to_str()).unwrap_or("png");
        let dest = paths::backgrounds_dir().join(format!("{}-{}.{}", name, &util::new_id()[..10], ext));
        match std::fs::copy(src, &dest) {
            Ok(_) => {
                self.s.backgrounds.push(CustomBackground {
                    name,
                    path: dest.to_string_lossy().into_owned(),
                    ..Default::default()
                });
                self.s.active_background = self.s.backgrounds.len() - 1;
                self.s.background = BackgroundMode::Image;
            }
            Err(e) => self.status = Some((format!("Couldn't add image: {e}"), Instant::now())),
        }
    }

    /// A small mock of the popup with the chosen background.
    pub(super) fn preview_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let size = vec2(230.0, 290.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let (pw, ph) = ((size.x * ppp) as u32, (size.y * ppp) as u32);

        // Sample "desktop" behind the preview.
        if self.sample_wall.is_none() {
            self.sample_wall = Some(sample_wallpaper(pw, ph));
        }
        let key = match self.s.background {
            BackgroundMode::Image => self
                .s
                .active_bg()
                .map(|b| format!("img|{}|{}|{}", b.path, b.blur, b.saturation))
                .unwrap_or_default(),
            BackgroundMode::GlobalBlur => format!(
                "blur|{}|{:?}",
                if self.s.blur_engine == BlurEngine::Snapshot { self.s.global_blur_strength } else { 16.0 },
                self.s.blur_engine
            ),
            BackgroundMode::Solid => "solid".into(),
        };
        if self.preview.as_ref().map(|(k, _)| k != &key).unwrap_or(true) {
            let img = match self.s.background {
                BackgroundMode::Image => self.s.active_bg().and_then(|b| {
                    imaging::prepare_backdrop(
                        std::path::Path::new(&b.path),
                        pw,
                        ph,
                        b.blur * ppp,
                        b.saturation,
                    )
                }),
                BackgroundMode::GlobalBlur => {
                    let strength = if self.s.blur_engine == BlurEngine::Snapshot {
                        self.s.global_blur_strength
                    } else {
                        16.0
                    };
                    let wall = self.sample_wall.clone().unwrap();
                    Some(imaging::prepare_backdrop_img(
                        image::DynamicImage::ImageRgba8(wall),
                        pw,
                        ph,
                        strength * ppp,
                        1.0,
                    ))
                }
                BackgroundMode::Solid => self.sample_wall.clone(),
            };
            if let Some(img) = img {
                self.preview = Some((key, crate::ui::texture_from_rgba(&ctx, "preview", &img)));
            }
        }
        let r = CornerRadius::same(self.s.corner_radius.round() as u8);
        if let Some((_, tex)) = &self.preview {
            egui::Image::new((tex.id(), size)).corner_radius(r).paint_at(ui, rect);
        }
        let tint = |a: f32| {
            if pal.dark {
                Color32::from_rgba_unmultiplied(28, 28, 28, (a * 255.0) as u8)
            } else {
                Color32::from_rgba_unmultiplied(245, 245, 245, (a * 255.0) as u8)
            }
        };
        let overlay = match self.s.background {
            BackgroundMode::Image => tint(self.s.active_bg().map(|b| b.dim).unwrap_or(0.3)),
            BackgroundMode::GlobalBlur => tint(self.s.global_blur_tint),
            BackgroundMode::Solid => pal.panel,
        };
        let p = ui.painter();
        p.rect_filled(rect, r, overlay);
        p.rect_stroke(rect, r, Stroke::new(1.0, pal.stroke), StrokeKind::Inside);
        // Mock content
        for (i, icon) in [Icon::Clipboard, Icon::Lock, Icon::Smiley].iter().enumerate() {
            let c = Rect::from_center_size(
                pos2(rect.left() + 22.0 + i as f32 * 30.0, rect.top() + 20.0),
                vec2(14.0, 14.0),
            );
            icons::paint(p, c, *icon, if i == 0 { pal.text } else { pal.text2 });
        }
        p.rect_filled(
            Rect::from_center_size(pos2(rect.left() + 22.0, rect.top() + 33.0), vec2(12.0, 2.5)),
            1,
            pal.accent,
        );
        p.text(
            pos2(rect.left() + 12.0, rect.top() + 54.0),
            Align2::LEFT_CENTER,
            "Clipboard",
            medium(12.0),
            pal.text,
        );
        let lines = ["git commit -m \"feat\"", "Why do Java programmers…", "https://example.org"];
        for (i, l) in lines.iter().enumerate() {
            let card = Rect::from_min_size(
                pos2(rect.left() + 10.0, rect.top() + 70.0 + i as f32 * 54.0),
                vec2(size.x - 20.0, 46.0),
            );
            p.rect_filled(card, 5, pal.card);
            p.rect_filled(
                Rect::from_min_size(card.min + vec2(8.0, 9.0), vec2(18.0, 18.0)),
                4,
                pal.subtle_hover,
            );
            p.text(card.min + vec2(34.0, 16.0), Align2::LEFT_CENTER, *l, regular(11.0), pal.text);
            p.text(card.min + vec2(34.0, 32.0), Align2::LEFT_CENTER, "just now", regular(9.5), pal.text3);
        }
    }
}
