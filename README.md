# Pouch Clipboard

[![CI](https://github.com/BDF-PRINCE/Pouch-Clipboard/actions/workflows/ci.yml/badge.svg)](https://github.com/BDF-PRINCE/Pouch-Clipboard/actions/workflows/ci.yml)

A clipboard manager for Linux and Windows in the style of the Windows 11 <kbd>Win</kbd>+<kbd>V</kbd> panel, written in Rust.
Press <kbd>Super</kbd>+<kbd>V</kbd> to open a small panel at your cursor with three tabs:

- **Clipboard**: your copy history, text (up to 32 MB per item) and images/GIFs. Click an item to paste it.
  Search it by typing. Right-click: *Copy*, *Pin*, *Move to secret*, *Remove*.
  Pinned items stay at the top and are kept by *Clear all* and the history limit.
  *Clear all* has to be held down for a second (it fills up while you hold), so a stray click can't wipe your history.
- **Secret**: items locked with their own password. Only the title is shown, and you can search by title. Click one and enter its password to copy it.
  Right-click: *Move to clipboard* (asks for the password) or *Delete* (asks you to confirm).
- **Emoji**: an emoji picker with search, categories, skin tones and recently used.

There's also a Settings window (gear icon) and a tray icon.

> **Status: 0.2.0, early.** Where Pouch runs:
>
> | Platform | Support |
> |---|---|
> | **Hyprland (Wayland) with a Lua config** (`~/.config/hypr/hyprland.lua`) | Full. Built and tested on Hyprland 0.57.2 (CachyOS). |
> | **Windows 10 / 11** | Full, as a single portable `.exe` (see [Windows](#windows)). Live blur needs Windows 11. |
> | Other Wayland compositors (KDE, Sway, ...) | History, secrets and emoji work. You bind the shortcut yourself (`pouch toggle`); popup placement, auto-paste and blur tuning are Hyprland-only. |
> | X11, GNOME (no wlr data-control) | Not supported. |
>
> There are no prebuilt downloads yet, so you build it from source (instructions below).

---

## Requirements

**To run:**

| Package (Arch name) | Needed for | Required? |
|---|---|---|
| `hyprland` (Lua config) | hotkey, window rules, auto-paste | **yes** |
| `wl-clipboard` | watching the clipboard (`wl-paste --watch`) | **yes** |
| `noto-fonts` | UI text | recommended |
| `noto-fonts-emoji` | color emoji (otherwise monochrome) | recommended |
| `grim` | "Snapshot" blur mode only | optional |
| `xdg-desktop-portal` + a backend (e.g. `xdg-desktop-portal-hyprland` or `-gtk`) | file picker for custom backgrounds | optional |
| `xdg-utils` | opening links on the About page | optional |
| A tray host (Waybar `tray` module, quickshell, etc.) | tray icon | optional |

**To build:** a Rust toolchain (stable, via [rustup](https://rustup.rs)) and a C linker (`base-devel` on Arch).

Arch / CachyOS, everything at once:

```bash
sudo pacman -S --needed base-devel rustup wl-clipboard grim noto-fonts noto-fonts-emoji xdg-utils
rustup default stable
```

On other distros, install the same things under their local names (Debian/Ubuntu: `build-essential wl-clipboard grim fonts-noto fonts-noto-color-emoji xdg-utils`). You still need Hyprland with a Lua config.

---

## Install

### 1. Build

```bash
git clone https://github.com/BDF-PRINCE/Pouch-Clipboard.git
cd Pouch-Clipboard
cargo build --release
```

The first build takes a few minutes. The result is a single binary: `target/release/pouch`.

### 2. Put it on your PATH

```bash
install -Dm755 target/release/pouch ~/.local/bin/pouch
```

Make sure `~/.local/bin` is on your `PATH` (`echo $PATH`). If it isn't, add `export PATH="$HOME/.local/bin:$PATH"` to your shell profile, or install system-wide with `sudo install -Dm755 target/release/pouch /usr/local/bin/pouch`.

### 3. Start it

```bash
pouch daemon &
```

The daemon records the clipboard, registers <kbd>Super</kbd>+<kbd>V</kbd> with Hyprland and shows the tray icon. Press <kbd>Super</kbd>+<kbd>V</kbd> to check it works.

> If something else is already bound to <kbd>Super</kbd>+<kbd>V</kbd>, Pouch unbinds it and takes the combo over (turn this off in **Settings → Shortcuts**). This only happens at runtime and nothing is written to your Hyprland config: after `pouch quit`, run `hyprctl reload` to get your old bind back.

### 4. Start it at login

**Option A (from the app):** open Settings → **Startup & data** → turn on **Start Pouch with Hyprland**. This:
- writes `~/.config/hypr/config/pouch.lua`
- adds the line `require("config/pouch")` to the end of `~/.config/hypr/hyprland.lua`
- saves a backup of your config first, as `hyprland.lua.pouch-backup`

Turning the switch off removes both again (with another backup first). Both files are written atomically, so a crash can't leave your config half-written.

**Option B (by hand):** add this to `~/.config/hypr/hyprland.lua`:

```lua
hl.on("hyprland.start", function()
  hl.exec_cmd("pouch daemon")
end)
```

If you installed somewhere that isn't on Hyprland's `PATH`, use the full path to the binary.

---

## Usage

### Commands

```text
pouch              same as `pouch daemon`
pouch daemon       run the background service (stays in the foreground; use & or autostart)
pouch toggle       open/close the popup (this is what Super+V runs)
pouch show         open the popup
pouch hide         close the popup
pouch settings     open the Settings window
pouch reload       re-read settings.json (after editing it by hand)
pouch quit         stop the background service
pouch version      print the version
```

`toggle`, `show` and `settings` start the daemon if it isn't running.

### Keyboard (in the popup)

| Key | Action |
|---|---|
| <kbd>↑</kbd> <kbd>↓</kbd> | move the selection |
| <kbd>Enter</kbd> | paste / copy the selected item (while searching: the first match) |
| <kbd>Delete</kbd> | remove the selected item |
| <kbd>Ctrl</kbd>+<kbd>P</kbd> | pin / unpin the selected item |
| <kbd>Shift</kbd>+<kbd>F10</kbd> | open the selected item's menu |
| type, or <kbd>Ctrl</kbd>+<kbd>F</kbd> | search the Clipboard / Secret tab |
| <kbd>Tab</kbd> / <kbd>Shift</kbd>+<kbd>Tab</kbd> | next / previous tab (Clipboard → Secret → Emoji → Clipboard) |
| <kbd>Ctrl</kbd>+<kbd>1</kbd> / <kbd>2</kbd> / <kbd>3</kbd> | Clipboard / Secret / Emoji tab |
| <kbd>Esc</kbd> | clear the search, or close |

### Tray menu

Left-click opens the popup. The right-click menu has: Open clipboard, Settings, Pause recording, Clear history, Quit.

### Settings

Settings save automatically. The sections are:
- **Appearance:** theme, accent, opacity, size, position, animations
- **Background & blur:** live compositor blur or snapshot blur, and custom background images/GIFs, each with its own blur
- **Clipboard:** history limit, images, paste on select, terminal classes for <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd>
- **Secret vault:** auto-clear time, paste on unlock
- **Emoji**
- **Shortcuts:** custom activation keybind
- **Startup & data**
- **About**

---

## Secrets: how they're protected (and what to know)

- Each secret is encrypted with **its own password** using Argon2id (64 MiB, 3 passes) and XChaCha20-Poly1305. The password is never stored.
- Titles are 1–32 characters. Passwords can be up to 128 characters (long passphrases are welcome) and you type them twice.
- **There is no password recovery.** If you forget a secret's password, that secret can't be opened by anyone, including you.
- When you unlock a secret, it's copied with a "sensitive" hint and **cleared from the clipboard after 30 seconds** (unless you copied something else first). You can change the time in Settings.
- An unlocked secret is **never written to Pouch's own history**, even with "Hide from other clipboard managers" turned off. (That setting only controls the hint other managers see.)
- Vault writes are atomic, and the previous version is kept as `secrets.json.bak`. A crash or restart can't leave a half-written vault.
  If `secrets.json` is ever damaged, Pouch restores the backup and keeps the damaged file as `secrets.json.corrupt-<time>`. If neither can be read, Pouch refuses to write rather than replace them.
- The key-derivation settings stored with each secret are checked before use, so a tampered vault file can't make Pouch use gigabytes of memory.
- Moving an image to Secret overwrites the original image file before deleting it. On copy-on-write filesystems (btrfs, the CachyOS default; ZFS) and SSDs the old blocks may survive, so treat that as best effort.

**The normal Clipboard history is *not* encrypted.** It's stored as plain files that only your user can read (folder mode `0700`). Don't keep anything sensitive there: move it to Secret, or remove it.
If `history.json` is ever damaged, Pouch keeps it as `history.json.corrupt-<time>` and starts a fresh history instead of overwriting it.

---

## Where your data lives

| Path | Contents |
|---|---|
| `~/.local/share/pouch/history.json`, `images/`, `thumbs/` | clipboard history |
| `~/.local/share/pouch/secrets.json` (+ `.bak`) | encrypted secrets |
| `~/.local/share/pouch/emoji_recent.json` | recently used emoji |
| `~/.config/pouch/settings.json`, `backgrounds/` | settings and custom backgrounds |
| `$XDG_RUNTIME_DIR/pouch/` | socket, pid files, caches (cleared on reboot) |

Back up `~/.local/share/pouch/secrets.json` if your secrets matter. It's useless without the passwords.

---

## Uninstall

```bash
pouch quit
rm ~/.local/bin/pouch
```

If you turned on autostart, turn it off in Settings first. If you set Hyprland's blur strength from Pouch, `pouch quit` puts your own values back. Or remove it by hand: delete `~/.config/hypr/config/pouch.lua` and the `require("config/pouch")` line in `hyprland.lua`.

To also delete all data, **including secrets, permanently**:

```bash
rm -rf ~/.local/share/pouch ~/.config/pouch
```

---

## Troubleshooting

- **Super+V does nothing:** check the daemon is running (`pouch show`). Run `pouch daemon` in a terminal and read its output. Check `hyprctl binds | grep -i pouch`.
- **Nothing gets recorded:** make sure `wl-paste` is installed (`which wl-paste`). Also check the tray menu: recording might be paused.
- **Emoji show in black and white:** install `noto-fonts-emoji`.
- **No tray icon:** your bar needs a StatusNotifierItem tray (e.g. Waybar's `tray` module). Pouch works fine without one.
- **"Only Hyprland Lua configs are supported"** in Settings: your config is `hyprland.conf`, not `hyprland.lua`. Pouch's hotkey and window rules need the Lua config.

---

## Building an AppImage (optional)

`packaging/build-appimage.sh` packs the release build into `dist/Pouch-<version>-x86_64.AppImage`. It needs [appimagetool](https://github.com/AppImage/appimagetool/releases):

```bash
APPIMAGETOOL=/path/to/appimagetool-x86_64.AppImage packaging/build-appimage.sh
```

Note: the AppImage only runs on systems with a glibc at least as new as the one it was built on. Build it on the oldest distro you want to support.

---

## Support

- GitHub: [BDF-PRINCE](https://github.com/BDF-PRINCE)
- Ko-fi: [ko-fi.com/bdf_prince](https://ko-fi.com/bdf_prince)

## License

See [LICENSE](LICENSE).

## Windows

`Pouch-<version>-x86_64.exe` is a single portable file: run it and Pouch starts
in the notification area. **Win + V** opens Pouch instead of Windows' own
clipboard history while it runs (change it in Settings > Shortcuts). Live blur
uses Windows 11 acrylic; on Windows 10 pick *Snapshot*. Data lives in
`%APPDATA%\pouch`. Settings > Startup & data adds Pouch to your startup apps.

To build it yourself on Windows, install Rust and run `cargo build --release`
(the result is `target\release\pouch.exe`). From Linux, use the Docker
script below.

## Building the release files

```bash
packaging/build-appimage.sh   # dist/Pouch-<version>-x86_64.AppImage (glibc 2.31+, built in Docker)
packaging/build-windows.sh    # dist/Pouch-<version>-x86_64.exe (MinGW-w64, built in Docker)
```

The AppImage script needs `appimagetool` (or `APPIMAGETOOL=/path/to/it`).

## Development

Pouch needs Rust 1.95 or newer.

```bash
cargo test                                 # unit and integration tests
cargo clippy --all-targets -- -D warnings  # lints (CI fails on any warning)
cargo fmt                                  # formatting (settings in rustfmt.toml)
```

CI runs all three on Linux and Windows for every push and pull request.

How the code is laid out:

| Path | What it does |
|---|---|
| `src/daemon.rs` | the background service: clipboard watcher, IPC server, popup placement, auto-paste |
| `src/ipc.rs` | the JSON-lines protocol between the windows and the service |
| `src/store.rs` | history and vault files (atomic writes, backups, damaged-file handling) |
| `src/crypto.rs` | sealing and opening secrets (Argon2id + XChaCha20-Poly1305) |
| `src/config.rs` | settings, with merge-on-save so the windows never undo each other |
| `src/clip.rs`, `src/clip_win.rs` | reading and writing the clipboard on Wayland / Windows |
| `src/hypr.rs` | Hyprland integration through `hyprctl eval` |
| `src/win.rs`, `src/tray_win.rs` | Win32: hotkey hook, focus, placement, acrylic, tray |
| `src/ui/popup/` | the popup, one file per tab plus dialogs and actions |
| `src/ui/settings/` | the Settings window, grouped by page |
