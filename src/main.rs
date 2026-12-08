//! Pouch Clipboard — a Windows 11 (Win+V) style clipboard manager for Linux.

mod clip;
mod config;
mod crypto;
mod daemon;
mod hypr;
mod imaging;
mod ipc;
mod paths;
mod store;
mod tray;
mod ui;
mod util;

use std::time::Duration;

const HELP: &str = "\
Pouch Clipboard

USAGE:
    pouch [COMMAND]

COMMANDS:
    daemon      Run the background service (default when no command is given)
    toggle      Open or close the popup (bind this to Super+V)
    show        Open the popup
    hide        Close the popup
    settings    Open the Settings window
    reload      Re-read settings (keybind, window rules, blur)
    quit        Stop the background service
    help        Show this help
";

fn main() {
    let cmd = std::env::args().nth(1).unwrap_or_else(|| "daemon".into());
    match cmd.as_str() {
        "daemon" => daemon::run(),
        "ui" => {
            if let Err(e) = ui::popup::run() {
                eprintln!("pouch: popup failed: {e}");
            }
        }
        "settings-ui" => {
            if let Err(e) = ui::settings::run() {
                eprintln!("pouch: settings failed: {e}");
            }
        }
        "toggle" => send_or_start(ipc::Request::Toggle),
        "show" => send_or_start(ipc::Request::Show),
        "hide" => send(ipc::Request::Hide),
        "settings" => send_or_start(ipc::Request::OpenSettings),
        "reload" => send(ipc::Request::Reload),
        "quit" => send(ipc::Request::Quit),
        "help" | "-h" | "--help" => print!("{HELP}"),
        "version" | "-V" | "--version" => println!("pouch {}", env!("CARGO_PKG_VERSION")),
        other => {
            eprintln!("pouch: unknown command '{other}'\n");
            eprint!("{HELP}");
            std::process::exit(2);
        }
    }
}

fn send(req: ipc::Request) {
    match ipc::send(&req) {
        Ok(r) if r.ok => {}
        Ok(r) => {
            eprintln!("pouch: {}", r.error.unwrap_or_default());
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("pouch: the background service isn't running ({e})");
            std::process::exit(1);
        }
    }
}

/// Send a request, starting the daemon first if needed.
fn send_or_start(req: ipc::Request) {
    if ipc::send(&req).is_ok() {
        return;
    }
    daemon::spawn_detached();
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        if ipc::daemon_running() {
            send(req);
            return;
        }
    }
    eprintln!("pouch: couldn't start the background service");
    std::process::exit(1);
}
