# Pouch Clipboard

A Windows 11 (Win+V) style clipboard manager for Linux, written in Rust.
Built for Hyprland on Wayland; needs `wl-clipboard` (for `wl-paste --watch`) and, for snapshot blur, `grim`.

## Run

```bash
cargo build --release
./target/release/pouch daemon      # background service (records the clipboard, binds Super+V)
./target/release/pouch toggle      # open/close the popup
./target/release/pouch settings    # settings window
```

Turn on **Settings → Startup & data → Start Pouch with Hyprland** to launch it at login.

## Tabs

- **Clipboard**: text (no length limit) and images/GIFs. Click to paste. Right-click: Copy, Move to secret, Remove.
- **Secret**: items encrypted with their own password (Argon2id + XChaCha20-Poly1305). Only the title shows.
  Left-click asks the password and copies; right-click: Move to clipboard (asks the password), Delete (asks to confirm).
- **Emoji**: search, categories, skin tones, recently used.

Data: `~/.local/share/pouch/` · Settings: `~/.config/pouch/settings.json`
