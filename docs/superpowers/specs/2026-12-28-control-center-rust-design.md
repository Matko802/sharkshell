# Native Control Center Design

## Intent

Replace the desktop control center QML card with a native Rust card in `sharkshelld`, preserving current behavior and visuals. The lock screen keeps `QsCard.qml` for now, but the Rust card is structured so its state, layout, drawing, and input can later be reused by the native lock screen.

## Scope

- Header actions: settings, edit mode, power.
- Volume, per-application volume, microphone, and brightness controls.
- Four-column tile grid with Wi-Fi, Bluetooth, performance, DND, dark mode, RGB, transparency, wallpaper pause, visualizer, and stay-awake tiles.
- Edit mode: add/remove tiles, change span, reorder by drag, swap occupied slots, persist to `quickSettings.tiles`.
- Network panel: Ethernet toggles, Wi-Fi list, scanning, connect, password prompt, forget, status, and errors.
- Existing dropdown geometry, scrolling, animation, blur, backdrop, and close behavior.
- No visual redesign and no new features.

## Non-Goals

- Native lock screen, toast stack, and other QML surfaces.
- Redesigning network, audio, theme, or settings daemon contracts.
- Replacing `QsCard.qml` on the lock screen.

## Module Structure

- `sharkshelld/src/bar/control_center.rs`: reusable card state, tile model, layout, hit testing, drawing, input, actions, and tests. Takes a daemon snapshot, geometry, and time; knows nothing about Wayland surfaces.
- `sharkshelld/src/bluetooth.rs`: BlueZ adapter watching and enable/disable over `zbus`, publishing a Bluetooth snapshot. Toggling publishes desired state immediately, then reconciles. Missing BlueZ marks the tile unavailable rather than failing.
- `sharkshelld/src/bar/mod.rs`: native control-center surface lifecycle mirroring settings/clock menus, including target output, overlay surface below the bar, fixed maximum size, close animation, backdrop, blur, input region, pointer/wheel/keyboard handling, and animation ticks. Native surfaces close each other when `ui.control.open` changes.
- `sharkshelld/src/bar/model.rs`: parse the Bluetooth snapshot and remaining daemon snapshot fields the card consumes.
- `config/shell.qml`: remove the desktop control-center window and its QML backdrop condition. Keep `QsCard.qml` only for the lock screen.

## State And Actions

Daemon snapshots remain authoritative for audio, brightness, network, Bluetooth, theme, performance, idle, visualizer, and tile settings. Editing, expanded panels, scroll position, drag state, password input, hover, press, and ripples are local to the card and reset when it opens.

Tile persistence uses the existing settings operation. Actions map to existing daemon operations. Sliders keep 30 ms coalescing and maintain the existing slider-drag counter so the volume OSD stays suppressed while dragging. The network panel scans every 15 seconds while open with Wi-Fi enabled, animates while connecting, and clears the password immediately after sending a connect request.

## Tests And Order

Unit tests cover tile sanitizing, placement, add/remove/span/swap/drag rules, labels/icons/checked states, action mapping, password editing, and layout hit testing. Pixel appearance and real Wi-Fi/Bluetooth behavior are manual smoke checks.

Delivery order:

1. Bluetooth service and snapshot.
2. Reusable card model/layout with tests.
3. Surface lifecycle.
4. Drawing and input for controls, tiles, edit mode, and network panel.
5. Remove the desktop QML card.
