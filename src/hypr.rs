//! Hyprland integration through `hyprctl eval` (Lua API, Hyprland 0.5x+).
//!
//! Nothing here edits the user's config files: binds and window rules are
//! registered at runtime and re-registered when Hyprland reloads its config.

#[cfg(unix)]
use std::io::{BufRead, BufReader};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(unix)]
use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

use crate::config::{BackgroundMode, BlurEngine, Settings};

pub const POPUP_CLASS: &str = "pouch-popup";
pub const SETTINGS_CLASS: &str = "pouch-settings";
/// The popup's right-click menu, a window of its own.
pub const MENU_CLASS: &str = "pouch-menu";

pub fn available() -> bool {
    cfg!(unix)
        && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
        && Command::new("hyprctl").arg("version").output().map(|o| o.status.success()).unwrap_or(false)
}

/// Wrap any string as a Lua long-bracket literal (no escaping needed).
pub fn lua_str(s: &str) -> String {
    let mut level = 1;
    loop {
        let close = format!("]{}]", "=".repeat(level));
        if !s.contains(&close) {
            return format!("[{eq}[{s}]{eq}]", eq = "=".repeat(level));
        }
        level += 1;
    }
}

/// Quote a string for /bin/sh.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

pub fn eval(code: &str) -> Result<String, String> {
    let out = Command::new("hyprctl").arg("eval").arg(code).output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.to_lowercase().starts_with("error") || !out.status.success() {
        Err(text)
    } else {
        Ok(text)
    }
}

fn json(args: &[&str]) -> Option<Value> {
    let out = Command::new("hyprctl").arg("-j").args(args).output().ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

/// Top-left corner of the first window of this class, in layout coordinates.
pub fn window_pos(class: &str) -> Option<(f64, f64)> {
    let v = json(&["clients"])?;
    let c = v.as_array()?.iter().find(|c| c["class"] == class)?;
    Some((c["at"][0].as_f64()?, c["at"][1].as_f64()?))
}

/// The rule that places the next menu window at (x, y), w x h: floating,
/// borderless, rounded, blurred like the popup when `blur`, and without
/// taking keyboard focus from the popup when it appears.
pub fn menu_rule(x: i64, y: i64, w: i64, h: i64, radius: i64, blur: bool) -> Result<(), String> {
    eval(&format!(
        r#"if _G.__pouch_rule_menu then pcall(function() _G.__pouch_rule_menu:set_enabled(false) end) end
_G.__pouch_rule_menu = hl.window_rule({{
  name = "pouch-menu",
  match = {{ class = "^{class}$" }},
  float = true,
  pin = true,
  move = "{x} {y}",
  size = "{w} {h}",
  border_size = 0,
  no_shadow = true,
  rounding = {radius},
  no_blur = {no_blur},
  no_anim = true,
  no_initial_focus = true,
}})"#,
        class = MENU_CLASS,
        no_blur = !blur,
    ))
    .map(|_| ())
}

pub fn cursor_pos() -> Option<(f64, f64)> {
    let v = json(&["cursorpos"])?;
    Some((v["x"].as_f64()?, v["y"].as_f64()?))
}

#[derive(Debug, Clone)]
pub struct Monitor {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// left, top, right, bottom
    pub reserved: [f64; 4],
    pub focused: bool,
}

pub fn monitors() -> Vec<Monitor> {
    let Some(Value::Array(list)) = json(&["monitors"]) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|m| {
            let scale = m["scale"].as_f64().unwrap_or(1.0).max(0.1);
            let transform = m["transform"].as_i64().unwrap_or(0);
            let (mut w, mut h) = (m["width"].as_f64()? / scale, m["height"].as_f64()? / scale);
            if transform % 2 == 1 {
                std::mem::swap(&mut w, &mut h);
            }
            let r = m["reserved"].as_array();
            let res = |i: usize| r.and_then(|a| a.get(i)).and_then(|v| v.as_f64()).unwrap_or(0.0);
            Some(Monitor {
                x: m["x"].as_f64()?,
                y: m["y"].as_f64()?,
                w,
                h,
                reserved: [res(0), res(1), res(2), res(3)],
                focused: m["focused"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

/// (address, class) of the focused window.
pub fn active_window() -> Option<(String, String)> {
    let v = json(&["activewindow"])?;
    let addr = v["address"].as_str()?.to_string();
    let class = v["class"].as_str().unwrap_or("").to_string();
    if addr.is_empty() {
        None
    } else {
        Some((addr, class))
    }
}

/// Binds that already use this key combo (other than Pouch's own).
pub fn conflicting_binds(mods: &[String], key: &str) -> Vec<String> {
    let Some(Value::Array(binds)) = json(&["binds"]) else {
        return Vec::new();
    };
    let want_mask = modmask(mods);
    binds
        .iter()
        .filter(|b| {
            b["modmask"].as_i64() == Some(want_mask)
                && b["key"].as_str().map(|k| k.eq_ignore_ascii_case(key)).unwrap_or(false)
        })
        .map(|b| {
            let arg = b["arg"].as_str().unwrap_or("");
            let disp = b["dispatcher"].as_str().unwrap_or("");
            if arg.is_empty() {
                disp.to_string()
            } else {
                format!("{disp} {arg}")
            }
        })
        .filter(|s| !s.contains("pouch"))
        .collect()
}

fn modmask(mods: &[String]) -> i64 {
    let mut m = 0;
    for x in mods {
        m |= match x.to_uppercase().as_str() {
            "SHIFT" => 1,
            "CTRL" | "CONTROL" => 4,
            "ALT" => 8,
            "SUPER" | "WIN" | "META" => 64,
            _ => 0,
        };
    }
    m
}

/// Register Pouch's window rules and activation bind with the running Hyprland.
///
/// Binds Pouch takes over aren't restored here: the user's own binds come back
/// when Hyprland reloads its config.
pub fn apply(settings: &Settings, exe: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let live_blur =
        settings.background == BackgroundMode::GlobalBlur && settings.blur_engine == BlurEngine::Compositor;
    let anim = if settings.open_animation { "animation = \"popin 90%\"," } else { "no_anim = true," };
    let rules = format!(
        r#"
local function reset(name)
  if _G[name] then pcall(function() _G[name]:set_enabled(false) end) end
end
reset("__pouch_rule_popup")
reset("__pouch_rule_settings")
_G.__pouch_rule_popup = hl.window_rule({{
  name = "pouch-popup",
  match = {{ class = "^{popup}$" }},
  float = true,
  pin = true,
  border_size = 0,
  no_shadow = true,
  rounding = {radius},
  no_blur = {no_blur},
  {anim}
}})
_G.__pouch_rule_settings = hl.window_rule({{
  name = "pouch-settings",
  match = {{ class = "^{settings}$" }},
  float = true,
  center = true,
  size = "1000 700",
  border_size = 0,
  rounding = {radius},
}})
"#,
        popup = POPUP_CLASS,
        settings = SETTINGS_CLASS,
        radius = settings.corner_radius.round() as i32,
        no_blur = !live_blur,
    );
    if let Err(e) = eval(&rules) {
        errors.push(format!("window rules: {e}"));
    }

    // Activation shortcut
    let combo = settings.hotkey_string();
    let cmd = format!("{} toggle", sh_quote(exe));
    let mut bind = String::from(
        "if _G.__pouch_bind then pcall(function() _G.__pouch_bind:remove() end) _G.__pouch_bind = nil end\n",
    );
    if settings.bind_hotkey {
        if settings.take_over_hotkey {
            bind.push_str(&format!("pcall(hl.unbind, {})\n", lua_str(&combo)));
        }
        bind.push_str(&format!(
            "_G.__pouch_bind = hl.bind({}, hl.dsp.exec_cmd({}))\n",
            lua_str(&combo),
            lua_str(&cmd)
        ));
    }
    if let Err(e) = eval(&bind) {
        errors.push(format!("keybind {combo}: {e}"));
    }

    // Optional: override Hyprland's own blur strength (affects every window).
    if settings.override_compositor_blur {
        let code = format!(
            "hl.config({{ decoration = {{ blur = {{ enabled = true, size = {}, passes = {} }} }} }})",
            settings.compositor_blur_size.clamp(1, 40),
            settings.compositor_blur_passes.clamp(1, 6)
        );
        if let Err(e) = eval(&code) {
            errors.push(format!("blur override: {e}"));
        }
    }
    errors
}

/// Read an integer config option, e.g. `input:follow_mouse`.
pub fn get_int(option: &str) -> Option<i64> {
    json(&["getoption", option])?["int"].as_i64()
}

pub fn get_blur() -> Option<(i64, i64)> {
    Some((get_int("decoration:blur:size")?, get_int("decoration:blur:passes")?))
}

/// Set `input.follow_mouse` and `input.float_switch_override_focus`.
pub fn set_focus_mode(follow_mouse: i64, float_switch: i64) {
    let _ = eval(&format!(
        "hl.config({{ input = {{ follow_mouse = {follow_mouse}, float_switch_override_focus = {float_switch} }} }})"
    ));
}

pub fn set_blur(size: i64, passes: i64) {
    let _ =
        eval(&format!("hl.config({{ decoration = {{ blur = {{ size = {size}, passes = {passes} }} }} }})"));
}

/// Launch a command through Hyprland so the window rules (position, size) apply
/// from the very first frame.
pub fn exec_with_rules(cmd: &str, rules: &[(&str, String)]) -> Result<(), String> {
    let table: Vec<String> = rules.iter().map(|(k, v)| format!("{k} = {}", lua_str(v))).collect();
    eval(&format!("hl.exec_cmd({}, {{ {} }})", lua_str(cmd), table.join(", "))).map(|_| ())
}

pub fn send_shortcut(mods: &str, key: &str, window_address: &str) -> Result<(), String> {
    eval(&format!(
        "hl.dispatch(hl.dsp.send_shortcut({{ mods = {}, key = {}, window = {} }}))",
        lua_str(mods),
        lua_str(key),
        lua_str(&format!("address:{window_address}"))
    ))
    .map(|_| ())
}

/// Give the window of this class keyboard focus without moving the pointer.
/// Focusing through the dispatcher warps the cursor to the window's middle
/// (unless `cursor:no_warps` is set), so the cursor is put straight back, in
/// the same call so no frame shows it in the middle.
pub fn focus_class_keep_cursor(class: &str) {
    let mut code =
        format!("hl.dispatch(hl.dsp.focus({{ window = {} }}))", lua_str(&format!("class:^{class}$")));
    if let Some((x, y)) = cursor_pos() {
        code.push_str(&format!(
            "\nhl.dispatch(hl.dsp.cursor.move({{ x = {}, y = {} }}))",
            x.round() as i64,
            y.round() as i64
        ));
    }
    let _ = eval(&code);
}

pub fn focus_class(class: &str) {
    let _ =
        eval(&format!("hl.dispatch(hl.dsp.focus({{ window = {} }}))", lua_str(&format!("class:^{class}$"))));
}

#[cfg(unix)]
fn event_socket() -> Option<PathBuf> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    let base = dirs::runtime_dir()?;
    Some(base.join("hypr").join(sig).join(".socket2.sock"))
}

/// Block forever, calling `on_reload` every time Hyprland reloads its config.
#[cfg(unix)]
pub fn watch_config_reloads(mut on_reload: impl FnMut()) {
    loop {
        if let Some(path) = event_socket() {
            if let Ok(stream) = UnixStream::connect(&path) {
                for line in BufReader::new(stream).lines() {
                    let Ok(line) = line else { break };
                    if line.starts_with("configreloaded>>") {
                        // Give Hyprland a moment to finish applying the config.
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        on_reload();
                    }
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
}

/// Lua snippet for autostart (written only when the user asks in Settings).
#[cfg_attr(windows, allow(dead_code))]
pub fn autostart_snippet(exe: &str) -> String {
    format!(
        "-- Added by Pouch Clipboard (Settings > Startup). Delete this file to undo.\nhl.on(\"hyprland.start\", function()\n  hl.exec_cmd({})\nend)\n",
        lua_str(&format!("{} daemon", sh_quote(exe)))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lua_strings_can_hold_anything() {
        assert_eq!(lua_str("abc"), "[=[abc]=]");
        assert_eq!(lua_str("a]=]b"), "[==[a]=]b]==]");
        assert_eq!(lua_str("]=]]==]"), "[===[]=]]==]]===]");
        assert_eq!(lua_str(""), "[=[]=]");
    }

    #[test]
    fn shell_quoting_survives_quotes_and_spaces() {
        assert_eq!(sh_quote("/opt/My Apps/pouch"), "'/opt/My Apps/pouch'");
        assert_eq!(sh_quote("it's"), r"'it'\''s'");
        assert_eq!(sh_quote("$(rm -rf ~)"), "'$(rm -rf ~)'");
    }

    #[test]
    fn modifier_masks_match_hyprland() {
        let m = |v: &[&str]| modmask(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(m(&["SUPER"]), 64);
        assert_eq!(m(&["super", "shift"]), 65);
        assert_eq!(m(&["CTRL", "ALT"]), 12);
        assert_eq!(m(&["WIN", "META"]), 64);
        assert_eq!(m(&["HYPER"]), 0);
    }

    #[test]
    fn autostart_snippet_quotes_the_path() {
        let s = autostart_snippet("/home/me/My Apps/pouch");
        assert!(s.contains("'/home/me/My Apps/pouch' daemon"));
        assert!(s.starts_with("-- Added by Pouch"));
    }
}
