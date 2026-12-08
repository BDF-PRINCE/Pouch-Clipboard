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

/// Tray icon: the Pouch glyph in a light color (gray while recording is paused).
fn icon(size: i32, paused: bool) -> ksni::Icon {
    let color = if paused { [138, 138, 138] } else { [236, 236, 236] };
    let img = crate::brand::glyph(size as u32, color, 0.04)
        .unwrap_or_else(|| image::RgbaImage::new(size as u32, size as u32));
    // ARGB32, network byte order
    let data = img.pixels().flat_map(|p| [p.0[3], p.0[0], p.0[1], p.0[2]]).collect();
    ksni::Icon { width: size, height: size, data }
}
