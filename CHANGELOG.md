# Changelog

## 0.1.5

### Fixed
- An unlocked secret could be recorded in plain text in Pouch's own history when
  "Hide from other clipboard managers" was off. Secrets are now never recorded.
- A damaged `history.json` was silently replaced by an empty history on the next
  copy. It is now kept as `history.json.corrupt-<time>`.
- A damaged vault with no usable backup could be overwritten. Pouch now restores
  the backup, or refuses to write if neither file can be read.
- Turning autostart on or off rewrote `hyprland.lua` non-atomically, and without a
  backup when turning it off. Both are now atomic, with a backup every time, and
  symlinked configs (dotfile managers) keep their link.
- The popup and the Settings window could undo each other's changes to
  `settings.json` (last tab, skin tone). Saves now merge only the changed fields.
- `pouch quit` left Hyprland's blur at Pouch's override; it now restores it, also
  after a crash and restart.
- One slow or stuck client could hold up the background service for 10 seconds.
- A failed GIF decode replaced the still thumbnail with a placeholder.

### Changed
- Passwords for secrets can be up to 128 characters (was 16).
- Key-derivation settings read from the vault are bounds-checked.
- Text items are capped at 32 MB; larger copies are skipped instead of read into memory.
- Save errors are reported (toast in the popup, message in Settings, log in the
  service) instead of being ignored.

### Performance
- The popup no longer copies the whole history and secret list every frame, and
  the emoji lists are built once per skin tone or search instead of every frame.
- The Settings window reads history, vault and autostart state every two seconds
  instead of every frame.

### Development
- 47 unit and integration tests (was 1), covering storage, crypto, IPC, settings
  merging, placement, imaging, Hyprland quoting and autostart edits.
- CI on Linux and Windows: rustfmt, clippy with warnings as errors, tests, and the
  minimum Rust version (1.95).
- The popup and Settings window are split into one module per tab / page.
- `packaging/` is now tracked, so the build scripts and the Windows resource file
  referenced by `build.rs` are in the repository.

## 0.1.0

First release.
