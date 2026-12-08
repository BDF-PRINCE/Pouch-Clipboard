//! System tray icon (StatusNotifierItem, works with Waybar, quickshell, KDE...).

use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem};

use crate::store::{History, Vault};

pub enum TrayEvent {
    Toggle,
    Settings,
    SetPaused(bool),
    ClearHistory,
    Quit,
}

pub struct PouchTray {
    cb: Box<dyn Fn(TrayEvent) + Send + Sync>,
    paused: bool,
}

impl ksni::Tray for PouchTray {
    fn id(&self) -> String {
        "pouch-clipboard".into()
    }

    fn title(&self) -> String {
        "Pouch Clipboard".into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        [16, 22, 24, 32, 48, 64]
            .iter()
            .map(|s| icon(*s, self.paused))
            .collect()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let items = History::load().entries.len();
        let secrets = Vault::load().secrets.len();
        let state = if self.paused { " · recording paused" } else { "" };
        ksni::ToolTip {
            title: "Pouch Clipboard".into(),
            description: format!("{items} items · {secrets} secrets{state}"),
            ..Default::default()
        }
    }

    /// Left click
    fn activate(&mut self, _x: i32, _y: i32) {
        (self.cb)(TrayEvent::Toggle);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: "Open clipboard".into(),
                icon_name: "edit-paste".into(),
                activate: Box::new(|t: &mut Self| (t.cb)(TrayEvent::Toggle)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Settings".into(),
                icon_name: "preferences-system".into(),
                activate: Box::new(|t: &mut Self| (t.cb)(TrayEvent::Settings)),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            CheckmarkItem {
                label: "Pause recording".into(),
                checked: self.paused,
                activate: Box::new(|t: &mut Self| {
                    t.paused = !t.paused;
                    (t.cb)(TrayEvent::SetPaused(t.paused));
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Clear clipboard history".into(),
                icon_name: "edit-clear-history".into(),
                activate: Box::new(|t: &mut Self| (t.cb)(TrayEvent::ClearHistory)),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit Pouch".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|t: &mut Self| (t.cb)(TrayEvent::Quit)),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn spawn(cb: impl Fn(TrayEvent) + Send + Sync + 'static) {
    let tray = PouchTray { cb: Box::new(cb), paused: false };
    match tray.spawn() {
        Ok(handle) => {
            // Keep the service alive for the life of the daemon.
            std::mem::forget(handle);
        }
        Err(e) => eprintln!("pouch: no system tray available ({e})"),
    }
}

/// Draw the tray icon: a blue clipboard with a white sheet (gray when paused).
/// Signed distance fields keep the edges anti-aliased at every size.
fn icon(size: i32, paused: bool) -> ksni::Icon {
    let n = size as f32;
    let board = if paused { [140u8, 140, 140] } else { [0x2f, 0x8c, 0xe6] };
    let paper = [250u8, 250, 250];
    let clip = if paused { [90u8, 90, 90] } else { [0x1a, 0x4f, 0x8f] };
    let line = if paused { [175u8, 175, 175] } else { [0x9c, 0xc8, 0xf2] };

    // Shapes in unit space: (x0, y0, x1, y1, radius, color)
    let shapes: [(f32, f32, f32, f32, f32, [u8; 3]); 6] = [
        (0.16, 0.12, 0.84, 0.96, 0.12, board),
        (0.26, 0.24, 0.74, 0.88, 0.05, paper),
        (0.34, 0.04, 0.66, 0.22, 0.07, clip),
        (0.34, 0.40, 0.66, 0.46, 0.03, line),
        (0.34, 0.55, 0.66, 0.61, 0.03, line),
        (0.34, 0.70, 0.56, 0.76, 0.03, line),
    ];
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = ((x as f32 + 0.5) / n, (y as f32 + 0.5) / n);
            let mut rgba = [0.0f32; 4];
            for (x0, y0, x1, y1, r, c) in shapes {
                let d = rounded_box_sdf(px, py, x0, y0, x1, y1, r) * n;
                let a = (0.5 - d).clamp(0.0, 1.0);
                if a > 0.0 {
                    for i in 0..3 {
                        rgba[i] = rgba[i] * (1.0 - a) + c[i] as f32 * a;
                    }
                    rgba[3] = rgba[3] + a * (1.0 - rgba[3]);
                }
            }
            // ARGB32, network byte order
            data.extend_from_slice(&[
                (rgba[3] * 255.0) as u8,
                rgba[0] as u8,
                rgba[1] as u8,
                rgba[2] as u8,
            ]);
        }
    }
    ksni::Icon { width: size, height: size, data }
}

fn rounded_box_sdf(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (hx, hy) = ((x1 - x0) / 2.0 - r, (y1 - y0) / 2.0 - r);
    let (dx, dy) = ((px - cx).abs() - hx, (py - cy).abs() - hy);
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    outside + dx.max(dy).min(0.0) - r
}
