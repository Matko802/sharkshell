# Native Control Center Drawing and Input Implementation Plan

> **For agentic workers:** Implement task-by-task in order. Each task ends with passing tests/checks and its own commit.

**Goal:** Finish the native Rust control center in `sharkshelld` after Checkpoints 1-3: native drawing, pointer/keyboard input, actions, animations, slider coalescing and drag counter, network scan/connecting behavior, and removal of the desktop QML card.

**Architecture:** Keep `bar/control_center.rs` as the Wayland-independent card core and renderer. `bar/mod.rs` owns the Wayland surface and translates pointer, wheel, and keyboard events into `ControlCenter` state and daemon messages. `DaemonState` remains authoritative; local card state resets when the card opens. `config/shell.qml` loses only the desktop control-center window and its backdrop condition; `QsCard.qml` remains for the lock screen.

**Tech Stack:** Rust 2024, `tiny-skia` via `bar/draw.rs::Painter`, `bar/icons.rs` material icons/fonts, existing calloop/Wayland layer surface, existing JSON daemon IPC, QML.

**Spec:** `docs/superpowers/specs/2026-12-28-control-center-rust-design.md`

## Starting State

- HEAD `96b0290` already contains Checkpoints 1-3: Bluetooth snapshot, pure control-center model/layout/tests, and the native control-center surface lifecycle.
- The working tree currently has uncommitted changes in `sharkshelld/src/bar/control_center.rs` from the failed session `ses_d3efdfa98ffe4VtT5GKnsNKhFi` (948 insertions). They add animation structs/constants, `ControlCenter` animation fields, `prepare_layout`, slider drag/wave helpers, ripple helpers, `animating`, and `connecting_animating`.
- Keep and finish those changes; do not reset or overwrite them.
- Checkpoint 4 is split below into small drawing, wiring, and input tasks so each ends with a compilable, tested commit.
- `config/modules/Lock.qml` still uses `QsCard.qml` and `Daemon.controlSliderDrags`. Keep both working.

## Global Constraints

- No comments in Rust, QML, or other code.
- Preserve unrelated working-tree changes; check `git status` before every commit.
- No visual redesign and no new daemon operations.
- Keep existing daemon operation names and payload shapes; only add optional audio `seq` values where the current QML sends them.
- Keep lock-screen `QsCard.qml` usage intact.
- Run `cargo test` and `cargo check` after each task; run `git diff --check` before commits.

---

### Task 1: Stabilize and test the animation/layout scaffolding

**Files:**
- Modify: `sharkshelld/src/bar/control_center.rs`

**Interfaces:**
- Keep `ControlCenter`, `prepare_layout`, `animating`, `connecting_animating`, `slider_values`, `begin_slider_drag`, `update_slider_drag`, `end_slider_drag`, `cancel_slider_drag`, `wheel_slider`, `panel_opacity`, `ripple`, `start_ripple`, `color_anim`, and `scalar_anim`.
- Make visibility consistent: draw-only helpers used by later tasks are at least `pub(crate)`; internal helpers remain private. Eliminate private-type-in-public-interface warnings around `Ease`.
- Ensure `reset_for_open` clears every transient field (`hover`, `pressed`, animations, ripples, tile transition snapshots, connecting state, slider drag/held state).

**Steps:**
- [ ] Run `cargo test bar::control_center` and fix compile/visibility/dead-code issues in the uncommitted scaffolding without changing its intended behavior.
- [ ] Make `update_connecting` callable by the renderer and ensure `connecting_step` cycles `0..5` every 250 ms while `net_connecting` is non-empty and resets when it clears.
- [ ] Add unit tests covering:
  - scalar/color animations reach their targets and report active/inactive at duration boundaries;
  - `prepare_layout` animates app-volume, unused-tile, network, and grid heights and clamps scroll to the animated layout;
  - `slider_values` holds after drag, releases when daemon state matches within 0.01 or after 2.5 s, and starts/ends wave phases;
  - `header`-to-`hit_key` and slider keys are stable for ripples and animation maps;
  - `reset_for_open` clears all transient interaction state.
- [ ] Run `cargo test bar::control_center` and `cargo check`.
- [ ] Commit with message `finish control center animation scaffolding`.

---

### Task 2: Add missing card icon mappings

**Files:**
- Modify: `sharkshelld/src/bar/icons.rs`
- Modify or test through: `sharkshelld/src/bar/control_center.rs`

**Interfaces:**
- `material_codepoint(name)` must resolve every icon name returned by control-center helpers and used directly by card drawing.
- Preserve existing aliases and outlined-icon behavior.

**Steps:**
- [ ] List all control-center icon names: header/settings/edit/check/shutdown, slider/mute/expand icons, brightness-low/high, network/Wi-Fi icons, Ethernet/refresh/close/pan-up/trash/lock icons, per-app volume icons, tile icons, and `remove`/`expand_content`/`collapse_content`.
- [ ] Add missing mappings in `material_codepoint` (and `material_icon_outlined` only where the existing font requires it), using glyphs present in the bundled material fonts.
- [ ] Add a test asserting `material_codepoint(name).is_some()` for every name produced by `tile_icon`, `network_icon`, `audio_mic_icon`, `stream_icon`, `brightness_icon`, and the card’s direct icon names.
- [ ] Add a test rendering at least one newly mapped glyph through `Fonts::load()` and confirm the bitmap contains non-zero pixels.
- [ ] Run `cargo test bar::icons` and `cargo check`.
- [ ] Commit with message `add missing control center icon mappings`.

---

### Task 3: Add hit activation, slider targets, and slider coalescing queue

**Files:**
- Modify: `sharkshelld/src/bar/control_center.rs`

**Interfaces:**
- `pub fn slider_target(daemon: &DaemonState, id: ControlSlider) -> f32` returns the current daemon value as `0.0..=1.0` for volume, mic, brightness, and per-stream sliders (`-1`, missing stream, and NaN become `0.0`; brightness is clamped).
- `pub fn activate_hit(&mut self, hit: &ControlHit, daemon: &DaemonState, screen: Option<&str>) -> ActionOutcome` handles every non-slider hit:
  - header settings/edit/power;
  - volume/mic/stream mute and volume expand;
  - tile circle/body toggles and network tile body/circle behavior;
  - tile remove/resize/add and tile persistence messages;
  - network close/refresh/Ethernet/row/forget/password cancel/password connect;
  - `Slider`, `TileDrag`, `PasswordInput` return an empty outcome because the pointer handler owns them.
- `pub fn slider_message_with_seq(id: ControlSlider, value: f32, seq: i64) -> Value` adds `seq` to volume, mic, and stream messages; brightness ignores `seq`; keep `slider_message` behavior unchanged for existing tests.
- `pub struct SliderQueue` with:
  - `pub fn new(next_seq: i64) -> Self`
  - `pub fn queue(&mut self, id: ControlSlider, value: f32, now: Instant) -> Duration` coalescing by slider id and arming a 30 ms deadline;
  - `pub fn next_due(&self) -> Option<Instant>`
  - `pub fn flush_due(&mut self, now: Instant) -> Vec<Value>`
  - `pub fn flush_all(&mut self) -> Vec<Value>`

**Steps:**
- [ ] Add `slider_target` and use `daemon.audio.vol`, `mic_vol`, `brightness`, and matching `audio.streams[].level`.
- [ ] Add `activate_hit`; append `persist_tiles_message` whenever a tile is added, removed, or resized, and include count-changing operations so the caller knows to redraw/persist. Reuse `map_action`, `network_circle_click`, `network_body_click`, `click_network_row`, `forget_network`, and `submit_password`.
- [ ] Add `SliderQueue` using ordered pending entries so multiple stream sliders flush deterministically; coalesce repeated updates for one slider and keep the latest value/sequence; audio messages get monotonically increasing positive sequence numbers, brightness does not.
- [ ] Add tests for:
  - every non-slider `ControlHit` mapping, including edit mode guards, tile toggles, tile persistence, network action gating, and password submit clearing;
  - `slider_target` for volume/mic/brightness/streams and missing/negative values;
  - queue coalescing, 30 ms deadline, independent stream keys, deterministic flush order, and audio sequence payloads.
- [ ] Run `cargo test bar::control_center` and `cargo check`.
- [ ] Commit with message `add control center hit actions and slider queue`.

---

### Task 4: Draw the card shell, header, and volume/mic/brightness controls

**Files:**
- Modify: `sharkshelld/src/bar/control_center.rs`

**Interfaces:**
- Add `pub fn draw_control_center(daemon: &DaemonState, state: &mut ControlCenter, theme: &Theme, fonts: &Fonts, icons: &mut IconCache, screen_height: f32, scale: f32, now: Instant, reuse: Option<Pixmap>) -> (Pixmap, ControlLayout)`.
- The function calls `state.prepare_layout(daemon, screen_height, scale, now)`, resizes/reuses the pixmap to `layout.card_width * scale` by `layout.card_height * scale`, fills it transparent, and returns the painted pixmap with the exact layout used.
- Add a private slider renderer used by all slider rows in later tasks.

**Steps:**
- [ ] Draw the outer card with `surface_container_low` multiplied by `theme.surface_alpha()`, hairline border, and `shape_extra_large`; clip content to the rounded card viewport and translate content by `-layout.scroll`.
- [ ] Draw header buttons at the layout hit rectangles with hover/pressed backgrounds, ripples, and color animations through `state.color_anim`/`state.ripple` using `hit_key`; draw settings/edit/power icons at 19/18/19 px, edit selected state using `primary`/`on_primary`, and edit icon switching between `edit` and `check`.
- [ ] Add the shared slider renderer matching `CSlider.qml`: `even(height / 6)` track, `even(height / 9)` handle width, `even(height / 2)` handle height, `snap(height / 6)` gap, primary fill, secondary-container remaining track with 16 px fade, primary handle, wave polyline when `wavy` and wave amount is active, and animated visual values from `slider_values`.
- [ ] Draw volume, mic, and conditional brightness rows with 36 px circular buttons, error-container mute colors, 40 px right-aligned percentage text, stream expand chevron rotation when streams exist, and `slider_target`/`slider_values` for the sliders.
- [ ] Draw hover/pressed backgrounds and ripples for volume/mic/brightness controls; leave the application-volume card body, tile grid, unused-tile grid, and network panel undrawn until Tasks 5-6 while still using their layout geometry.
- [ ] Add render tests: default card produces a non-empty pixmap with expected `round(card_width * scale)` by `round(card_height * scale)` dimensions; card with app/Brightness unavailable renders without panic; rendering twice with reused pixmap keeps expected dimensions; slider row hit rectangles line up with layout `hit_rect_at`.
- [ ] Run `cargo test bar::control_center` and `cargo check`.
- [ ] Commit with message `draw control center shell and audio controls`.

---

### Task 5: Draw the application-volume card, tile grid, edit controls, and unused tiles

**Files:**
- Modify: `sharkshelld/src/bar/control_center.rs`

**Interfaces:**
- Extend `draw_control_center` to paint the application-volume card, tile grid, drag target, and unused-tile grid between the audio controls and network panel.
- Update tile transition state from `seen_tiles`, `tile_enter`, `tile_snapshots`, and `exiting_tiles` using `now`.

**Steps:**
- [ ] Draw the application-volume card when `layout.app_shown`: `surface_container_highest`, `shape_extra_large`, 10 px inner margins, header text, empty-state text, 42 px stream rows with 34 px mute buttons, 28 px sliders, 11 px names, and percentages; use animated height/opacity from `panel_opacity("app", now)`.
- [ ] Draw the tile grid: empty dashed/subtle slot outlines in edit mode; 1x and 2x tiles with `shape_full` radius, checked `primary`/`on_primary` vs unchecked `surface_container_highest`/`on_surface` (`on_surface_variant` for muted text), enter scale/opacity, previous-snapshot rect interpolation on move/resize, dragging offset and 1.04 scale, drag-target outline, 2x icon circle/label, 1x centered icon, unavailable 0.5 opacity, and edit-mode 22 px remove/resize corner buttons; draw exiting tile snapshots fading/scaling out.
- [ ] Update transition snapshots each draw: record current tile rect/label/icon/state in `tile_snapshots`, insert `tile_enter` for newly visible tiles, push removed tiles into `exiting_tiles`, interpolate from prior snapshot to current rect for `DURATION_FAST_SPATIAL`, prune expired exits/enters, and ignore hidden network tiles when `tile.id == TileId::Wifi && !net_wifi_present && no eth`.
- [ ] Draw the unused-tile grid when `layout.unused_shown` in edit mode with circular tile buttons and 10 px labels, sized/clipped from `layout.unused_y` and `panel_opacity("unused", now)`.
- [ ] Draw hover/pressed backgrounds, ripples, and color animations for tile circle/body/remove/resize, unused tiles, and app stream mute buttons using `hit_key`.
- [ ] Add render tests: expanded app-volume state draws non-empty pixels in the app card region; edit mode draws remove/resize/unused controls; entering and removing a tile updates snapshot/transition fields, makes `animating(now)` true during the 350 ms transition, and returns false after it; dragged tile and drag target render without panic.
- [ ] Run `cargo test bar::control_center` and `cargo check`.
- [ ] Commit with message `draw control center app volume and tiles`.

---

### Task 6: Draw the network panel

**Files:**
- Modify: `sharkshelld/src/bar/control_center.rs`

**Interfaces:**
- Extend `draw_control_center` to paint the network panel and update connecting animation state through `update_connecting`.

**Steps:**
- [ ] Draw the network panel when `layout.net_shown`: `surface_container_highest` card with animated height/opacity from `panel_opacity("net", now)`; header status (`connecting to …` / `scanning`), error text, refresh/close 26 px buttons.
- [ ] Draw Ethernet label and device rows with state text and pill toggle; draw Wi-Fi label, password label/masked input/active border/Cancel/Connect buttons, and scrollable network list clipped to `net_list_rect` with scroll content offset `-layout.net_scroll`.
- [ ] Draw network rows with hover track, signal icon (`wifi_icon(connecting_step * 25)` while connecting to that SSID, otherwise the row's signal icon), active `check` or `wifi-lock` icon, and forget button; draw scanning and no-networks empty text.
- [ ] Update connecting state each draw via `self.update_connecting(&daemon.net_connecting, now)` so `connecting_step` cycles `0..5` every 250 ms while connecting and resets when `net_connecting` clears.
- [ ] Draw hover/pressed backgrounds, ripples, and color animations for network close/refresh/Ethernet toggle/row/forget/password buttons and password input focus using `hit_key`.
- [ ] Add render tests: Ethernet-only panel, Wi-Fi list with active/secure/forgotten rows, password prompt, scanning/error/connecting states, and clipped scrolled network list all render non-empty pixels without panic; connecting step advances at 250 ms boundaries and resets after clearing.
- [ ] Run `cargo test bar::control_center` and `cargo check`.
- [ ] Commit with message `draw control center network panel`.

---

### Task 7: Wire rendering, caching, animation ticks, and network scan timer

**Files:**
- Modify: `sharkshelld/src/bar/mod.rs`

**Interfaces:**
- Import `draw_control_center` and `scan_message` from `control_center`.
- `redraw_control_inner` renders through `draw_control_center` instead of creating an empty pixmap.
- `ControlSurface.card_cache`/`cache_clean` avoid repainting unchanged content during open/close card-offset animation and repaint while content animations are active.

**Steps:**
- [ ] In `redraw_control_inner`, fetch the output’s logical screen height, compute `content_active` from `control.animating(now)` or `control.connecting_animating(&state)`, reuse `card_cache` only for `allow_cache` frames with clean cache and no content animation, and otherwise call `draw_control_center(&self.state, &mut self.control, &self.state.theme, &self.fonts, &mut self.icons, screen_h, scale, now, reuse)`.
- [ ] Store the returned layout in `surface.layout`; set `surface.cache_clean` from the post-draw content animation state; preserve existing card offset, opacity, blur, input region, damage, and close animation behavior.
- [ ] In `tick`, extend the control branch so `control.animating(now)` and `control.connecting_animating(&state)` drive `redraw_control_animation`; schedule immediate frames while spatial/slider/ripple animations run, and schedule connecting-only redraws at the next 250 ms step boundary. Ensure the final clean frame is drawn when animations finish.
- [ ] Implement the 15-second network scan while the surface is open, not closing, and `scan_message(&state)` is `Some`: send `net.scan`, update `control_last_scan`, and include the next scan deadline in the tick delay. Request an immediate scan when the card opens and when the network panel opens, matching the QML timer’s `triggeredOnStart` and `onNetExpandedChanged`.
- [ ] Run `cargo test` and `cargo check`.
- [ ] Commit with message `wire native control center renderer and ticks`.

---

### Task 8: Wire pointer and keyboard input for controls, tiles, edit mode, and network

**Files:**
- Modify: `sharkshelld/src/bar/mod.rs`
- Modify: `sharkshelld/src/bar/control_center.rs` only for small pure helpers/tests needed by input tracking

**Interfaces:**
- Add `ControlCenter.press_pos: Option<(f32, f32)>`; clear it on press/release/cancel/reset.
- Pointer hits come from `layout.hit_at(cx, cy)` in card-local coordinates; `activate_hit` produces messages/power actions and receives the control surface output's screen name so header settings opens on the same output.
- Add `apply_control_outcome(&mut self, outcome: ActionOutcome)` in `App` to send messages, spawn the power menu through `spawn_ipc("power", "toggle")` when `spawn_power`, and request a redraw.
- Keep `ControlSurface.hover` mirrored with `control.hover`; renderer uses `control.hover`/`control.pressed`.

**Steps:**
- [ ] On pointer enter/motion: update pointer and hover when not closing/dragging; start tile drag after `drag_passed_threshold` while pressing `TileDrag` in edit mode, calling `begin_tile_drag(id, press_x, press_y)` with the stored card-local press position and immediately `update_tile_drag(cx, cy, layout.tile_slot_size, layout.tile_step - layout.tile_slot_size)` using the current card-local position, redraw on changes, and update the cursor icon.
- [ ] On press (primary button only): close on outside click; for `TileDrag` record press position/pressed state without ripple; for other hits set `control.pressed`, `control.press_pos`, start a ripple using `hit_rect_at` and `hit_key`, and redraw; leave slider hits for Task 9.
- [ ] On release: finish tile drag first, call `end_tile_drag`, send `persist_tiles_message` if tiles changed, clear pressed/press position, and redraw; otherwise call `activate_hit` only when the release is inside and over the same hit, pass the surface output screen name, apply the outcome, and redraw; clear pressed for mismatched releases.
- [ ] On leave: cancel tile drag, clear hover/pressed/press position and ripples, request redraw, reset cursor.
- [ ] On wheel: ignore scrolling while tile drag is active; keep existing network-list and outer-scroll behavior; recompute hover after scroll changes.
- [ ] Keyboard: keep existing password character/backspace/Enter/Escape handling (Enter sends connect and clears password immediately; Escape clears password first, then closes card when no password prompt is active); ensure any connect message clears `password_for`/`password_input` even if sending is gated.
- [ ] When a network panel transition opens (`net_expanded` becomes true via tile click), request an immediate network scan and redraw.
- [ ] Run `cargo test` and `cargo check`.
- [ ] Commit with message `wire control center pointer and keyboard input`.

---

### Task 9: Wire slider dragging, wheel changes, coalescing, and drag counter

**Files:**
- Modify: `sharkshelld/src/bar/mod.rs`
- Modify: `sharkshelld/src/bar/control_center.rs` for tests/helpers only if needed

**Interfaces:**
- Add `control_sliders: SliderQueue` to `App`, initialized with a monotonic positive sequence derived from current epoch time like the QML `Date.now() * 1000`.
- Slider press calls `begin_slider_drag`, queues the value, and applies `CardAction::SliderDrag { delta: 1 }`; release/cancel queues the final value and applies `SliderDrag { delta: -1 }`.
- Local `self.state.control_slider_drags` is updated optimistically on drag start/end and clamped to `>= 0`; the same payload is sent to the daemon so the lock screen and OSD suppression stay in sync.

**Steps:**
- [ ] Add helper methods on `App` for `control_slider_delta(delta)` (update local counter, apply/send `SliderDrag` outcome via `map_action`) and `flush_control_sliders(now)` (drain due messages, send each to daemon).
- [ ] On slider press: compute fraction with `layout.slider_fraction(id, cx)`, call `begin_slider_drag`, queue the value for that id, increment drag counter, and redraw.
- [ ] On motion while dragging: recompute fraction, call `update_slider_drag`, queue if changed, and redraw; ignore tile drag and click actions during slider drag.
- [ ] On release/leave/cancel/close/Escape: end or cancel slider drag, queue final value, decrement drag counter exactly once, clear pressed/press position, and redraw; keep the 30 ms coalescing timer running so the final value is not lost, and flush all pending slider messages in `finish_close_control_center`.
- [ ] On wheel over a slider hit: use `slider_values`/`slider_target` to derive the current shown value, add `±0.04` per notch (`wheelStep`), clamp to `0..=1`, call `wheel_slider`, queue the value, and redraw; otherwise retain outer/network scroll.
- [ ] In `tick`, flush due `SliderQueue` messages, send them, and include the next queue deadline in the tick delay; ensure drag counter returns to zero on all close/cancel paths, including `finish_close_control_center`.
- [ ] Add/extend unit tests for `SliderQueue` final value on release/cancel, sequence monotonicity, brightness message shape without sequence, and local drag counter clamp behavior where factored into pure helpers.
- [ ] Run `cargo test` and `cargo check`.
- [ ] Commit with message `wire control center sliders and drag counter`.

---

### Task 10: Remove the desktop QML control center

**Files:**
- Modify: `config/shell.qml`
- Keep unchanged: `config/components/QsCard.qml`, `config/modules/Lock.qml`, `config/services/Daemon.qml`

**Interfaces:**
- Remove the `Variants` delegate whose `PanelWindow` (`id: qsWindow`) creates the per-output control-center surface and its `ControlCenterCard` child (`id: controlCard`), including that window's mask and `BackgroundEffect.blurRegion`.
- Remove the `component ControlCenterCard` definition (including its `controlBlur` item).
- Remove `|| Daemon.controlOpen` from `backdropLoader.active` so the QML full-screen backdrop is no longer created for the native control center.
- Keep `Daemon.controlOpen` in `barShown` so the bar remains visible while the native card opens, keep other `Daemon.closeControl()` calls harmless, and keep all lock-screen card state and slider-drag counter plumbing.

**Steps:**
- [ ] Delete the QML control-center window/backdrop pieces listed above without touching clock/settings/launcher/backdrop behavior for other surfaces.
- [ ] Verify `rg -n "ControlCenterCard|Daemon\\.controlOpen" config/shell.qml` shows no control-center window or `backdropLoader` dependency; `Daemon.controlOpen` may remain only in `barShown`.
- [ ] Verify `rg -n "QsCard|controlSliderDrags" config` still finds `config/components/QsCard.qml`, `config/modules/Lock.qml`, and `config/services/Daemon.qml` as needed by the lock screen.
- [ ] Run `cargo test`, `cargo check`, and `cargo build` if dependencies are available; run `git diff --check`.
- [ ] Commit with message `remove desktop control center qml`.

---

## Final Verification

- [ ] `cargo test` passes.
- [ ] `cargo check` passes.
- [ ] `git diff --check` passes.
- [ ] Manual smoke checks:
  - open control center on the requested output; verify placement below bar, close animation, outside click, Escape, lock, and output removal;
  - verify header settings/edit/power actions;
  - verify volume/mic/brightness drag, wheel, hold, wave, app-volume expand, stream mute/volume, and volume OSD suppression while dragging;
  - verify tiles toggle, edit add/remove/span/drag/swap, persistence across reopen, and disabled/unavailable tile opacity;
  - verify network panel open, immediate and 15-second scanning, Ethernet toggle, Wi-Fi connect with/without password, password keyboard/click/Cancel/Connect, forget, list scrolling, errors, and 250 ms connecting icon animation;
  - verify transparent-theme blur shape and visual parity with the old QML card;
  - verify lock-screen `QsCard.qml` still opens, sliders still work, and `controlSliderDrags` still suppresses lock volume OSD noise.
