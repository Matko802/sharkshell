# Rust Clock Menu Design

## Goal

Finish porting `config/modules/ClockMenu.qml` into a native `sharkshelld` layer-surface menu, matching the existing Rust settings menu architecture and the behavior described in the prior session specification.

## What Exists

- `sharkshelld/src/bar/model.rs` has uncommitted groundwork: `Theme.tertiary`, notification/media/stats/idle/visualizer state, and message parsing.
- `sharkshelld/src/bar/settings_menu.rs` provides the drawing, animation, IPC, and pixmap helpers to reuse.
- `sharkshelld/src/bar/mod.rs` owns surfaces, events, visualizer frames, and settings lifecycle.
- `clock_menu.rs` does not exist yet. `MenuBox.qml` and `shell.qml` still render the QML clock menu.

## Approach

- Add only the missing `Painter` helpers in `draw.rs` and material icon names in `icons.rs`. Reuse existing GPU commands by rendering arcs as round-cap polylines and clipped/rounded/rotated pixmaps through temporary `tiny_skia` pixmaps.
- Implement `clock_menu.rs` as a self-contained module with state, layout/hit testing, animations, input handling, and drawing for the 700x424 card.
- Wire `ClockSurface` and its backdrop into `mod.rs` following the `SettingsSurface` lifecycle: layer surface setup, configure, redraw with cache and damage, blur, pointer/keyboard/wheel handling, animation ticks, and cleanup.
- Drive open/close/tab state from `DaemonState.ui` (`ui_state`/`bar_ui`) and send clock/notification/media/idle/settings operations through `send_daemon`.
- Feed the existing visualizer process into the clock media tab with its own 2048-sample wave history and redraw the clock surface when frames arrive.
- Remove the QML clock overlay usage after the Rust surface is wired.

## Layout

- Card: 700x424, surface height 446, top margin bar height + 10, centered horizontally.
- Top-right: DND, stay-awake, and settings buttons.
- Tabs: Calendar, System, Media with animated horizontal swipe.
- Calendar: month grid, navigation, notifications grouped/expanded/dismissed.
- System: CPU/Mem/Disk/GPU ring cards with 30-sample history sparklines.
- Media: track text, visualizer, transport, progress seek, artwork, player dots.

## Constraints

- No code comments.
- Preserve existing uncommitted WIP in `model.rs`, `settings_menu.rs`, and `cover.rs`.
- Do not add new GPU shader command kinds.
- Reuse `send_daemon`, `spawn_ipc`, `decode_pixmap_file`, and `cover::resolve_art`.
- Keep reads targeted and compile after each slice.
