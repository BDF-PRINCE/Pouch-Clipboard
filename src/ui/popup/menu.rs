//! The right-click / "…" menu. On Hyprland it's a small window of its own, so
//! it can hang outside the popup, with the popup's background: live
//! compositor blur, a blurred snapshot of what's behind it, or solid.
//! Elsewhere it's drawn inside the popup.

use super::*;

const ROW_H: f32 = 32.0;
const SEP_H: f32 = 9.0;
const INSET: f32 = 4.0;
const MENU_W: f32 = 200.0;
const RADIUS: f32 = 8.0;

#[derive(Clone, PartialEq)]
pub(super) enum MenuTarget {
    Entry { id: String, pinned: bool },
    Secret { id: String },
}

impl MenuTarget {
    pub(super) fn id(&self) -> &str {
        match self {
            MenuTarget::Entry { id, .. } | MenuTarget::Secret { id } => id,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Copy,
    Pin,
    Seal,
    Remove,
    MoveToClipboard,
    Delete,
}

enum Line {
    Row { icon: Icon, label: &'static str, hint: Option<&'static str>, danger: bool, pick: Pick },
    Sep,
}

fn row(icon: Icon, label: &'static str, hint: Option<&'static str>, pick: Pick) -> Line {
    Line::Row { icon, label, hint, danger: false, pick }
}

fn lines(t: &MenuTarget) -> Vec<Line> {
    match t {
        MenuTarget::Entry { pinned, .. } => vec![
            row(Icon::Copy, "Copy", Some("Enter"), Pick::Copy),
            row(Icon::Pin, if *pinned { "Unpin" } else { "Pin" }, Some("Ctrl+P"), Pick::Pin),
            row(Icon::MoveToSecret, "Move to secret", None, Pick::Seal),
            Line::Sep,
            Line::Row {
                icon: Icon::Trash,
                label: "Remove",
                hint: Some("Del"),
                danger: true,
                pick: Pick::Remove,
            },
        ],
        MenuTarget::Secret { .. } => vec![
            row(Icon::MoveToClipboard, "Move to clipboard", None, Pick::MoveToClipboard),
            Line::Sep,
            Line::Row { icon: Icon::Trash, label: "Delete", hint: None, danger: true, pick: Pick::Delete },
        ],
    }
}

fn size_of(lines: &[Line]) -> Vec2 {
    let h: f32 = lines.iter().map(|l| if matches!(l, Line::Sep) { SEP_H } else { ROW_H }).sum();
    vec2(MENU_W, h + INSET * 2.0)
}

/// What the menu is painted on.
#[derive(Clone, Copy)]
enum MenuBg {
    /// Translucent: the compositor blurs what's behind.
    Live,
    /// A blurred grab of the screen behind the menu.
    Snapshot(egui::TextureId),
    Solid,
}

pub(super) struct Menu {
    pub(super) target: MenuTarget,
    size: Vec2,
    opened: Instant,
    /// Popup-local spot it opens from (placement inside the popup).
    anchor: Pos2,
    /// Shown as its own window (placed by a Hyprland rule).
    pub(super) window: bool,
    live_blur: bool,
    backdrop: Option<TextureHandle>,
}

impl Popup {
    fn hyprland(&mut self) -> bool {
        *self.hyprland.get_or_insert_with(hypr::available)
    }

    pub(super) fn open_menu(&mut self, ctx: &egui::Context, target: MenuTarget, anchor: Pos2) {
        let size = size_of(&lines(&target));
        let mut menu = Menu {
            target,
            size,
            opened: Instant::now(),
            anchor,
            window: false,
            live_blur: false,
            backdrop: None,
        };
        if cfg!(unix) && self.hyprland() {
            menu.window = self.place_menu_window(ctx, &mut menu);
        }
        self.menu = Some(menu);
        self.focus_grace = Some(Instant::now());
    }

    /// Work out where the menu window goes on screen (opening left / up when
    /// there's no room), grab its backdrop and set the Hyprland rule for it.
    fn place_menu_window(&self, ctx: &egui::Context, menu: &mut Menu) -> bool {
        let Some((px, py)) = hypr::window_pos(hypr::POPUP_CLASS) else { return false };
        let (w, h) = (menu.size.x as f64, menu.size.y as f64);
        let mut x = px + menu.anchor.x as f64;
        let mut y = py + menu.anchor.y as f64;
        let on = |m: &hypr::Monitor| px >= m.x && px < m.x + m.w && py >= m.y && py < m.y + m.h;
        if let Some(m) = hypr::monitors().into_iter().find(on) {
            if x + w > m.x + m.w - 4.0 {
                x = (x - w).max(m.x + 4.0);
            }
            if y + h > m.y + m.h - 4.0 {
                y = (y - h).max(m.y + 4.0);
            }
        }
        let (x, y) = (x.round() as i64, y.round() as i64);
        let s = &self.settings;
        let blur = s.background == BackgroundMode::GlobalBlur;
        menu.live_blur = blur && s.blur_engine == BlurEngine::Compositor;
        if blur && s.blur_engine == BlurEngine::Snapshot {
            menu.backdrop = menu_snapshot(ctx, x, y, menu.size, s.global_blur_strength);
        }
        hypr::menu_rule(x, y, w as i64, h as i64, RADIUS as i64, menu.live_blur).is_ok()
    }

    pub(super) fn close_menu(&mut self) {
        let Some(menu) = self.menu.take() else { return };
        self.focus_grace = Some(Instant::now());
        // Only when focus actually left the popup (clicking a row focuses the
        // menu window): cancelling with Esc or a click on the popup leaves it
        // there, and refocusing would just move the cursor.
        let refocus = menu.window && (self.menu_focused || !self.popup_focused);
        self.menu_focused = false;
        if refocus {
            std::thread::spawn(|| hypr::focus_class_keep_cursor(hypr::POPUP_CLASS));
        }
    }

    pub(super) fn show_menu(&mut self, ctx: &egui::Context) {
        let Some(menu) = &self.menu else { return };
        let lines = lines(&menu.target);
        let appear = motion::ease_out_cubic(motion::since(ctx, menu.opened, 0.0, motion::FAST));
        let pal = self.pal;
        let tint = self.settings.global_blur_tint;
        let bg = match (&menu.backdrop, menu.live_blur) {
            (Some(tex), _) => MenuBg::Snapshot(tex.id()),
            (None, true) => MenuBg::Live,
            _ => MenuBg::Solid,
        };
        let mut picked = None;
        let mut close = false;

        if menu.window {
            let size = menu.size;
            let builder = egui::ViewportBuilder::default()
                .with_app_id(hypr::MENU_CLASS)
                .with_title("Pouch menu")
                .with_inner_size(size)
                .with_min_inner_size(size)
                .with_decorations(false)
                .with_transparent(true)
                .with_resizable(false)
                .with_always_on_top()
                .with_taskbar(false);
            let mut focused = false;
            ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("pouch-menu"), builder, |ui, _| {
                let c = ui.ctx().clone();
                focused = c.input(|i| i.viewport().focused == Some(true));
                if c.input(|i| i.viewport().close_requested() || i.key_pressed(Key::Escape)) {
                    close = true;
                }
                let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
                ui.multiply_opacity(appear);
                paint_menu_bg(ui, rect, bg, &pal, tint);
                picked = menu_rows(ui, rect, &lines, &pal);
            });
            self.menu_focused = focused;
        } else {
            // Inside the popup: keep it within the window.
            let full = ctx.content_rect();
            let size = menu.size;
            let mut pos = menu.anchor;
            if pos.x + size.x > full.right() - 4.0 {
                pos.x = (pos.x - size.x).max(full.left() + 4.0);
            }
            if pos.y + size.y > full.bottom() - 4.0 {
                pos.y = (pos.y - size.y).max(full.top() + 4.0);
            }
            let opened = menu.opened;
            let area = egui::Area::new(Id::unique("pouch-menu-area"))
                .order(egui::Order::Foreground)
                .fixed_pos(pos)
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    ui.multiply_opacity(appear);
                    let shadow = egui::epaint::Shadow {
                        offset: [0, 6],
                        blur: 18,
                        spread: 0,
                        color: Color32::from_black_alpha(if pal.dark { 90 } else { 30 }),
                    };
                    ui.painter().add(shadow.as_shape(rect, CornerRadius::same(RADIUS as u8)));
                    paint_menu_bg(ui, rect, MenuBg::Solid, &pal, tint);
                    menu_rows(ui, rect, &lines, &pal)
                });
            picked = area.inner;
            let outside = ctx.input(|i| i.pointer.any_pressed())
                && !ctx.pointer_interact_pos().is_some_and(|p| area.response.rect.contains(p));
            if outside && opened.elapsed().as_secs_f32() > 0.05 {
                close = true;
            }
        }

        if let Some(pick) = picked {
            if let Some(menu) = &self.menu {
                let id = menu.target.id().to_string();
                let action = match pick {
                    Pick::Copy => Action::CopyEntry(id),
                    Pick::Pin => Action::TogglePin(id),
                    Pick::Seal => Action::AskSeal(id),
                    Pick::Remove => Action::Remove(id),
                    Pick::MoveToClipboard => Action::AskUnlock(id, UnlockMode::MoveToClipboard),
                    Pick::Delete => Action::AskDelete(id),
                };
                self.actions.push(action);
            }
            close = true;
        }
        if close {
            self.close_menu();
        }
    }
}

/// Grab and blur the screen where the menu window is about to appear.
fn menu_snapshot(ctx: &egui::Context, x: i64, y: i64, size: Vec2, blur: f32) -> Option<TextureHandle> {
    let path = paths::runtime_dir().join("menu-backdrop.png");
    let region = format!("{x},{y} {}x{}", size.x as i64, size.y as i64);
    let ok = std::process::Command::new("grim")
        .args(["-g", &region, "-t", "png", "-l", "0"])
        .arg(&path)
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        return None;
    }
    let ppp = ctx.pixels_per_point();
    let img =
        imaging::prepare_backdrop(&path, (size.x * ppp) as u32, (size.y * ppp) as u32, blur * ppp, 1.15);
    let _ = std::fs::remove_file(&path);
    Some(crate::ui::texture_from_rgba(ctx, "menu-backdrop", &img?))
}

fn paint_menu_bg(ui: &Ui, rect: Rect, bg: MenuBg, pal: &Palette, tint: f32) {
    let p = ui.painter();
    let r = CornerRadius::same(RADIUS as u8);
    // The same veil as the popup's own background, so both read as one glass.
    let a = tint.clamp(0.0, 1.0);
    let veil = if pal.dark {
        Color32::from_rgba_unmultiplied(28, 28, 28, (a * 255.0) as u8)
    } else {
        Color32::from_rgba_unmultiplied(245, 245, 245, (a * 255.0) as u8)
    };
    match bg {
        MenuBg::Snapshot(tex) => {
            egui::Image::new((tex, rect.size())).corner_radius(r).paint_at(ui, rect);
            p.rect_filled(rect, r, veil);
        }
        MenuBg::Live => {
            p.rect_filled(rect, r, veil);
        }
        MenuBg::Solid => {
            p.rect_filled(rect, r, pal.menu);
        }
    }
    // A faint lit top edge, like acrylic.
    let edge = if pal.dark { Color32::from_white_alpha(14) } else { Color32::from_white_alpha(120) };
    p.hline(rect.left() + RADIUS..=rect.right() - RADIUS, rect.top() + 0.5, Stroke::new(1.0, edge));
    p.rect_stroke(rect, r, Stroke::new(1.0, pal.stroke), StrokeKind::Inside);
}

/// The rows; returns what was clicked.
fn menu_rows(ui: &mut Ui, rect: Rect, lines: &[Line], pal: &Palette) -> Option<Pick> {
    let ctx = ui.ctx().clone();
    let mut picked = None;
    let mut y = rect.top() + INSET;
    for (i, line) in lines.iter().enumerate() {
        let Line::Row { icon, label, hint, danger, pick } = line else {
            let mid = y + SEP_H / 2.0;
            ui.painter().hline(rect.left() + 12.0..=rect.right() - 12.0, mid, Stroke::new(1.0, pal.divider));
            y += SEP_H;
            continue;
        };
        let r = Rect::from_min_size(pos2(rect.left() + INSET, y), vec2(rect.width() - INSET * 2.0, ROW_H));
        y += ROW_H;
        let resp = ui.interact(r, Id::unique(("pouch-menu-row", i)), Sense::click());
        let h = motion::hover(&ctx, resp.id.with("hover"), resp.hovered());
        let press = motion::hover(&ctx, resp.id.with("press"), resp.is_pointer_button_down_on());
        let p = ui.painter();
        if h > 0.0 {
            let fill = if pal.dark { Color32::from_white_alpha(16) } else { Color32::from_black_alpha(10) };
            let fill = mix(
                fill,
                if pal.dark { Color32::from_white_alpha(9) } else { Color32::from_black_alpha(6) },
                press,
            );
            p.rect_filled(r, 4, fill.gamma_multiply(h));
        }
        let fg = if *danger { pal.danger } else { pal.text };
        let icon_color = if *danger { pal.danger } else { mix(pal.text2, pal.text, h) };
        icons::paint(
            p,
            Rect::from_center_size(pos2(r.left() + 18.0, r.center().y), vec2(16.0, 16.0)),
            *icon,
            icon_color,
        );
        p.text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, *label, regular(13.0), fg);
        if let Some(hint) = hint {
            p.text(
                pos2(r.right() - 10.0, r.center().y),
                Align2::RIGHT_CENTER,
                *hint,
                regular(11.5),
                pal.text3,
            );
        }
        if resp.clicked() {
            picked = Some(*pick);
        }
    }
    picked
}
