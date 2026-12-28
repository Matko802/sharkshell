# Native Control Center Implementation Plan

> **For agentic workers:** Implement task-by-task in order. Each checkpoint compiles, passes tests, and gets its own commit.

**Goal:** Replace the desktop QML control center with a native Rust control center in `sharkshelld`, preserving current visuals and behavior.

**Architecture:** Add a BlueZ service and Bluetooth snapshot, extend daemon snapshot parsing, build a reusable pure control-center model/layout in `bar/control_center.rs`, wire a Wayland surface in `bar/mod.rs`, then remove the desktop QML control center.

**Spec:** `docs/superpowers/specs/2026-12-28-control-center-rust-design.md`

## Global Constraints

- No comments in code.
- Preserve unrelated working-tree changes; check `git status` before each commit.
- Keep the lock screen `QsCard.qml` usage intact.
- Preserve existing daemon operations, slider coalescing, slider-drag counter, and view geometry.
- Each checkpoint ends with tests/checks and a focused commit.

---

### Checkpoint 1: Bluetooth service and snapshot

**Files:**
- Create: `sharkshelld/src/bluetooth.rs`
- Modify: `sharkshelld/src/main.rs`
- Modify: `sharkshelld/src/bar/model.rs`

**Steps:**
- [ ] Add a `bluetooth` daemon module that watches the default BlueZ adapter over `zbus`, publishes `{"type":"bluetooth","available","enabled","adapter","address"}` snapshots, and handles `bluetooth.setEnabled` with optimistic state followed by reconciliation.
- [ ] Treat missing BlueZ/adapter as `available: false` without errors or retries spinning.
- [ ] Start the service in `main.rs` and route `bluetooth.*` operations to it.
- [ ] Parse the Bluetooth snapshot into `DaemonState` and add parser tests.
- [ ] Run `cargo test` and `cargo check`, then commit the checkpoint.

### Checkpoint 2: Pure control-center card model and layout

**Files:**
- Create: `sharkshelld/src/bar/control_center.rs`
- Modify: `sharkshelld/src/bar/model.rs`

**Steps:**
- [ ] Extend `DaemonState` to parse the snapshots the card consumes: audio volume/mic/streams, brightness availability/value, full network state, performance mode, dark/transparency/rgb state, wallpaper pause mode, visualizer settings/availability, and `quickSettings.tiles`.
- [ ] Implement tile ids, sanitize/place/add/remove/span/move/swap/drag rules, labels/icons/checked/interactive state, and tile persistence message generation.
- [ ] Implement action mapping for header buttons, sliders, toggles, Ethernet, Wi-Fi scan/connect/forget, and password editing/clearing after connect.
- [ ] Implement card layout geometry and hit-testing for header, sliders, app volume rows, tile grid, unused tile grid, drag targets, and network panel, including geometry/scroll/expansion inputs.
- [ ] Add unit tests for tile rules, tile presentation/actions, password editing, and layout hit-testing.
- [ ] Run `cargo test` and commit the checkpoint.

### Checkpoint 3: Native control-center surface lifecycle

**Files:**
- Modify: `sharkshelld/src/bar/mod.rs`

**Steps:**
- [ ] Add the control-center surface state alongside settings/clock surfaces, targeting the requested output with fixed width, capped height, overlay layer, exclusive keyboard, backdrop, blur shape, and close animation.
- [ ] Synchronize the surface from `bar_ui`/`ui_state` (`control_open`, `control_screen`), close other native surfaces on open, and close on lock, output removal, Escape, outside click, or daemon close.
- [ ] Add configure/redraw/input-region/pointer/wheel/keyboard integration and animation ticks.
- [ ] Run `cargo check` and `cargo test`, then commit the checkpoint.

### Checkpoint 4: Drawing, input, actions, and QML removal

**Files:**
- Modify: `sharkshelld/src/bar/control_center.rs`
- Modify: `sharkshelld/src/bar/mod.rs`
- Modify: `config/shell.qml`
- Modify: `config/services/Daemon.qml` only for temporary writers/readers required by removal
- Keep: `config/components/QsCard.qml` for lock screen

**Steps:**
- [ ] Draw the card, header, sliders, app-volume card, tile grid, edit controls, unused tiles, network panel, password input, connecting/error status, hover/press/ripple states, and animations using `Painter` and existing theme/icon helpers.
- [ ] Wire pointer, wheel, drag, keyboard/password, and touch-like interactions to the pure core, sending 30 ms-coalesced slider values and updating `ui.control.sliderDrags` during drags.
- [ ] Keep the network panel scanning every 15 seconds while open with Wi-Fi enabled, animate connecting state, and clear the password immediately after connect.
- [ ] Remove the desktop control center window and QML backdrop condition from `config/shell.qml`; retain lock-screen card usage.
- [ ] Run `cargo test`, `cargo check`, and a build if available; then commit the checkpoint.
