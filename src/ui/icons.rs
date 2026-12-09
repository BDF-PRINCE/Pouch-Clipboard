//! Small line icons in the spirit of Fluent System Icons, painted as vectors so
//! they stay crisp at any scale and take the theme color.

use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Gear,
    Close,
    Clipboard,
    Lock,
    Smiley,
    Image,
    Pin,
    Trash,
    Copy,
    MoveToSecret,
    MoveToClipboard,
    Search,
    Eye,
    EyeOff,
    More,
    Palette,
    Blur,
    Keyboard,
    Rocket,
    Info,
    Plus,
    Check,
    Text,
    Folder,
    Clock,
    Coffee,
    Code,
}

pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    // Design grid: 20x20 units centered in rect.
    let u = s / 20.0;
    let at = |x: f32, y: f32| pos2(c.x + (x - 10.0) * u, c.y + (y - 10.0) * u);
    let stroke = Stroke::new((1.35 * u).max(1.1), color);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|(x, y)| at(*x, *y)).collect(), stroke));
    };
    let rrect = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        p.rect_stroke(Rect::from_min_max(at(x0, y0), at(x1, y1)), (r * u) as u8, stroke, StrokeKind::Middle);
    };
    let circle = |x: f32, y: f32, r: f32| {
        p.circle_stroke(at(x, y), r * u, stroke);
    };
    let dot = |x: f32, y: f32, r: f32| {
        p.circle_filled(at(x, y), r * u, color);
    };

    match icon {
        Icon::Gear => {
            // Eight rounded teeth around a ring.
            let n = 8;
            let mut pts: Vec<Pos2> = Vec::new();
            for i in 0..(n * 4) {
                let t = i as f32 / (n * 4) as f32 * std::f32::consts::TAU;
                let phase = i % 4;
                let r = if phase == 0 || phase == 1 { 7.6 } else { 6.0 };
                pts.push(at(10.0 + r * t.cos(), 10.0 + r * t.sin()));
            }
            p.add(Shape::closed_line(pts, stroke));
            circle(10.0, 10.0, 2.6);
        }
        Icon::Close => {
            line(&[(5.0, 5.0), (15.0, 15.0)]);
            line(&[(15.0, 5.0), (5.0, 15.0)]);
        }
        Icon::Clipboard => {
            rrect(4.5, 4.0, 15.5, 18.0, 2.0);
            rrect(7.5, 2.5, 12.5, 5.5, 1.0);
            line(&[(7.5, 10.0), (12.5, 10.0)]);
            line(&[(7.5, 13.0), (11.0, 13.0)]);
        }
        Icon::Lock => {
            // Same visual height as the clipboard icon (2.5 → 18).
            rrect(3.5, 9.0, 16.5, 18.0, 2.2);
            p.add(Shape::line(
                arc(at(10.0, 6.0), 3.5 * u, std::f32::consts::PI, std::f32::consts::TAU, 14),
                stroke,
            ));
            line(&[(6.5, 9.0), (6.5, 6.0)]);
            line(&[(13.5, 9.0), (13.5, 6.0)]);
            dot(10.0, 13.5, 1.25);
        }
        Icon::Smiley => {
            circle(10.0, 10.0, 7.5);
            dot(7.4, 8.3, 0.9);
            dot(12.6, 8.3, 0.9);
            p.add(Shape::line(arc(at(10.0, 10.0), 4.2 * u, 0.6, std::f32::consts::PI - 0.6, 10), stroke));
        }
        Icon::Image => {
            rrect(3.0, 4.5, 17.0, 15.5, 2.0);
            line(&[(3.5, 14.0), (8.0, 9.5), (11.5, 13.0), (13.5, 11.0), (16.5, 14.0)]);
            circle(13.0, 8.0, 1.2);
        }
        Icon::Pin => {
            // A thumbtack, tilted 45°.
            line(&[(11.0, 3.5), (16.5, 9.0)]);
            line(&[(11.0, 3.5), (9.0, 7.5), (5.5, 8.5), (11.5, 14.5), (12.5, 11.0), (16.5, 9.0)]);
            line(&[(8.5, 11.5), (4.0, 16.0)]);
        }
        Icon::Trash => {
            line(&[(4.0, 5.5), (16.0, 5.5)]);
            line(&[(8.0, 5.5), (8.5, 3.5), (11.5, 3.5), (12.0, 5.5)]);
            line(&[(5.5, 5.5), (6.5, 16.5), (13.5, 16.5), (14.5, 5.5)]);
            line(&[(8.5, 8.5), (8.7, 13.5)]);
            line(&[(11.5, 8.5), (11.3, 13.5)]);
        }
        Icon::Copy => {
            rrect(7.0, 7.0, 16.0, 17.0, 2.0);
            line(&[(13.0, 4.5), (13.0, 4.0), (5.5, 4.0), (4.0, 5.5), (4.0, 14.0), (4.5, 14.0)]);
        }
        Icon::MoveToSecret => {
            rrect(7.0, 10.0, 16.5, 17.5, 1.8);
            line(&[(9.2, 10.0), (9.2, 8.0)]);
            line(&[(14.3, 10.0), (14.3, 8.0)]);
            p.add(Shape::line(
                arc(at(11.75, 8.0), 2.55 * u, std::f32::consts::PI, std::f32::consts::TAU, 10),
                stroke,
            ));
            line(&[(2.5, 6.0), (6.5, 6.0)]);
            line(&[(5.0, 4.0), (6.8, 6.0), (5.0, 8.0)]);
        }
        Icon::MoveToClipboard => {
            rrect(6.5, 5.0, 16.5, 17.5, 2.0);
            rrect(9.0, 3.5, 14.0, 6.5, 1.0);
            line(&[(2.5, 12.0), (10.5, 12.0)]);
            line(&[(8.0, 9.5), (10.7, 12.0), (8.0, 14.5)]);
        }
        Icon::Search => {
            circle(8.5, 8.5, 5.0);
            line(&[(12.2, 12.2), (16.5, 16.5)]);
        }
        Icon::Eye | Icon::EyeOff => {
            let top = arc(at(10.0, 15.5), 9.0 * u, -2.45, -0.69, 14);
            let bot = arc(at(10.0, 4.5), 9.0 * u, 0.69, 2.45, 14);
            p.add(Shape::line(top, stroke));
            p.add(Shape::line(bot, stroke));
            circle(10.0, 10.0, 2.4);
            if icon == Icon::EyeOff {
                line(&[(4.0, 4.0), (16.0, 16.0)]);
            }
        }
        Icon::More => {
            dot(5.0, 10.0, 1.2);
            dot(10.0, 10.0, 1.2);
            dot(15.0, 10.0, 1.2);
        }
        Icon::Palette => {
            p.add(Shape::line(arc(at(10.0, 10.0), 7.5 * u, 0.9, std::f32::consts::TAU + 0.35, 28), stroke));
            line(&[(14.8, 15.8), (13.2, 13.6), (15.2, 12.0), (17.4, 12.8)]);
            dot(7.0, 8.0, 1.0);
            dot(10.5, 6.2, 1.0);
            dot(6.5, 12.0, 1.0);
        }
        Icon::Blur => {
            for (i, r) in [1.4f32, 1.1, 0.8].iter().enumerate() {
                let x = 5.0 + i as f32 * 5.0;
                dot(x, 5.5, *r);
                dot(x, 10.0, *r + 0.2);
                dot(x, 14.5, *r);
            }
        }
        Icon::Keyboard => {
            rrect(2.5, 5.0, 17.5, 15.0, 2.0);
            for x in [5.5, 8.5, 11.5, 14.5] {
                dot(x, 8.2, 0.7);
            }
            line(&[(6.5, 12.0), (13.5, 12.0)]);
        }
        Icon::Rocket => {
            line(&[(10.0, 2.5), (13.5, 7.0), (13.5, 13.5), (6.5, 13.5), (6.5, 7.0), (10.0, 2.5)]);
            circle(10.0, 8.5, 1.4);
            line(&[(6.5, 10.5), (4.0, 13.0), (4.0, 15.5), (6.5, 13.5)]);
            line(&[(13.5, 10.5), (16.0, 13.0), (16.0, 15.5), (13.5, 13.5)]);
            line(&[(8.5, 15.5), (10.0, 18.0), (11.5, 15.5)]);
        }
        Icon::Info => {
            circle(10.0, 10.0, 7.5);
            line(&[(10.0, 9.0), (10.0, 14.0)]);
            dot(10.0, 6.5, 0.9);
        }
        Icon::Plus => {
            line(&[(10.0, 4.0), (10.0, 16.0)]);
            line(&[(4.0, 10.0), (16.0, 10.0)]);
        }
        Icon::Check => {
            line(&[(4.5, 10.5), (8.3, 14.2), (15.5, 6.0)]);
        }
        Icon::Text => {
            line(&[(5.0, 5.0), (15.0, 5.0)]);
            line(&[(10.0, 5.0), (10.0, 15.5)]);
        }
        Icon::Folder => {
            line(&[(3.0, 15.5), (3.0, 4.5), (8.0, 4.5), (9.5, 6.5), (17.0, 6.5), (17.0, 15.5), (3.0, 15.5)]);
            line(&[(3.0, 9.0), (17.0, 9.0)]);
        }
        Icon::Clock => {
            circle(10.0, 10.0, 7.5);
            line(&[(10.0, 5.5), (10.0, 10.0), (13.0, 12.0)]);
        }
        Icon::Coffee => {
            // Cup with handle, saucer and steam.
            line(&[
                (3.5, 8.5),
                (14.0, 8.5),
                (13.2, 15.0),
                (11.5, 16.5),
                (6.0, 16.5),
                (4.3, 15.0),
                (3.5, 8.5),
            ]);
            p.add(Shape::line(arc(at(14.6, 11.2), 2.3 * u, -1.75, 1.75, 10), stroke));
            line(&[(2.5, 18.5), (15.0, 18.5)]);
            line(&[(6.5, 6.5), (7.3, 5.0), (6.5, 3.5)]);
            line(&[(10.0, 6.5), (10.8, 5.0), (10.0, 3.5)]);
        }
        Icon::Code => {
            line(&[(7.0, 5.5), (2.8, 10.0), (7.0, 14.5)]);
            line(&[(13.0, 5.5), (17.2, 10.0), (13.0, 14.5)]);
            line(&[(11.3, 4.0), (8.7, 16.0)]);
        }
    }
}

fn arc(center: Pos2, r: f32, a0: f32, a1: f32, n: usize) -> Vec<Pos2> {
    (0..=n)
        .map(|i| {
            let t = a0 + (a1 - a0) * i as f32 / n as f32;
            center + vec2(r * t.cos(), r * t.sin())
        })
        .collect()
}

/// An icon-only button like the ones in the Windows title bars (subtle hover fill).
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    size: egui::Vec2,
    color: Color32,
    hover_fill: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let ctx = ui.ctx();
    let h = crate::ui::motion::hover(ctx, resp.id.with("hover"), resp.hovered());
    if h > 0.0 {
        ui.painter().rect_filled(rect, 4, hover_fill.gamma_multiply(h));
    }
    let press = crate::ui::motion::hover(ctx, resp.id.with("press"), resp.is_pointer_button_down_on());
    let icon_rect = Rect::from_center_size(rect.center(), vec2(16.0, 16.0) * (1.0 - 0.14 * press));
    let c = crate::ui::motion::mix(color, crate::ui::with_alpha(color, 0.65), press);
    paint(ui.painter(), icon_rect, icon, c);
    resp
}
