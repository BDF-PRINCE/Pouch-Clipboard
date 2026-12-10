# Changelog

## Unreleased

### Added
- Search in the Clipboard and Secret tabs: start typing (or press Ctrl+F) to
  filter. Every word must match; images match "image", "png", "gif" and so on,
  secrets match by title. Enter picks the first match, Esc clears the search.
- Pin clipboard items (right-click → Pin, or Ctrl+P on the selected item).
  Pinned items sit at the top with a pin icon and are kept by "Clear all",
  "Clear history" and the history limit.
- Tab / Shift+Tab cycle through the tabs: Clipboard → Secret → Emoji.

### Changed
- "Clear all" in the popup has to be held for a second. Pressing it shows
  "Hold to clear" and water fills the button from left to right; let go early
  and it drains back without clearing anything.
- The right-click / "…" menu is redrawn: compact rows with shortcut hints and
  a divider above the red Remove / Delete. On Hyprland it's a small window of
  its own, so it can reach past the popup's edges, with the same background as
  the popup (live blur, blurred snapshot or solid). Shift+F10 opens it for the
  selected item.

## 0.2.0: Make it pretty

### Added
- Motion throughout the popup: cards stagger in when it opens, tab content
  slides in from the side of the tab you picked, and the tab selection glides
  between tabs with a stretching accent pill.
- Cards light up under the pointer (a soft spotlight that follows it), fade
  their hover and press states, and squeeze slightly when pressed. The
  keyboard selection ring settles into place.
- Removing an item folds its card away; "Clear all" sweeps the cards out one
  after another; items that arrive while the popup is open grow in. The item
  count rolls to its new value.
- A soft accent glow lights the top of the popup and drifts to the active tab.
- Dialogs spring up from the backdrop; the Save / Unlock button shows a
  spinner while the password is processed. Toasts spring up with an icon.
- Emoji grow on hover, the category pill slides, and the skin-tone row opens
  and closes with its hands popping in.
- Settings: the navigation selection glides between pages, pages rise in,
  rows brighten on hover, toggles slide with a little overshoot and cross-fade,
  and changing the theme or accent color morphs the whole window to the new
  colors. Scroll areas fade content out at their edges.
- **Appearance → Animations** turns all of Pouch's own motion off.

### Changed
- The tray menu is plainer: no item icons, and "Clear clipboard history" /
  "Quit Pouch" are now "Clear history" / "Quit".
- Keyboard selection (↑/↓) now scrolls the selected item into view.

### Performance
- The popup no longer redraws twice a second to check for changes. A
  background thread watches the history and vault files and wakes it only when
  one changes, so an idle popup draws nothing.
- The Settings window no longer redraws every second or parses the whole
  history on the UI thread every two seconds: a background thread does that
  and wakes it only when something changed.
- Image thumbnails decode on a background thread (and fade in), so opening a
  history full of images doesn't stall the first frame.
- Text previews are laid out once per item instead of every frame.
- Animated GIFs wake the popup exactly when their next frame is due.
- The ~10 MB color emoji font loads on a background thread instead of
  delaying every window's startup.
- Every animation asks for frames only while it is moving.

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
