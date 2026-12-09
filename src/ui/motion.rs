//! Motion: easing curves, tweens and the light effects (glows, the pointer
//! spotlight) the popup and the Settings window animate with.
//!
//! Everything here only asks for a repaint while something is actually
//! moving, so an idle window draws nothing at all.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use egui::emath::TSTransform;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, vec2, Color32, Context, Id, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// Hover fades, presses.
pub const FAST: f32 = 0.13;
/// Sliding indicators, tab and page changes.
pub const NORMAL: f32 = 0.22;
/// Entrances.
pub const SLOW: f32 = 0.34;

static ENABLED: AtomicBool = AtomicBool::new(true);

/// Turn every animation on or off (Settings → Appearance → Animations).
/// Off makes every duration zero, so things land in their final state at once.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// `d`, or zero when animations are off.
pub fn dur(d: f32) -> f32 {
    if enabled() {
        d
    } else {
        0.0
    }
}

// ---------------------------------------------------------------------------
// Easing

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn ease_out_quint(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(5)
}

pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Overshoots a little, then settles: for things that pop into place.
pub fn ease_out_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}

/// A softly damped spring: one gentle overshoot.
pub fn spring(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 {
        return 1.0;
    }
    1.0 - (-6.5 * t).exp() * (t * 9.0).cos()
}

// ---------------------------------------------------------------------------
// Tweens

/// 0 → 1 as `on` turns true, 1 → 0 as it turns false, eased out both ways.
pub fn presence(ctx: &Context, id: Id, on: bool, time: f32) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, on, dur(time), ease_out_cubic)
}

/// Hover / press feedback.
pub fn hover(ctx: &Context, id: Id, on: bool) -> f32 {
    presence(ctx, id, on, FAST)
}

#[derive(Clone, Copy)]
struct Tween {
    from: f32,
    to: f32,
    start: f64,
}

/// Glide a value toward `target` with `ease` over `time` seconds, starting
/// from wherever it is when the target changes (so it never jumps).
pub fn tween(ctx: &Context, id: Id, target: f32, time: f32, ease: fn(f32) -> f32) -> f32 {
    let time = dur(time);
    let now = ctx.input(|i| i.time);
    let value = ctx.data_mut(|d| {
        let tw = d.get_temp_mut_or_insert_with(id, || Tween { from: target, to: target, start: now });
        if tw.to != target {
            let current = sample(tw, now, time, ease);
            *tw = Tween { from: current, to: target, start: now };
        }
        sample(tw, now, time, ease)
    });
    if value != target {
        ctx.request_repaint();
    }
    value
}

fn sample(tw: &Tween, now: f64, time: f32, ease: fn(f32) -> f32) -> f32 {
    if time <= 0.0 {
        return tw.to;
    }
    let t = ((now - tw.start) as f32 / time).clamp(0.0, 1.0);
    if t >= 1.0 {
        tw.to
    } else {
        tw.from + (tw.to - tw.from) * ease(t)
    }
}

/// Linear 0..1 progress of a one-shot animation that started at `start`,
/// after `delay` seconds, lasting `time`. Keeps repainting until it's done.
pub fn since(ctx: &Context, start: Instant, delay: f32, time: f32) -> f32 {
    let time = dur(time);
    if time <= 0.0 {
        return 1.0;
    }
    let t = ((start.elapsed().as_secs_f32() - dur(delay)) / time).clamp(0.0, 1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    t
}

/// Whether a one-shot animation that started at `start` is over.
pub fn finished(start: Instant, time: f32) -> bool {
    start.elapsed().as_secs_f32() >= dur(time)
}

// ---------------------------------------------------------------------------
// Colors and transforms

/// Blend two (premultiplied) colors.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// Scale by `s` around `center`, then move by `offset`.
pub fn scale_about(center: Pos2, s: f32, offset: Vec2) -> TSTransform {
    TSTransform::from_translation(center.to_vec2() + offset)
        * TSTransform::from_scaling(s)
        * TSTransform::from_translation(-center.to_vec2())
}

/// A clip rect that, once `tf` is applied to the shapes (and their clip
/// rects), lands exactly on `screen_clip`. Keeps moving content from painting
/// past rounded window corners while it slides.
pub fn clip_for(tf: TSTransform, screen_clip: Rect) -> Rect {
    tf.inverse() * screen_clip
}

// ---------------------------------------------------------------------------
// Light

/// A soft elliptical glow of `color` centered at `center` with radii `radius`,
/// painted only inside the rounded rectangle `rect` (corner radius `r`), so it
/// never spills past rounded corners onto a transparent window edge.
pub fn glow(painter: &Painter, rect: Rect, r: f32, center: Pos2, radius: Vec2, color: Color32) {
    if let Some(shape) = glow_shape(rect, r, center, radius, color) {
        painter.add(shape);
    }
}

/// The mesh behind [`glow`], for painting it under something drawn earlier.
pub fn glow_shape(rect: Rect, r: f32, center: Pos2, radius: Vec2, color: Color32) -> Option<Shape> {
    if color.a() == 0 || radius.x <= 0.0 || radius.y <= 0.0 {
        return None;
    }
    // Only the part of the rectangle the glow can reach.
    let reach = Rect::from_center_size(center, radius * 2.0).intersect(rect);
    if reach.width() <= 0.0 || reach.height() <= 0.0 {
        return None;
    }
    let rows = ((reach.height() / 8.0).ceil() as usize).clamp(4, 28);
    let cols = ((reach.width() / 10.0).ceil() as usize).clamp(4, 36);
    let mut mesh = Mesh::default();
    mesh.reserve_vertices((rows + 1) * (cols + 1));
    mesh.reserve_triangles(rows * cols * 2);
    for i in 0..=rows {
        let y = reach.top() + reach.height() * i as f32 / rows as f32;
        let inset = corner_inset(rect, r, y);
        let x0 = reach.left().max(rect.left() + inset);
        let x1 = reach.right().min(rect.right() - inset).max(x0);
        for j in 0..=cols {
            let x = x0 + (x1 - x0) * j as f32 / cols as f32;
            let d = vec2((x - center.x) / radius.x, (y - center.y) / radius.y).length_sq();
            let k = (1.0 - d).max(0.0);
            let a = k * k; // smooth falloff, zero at the edge
            mesh.vertices.push(Vertex { pos: pos2(x, y), uv: WHITE_UV, color: color.gamma_multiply(a) });
        }
    }
    let w = (cols + 1) as u32;
    for i in 0..rows as u32 {
        for j in 0..cols as u32 {
            let a = i * w + j;
            mesh.add_triangle(a, a + 1, a + w);
            mesh.add_triangle(a + 1, a + w + 1, a + w);
        }
    }
    Some(Shape::mesh(mesh))
}

/// How far a rounded rectangle's edge is pulled in at height `y`.
fn corner_inset(rect: Rect, r: f32, y: f32) -> f32 {
    if r <= 0.0 {
        return 0.0;
    }
    let dy = if y < rect.top() + r {
        rect.top() + r - y
    } else if y > rect.bottom() - r {
        y - (rect.bottom() - r)
    } else {
        return 0.0;
    };
    let dy = dy.min(r);
    r - (r * r - dy * dy).max(0.0).sqrt()
}

/// The pointer "reveal" light on a hovered card.
pub fn spotlight(painter: &Painter, rect: Rect, r: f32, pointer: Pos2, color: Color32, strength: f32) {
    if strength <= 0.0 {
        return;
    }
    let radius = (rect.width() * 0.55).clamp(90.0, 220.0);
    glow(painter, rect, r, pointer, vec2(radius, radius), color.gamma_multiply(strength));
}

/// A small spinning arc for "working…" states.
pub fn spinner(painter: &Painter, center: Pos2, radius: f32, color: Color32, ctx: &Context) {
    let t = ctx.input(|i| i.time) as f32;
    let start = t * 6.0;
    let sweep = 2.2 + (t * 2.4).sin() * 1.1;
    let n = 24;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = start + sweep * i as f32 / n as f32;
            center + vec2(a.cos(), a.sin()) * radius
        })
        .collect();
    painter.add(Shape::line(pts, Stroke::new(2.0, color)));
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easings_start_at_zero_and_end_at_one() {
        for f in [ease_out_cubic, ease_out_quint, ease_in_out_cubic, ease_out_back, spring] {
            assert!(f(0.0).abs() < 1e-4);
            assert!((f(1.0) - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn mix_hits_both_ends() {
        let a = Color32::from_rgb(10, 20, 30);
        let b = Color32::from_rgb(200, 100, 0);
        assert_eq!(mix(a, b, 0.0), a);
        assert_eq!(mix(a, b, 1.0), b);
    }

    #[test]
    fn corner_inset_is_zero_on_straight_edges_and_full_at_the_corner() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 100.0));
        assert_eq!(corner_inset(rect, 8.0, 50.0), 0.0);
        assert!((corner_inset(rect, 8.0, 0.0) - 8.0).abs() < 1e-4);
        assert!((corner_inset(rect, 8.0, 100.0) - 8.0).abs() < 1e-4);
    }
}
