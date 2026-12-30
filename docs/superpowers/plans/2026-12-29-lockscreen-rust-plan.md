# Native Rust Lock Screen Implementation Plan

> For implementation after approval: execute tasks in order, keep each task's verification green, and do not commit unrelated pre-existing changes in `sharkshelld/src/bar/` or `config/services/Daemon.qml`.

**Goal:** Replace the QML lock screen with a native Rust lock screen in `sharkshelld` using `ext-session-lock-v1`, Linux-PAM, and existing native rendering/control/state code, then remove lock-exclusive QML.

**Architecture:** Extend the existing native `bar` Wayland client with a `bar/lock` module that owns session-lock surfaces, auth, lock layout, and input. Extract shared wallpaper media helpers, reuse `ControlCenter` and `VolumeOsd`, and move lock-state synchronization (idle lock requests, idle.locked sync, blur toggle ownership) into Rust before retiring `Lock.qml`.

**Design spec:** `docs/superpowers/specs/2026-12-29-lockscreen-rust-design.md`

**Tech stack:** Rust (edition 2024), Wayland client with `wayland-client`/`wayland-protocols` (`ext::session_lock`), `smithay-client-toolkit`, `calloop`, `tiny-skia`, existing GPU renderer, `serde_json`, Linux-PAM FFI, Nix packaging.

---

## Task 0: Confirm baseline and protect unrelated work

**Files to inspect only:** `git status --short`, `sharkshelld/src/bar/{mod.rs,control_center.rs,draw.rs,volume_osd.rs}`, `config/services/Daemon.qml`

1. Run `git status --short` and note pre-existing uncommitted edits. Do not revert or overwrite unrelated changes in `bar/control_center.rs`, `bar/draw.rs`, `bar/mod.rs`, `bar/volume_osd.rs`, `config/services/Daemon.qml`, or existing settings.
2. Run a baseline build/test:
   - `cd sharkshelld && CARGO_TARGET_DIR=/tmp/opencode/sharkshell-target cargo test`
   - `cd sharkshelld && CARGO_TARGET_DIR=/tmp/opencode/sharkshell-target cargo check`
3. If local linking needs the Nix library paths, use the same flags as prior builds:
   `NIX_LDFLAGS="-L/nix/store/qldfad58fzh5k560r4fql9x1iqcynzav-pipewire-1.6.11/lib -L/nix/store/2crlnsk5l7xhmig18drssz3n1hfvk3x5-libxkbcommon-1.13.2/lib"` (resolve current store paths if this environment changes).
4. Record baseline test count; stop and report the failing baseline instead of mixing fixes into this work.

## Task 1: Add daemon state fields needed by the native lock UI

**Files:**
- Modify `sharkshelld/src/bar/model.rs`
- Tests in `sharkshelld/src/bar/model.rs`

1. Extend `DaemonState`/`BarUi` with fields for:
   - `wallpaper_state`: `path`, `lock_path`, `pos_x`, `pos_y`, `lock_pos_x`, `lock_pos_y`.
   - `avatar.path`.
   - theme `coverPath` and `coverRatio` in `apply_theme` (ratio > 0, default 1).
   - blur radius in `"blur"` message, clamped `0..=32`.
   - idle fields: `dimmed`, `dim_ratio`, `screen_is_off`, `wake_held`, `wake_guard`, `stay_awake`.
   - UI power fields: `power_open`, `power_close_pending`.
   - lock IPC messages (`type == "ipc"`, `target == "lock"`) into whatever state the bar app uses, or handle them directly in `App` in Task 4. Prefer parsing in `DaemonState` if the lock renderer needs to react in `apply_message`.
2. Ensure `apply_message` returns `true` for changes that affect lock rendering (wallpaper, avatar, theme cover, blur, idle dim/wake, UI power/menu, media, audio/battery already handled elsewhere).
3. Add unit tests covering defaults, partial/update messages, clamping (`blur > 32`, negative ratio), and lock IPC handling.
4. Verify: `cargo test model` and `cargo check`.

## Task 2: Move lock state coordination into the Rust daemon

**Files:**
- Modify `sharkshelld/src/ui_state.rs`
- Modify `sharkshelld/src/idle.rs`
- Modify `sharkshelld/src/main.rs`
- Tests in `sharkshelld/src/ui_state.rs` and `sharkshelld/src/idle.rs`

1. Add a daemon-level helper (for example `ui_state::set_locked(ctx, locked) -> bool`) that updates `UiState.locked` and publishes the existing `ui_state`/`bar_lock` messages.
2. Make idle timeout in `idle.rs` set the daemon's `ui_state` locked state directly when incrementing `lock_request` and setting its local `locked` flag. Do not depend on QML `Daemon.qml` translating `lock_request` into `ui.lock`.
3. Whenever `ui.lock` changes in `main.rs` (from IPC, native auth success, or idle), send the corresponding `idle.locked` message to `routes.idle` so idle screen-off/suspend state stays synchronized. Remove any requirement for QML to send `idle.locked`.
4. Ensure unlock resets idle timers/screen-off/dim behavior through existing `idle.locked` handling and publishes `bar_lock` for the native bar.
5. Add tests for: idle timeout setting locked state; external `ui.lock` synchronization; unlock clearing idle locked state; duplicate messages being idempotent.
6. Verify: `cargo test ui_state idle main` or targeted test names, plus `cargo check`.

## Task 3: Add the Linux-PAM authentication module

**Files:**
- Create `sharkshelld/src/bar/lock/auth.rs` (module added in Task 4)
- Modify `sharkshelld/build.rs` only if pkg-config probing for PAM is needed; otherwise add `#[link(name = "pam")]` declarations in `auth.rs`
- Modify `sharkshelld.nix`: add `pkgs.linux-pam` to `buildInputs` for both dependency/source and application derivations as needed
- Tests in `auth.rs`

1. Implement a small FFI wrapper for `pam_start`, `pam_authenticate`, `pam_acct_mgmt`, `pam_end`, and the conversation callback with `"login"` service. Resolve username from `USER` or `getpwuid(getuid())`.
2. Implement a conversation callback that responds to echo-off secret prompts with the entered password, returns conversation error for unsupported prompts, and never logs secrets. Store password bytes in a zeroizing buffer/type; reject embedded NUL bytes.
3. Run authentication in a worker thread and return `{attempt_generation, success}` through an `mpsc`/calloop channel to the Wayland thread. Ensure only one attempt is active and ignore stale generations.
4. Guarantee `pam_end` and response memory cleanup on every path. Treat PAM initialization/module errors as authentication failure without panicking.
5. Add unit tests for username resolution fallback (where testable), NUL rejection, generation mismatch handling, and conversation result mapping using fake inputs. Keep real PAM authentication for manual verification.
6. Verify: `cargo test lock::auth` and `cargo check` with `linux-pam` available.

## Task 4: Bind ext-session-lock and add per-output lock surfaces

**Files:**
- Create `sharkshelld/src/bar/lock/mod.rs`
- Create `sharkshelld/src/bar/lock/session.rs` (initial state machine)
- Modify `sharkshelld/src/bar/mod.rs`: declare `mod lock`, bind manager, delegate dispatch, initialize lock state in `App`, route lock-related messages/events, add lock tick to timer loop
- Modify `sharkshelld/src/wallpaper.rs` only if needed for message coupling; prefer no wallpaper changes yet

1. Bind `ext_session_lock_manager_v1` at startup with `globals.bind`. Track availability; do not crash if missing. Log a clear error and keep daemon state consistent if a lock request cannot be honored.
2. Add protocol dispatch handlers for `ext_session_lock_manager_v1`, `ext_session_lock_v1`, and `ext_session_lock_surface_v1` following the project's existing `Dispatch2` patterns.
3. Implement state machine in `session.rs`:
   - `Unlocked`, `Requesting`, `Locked`, `Unlocking`.
   - `bar_lock.locked == true` requests `manager.lock()`.
   - On `locked`, create a lock surface for every current `wl_output`; create surfaces for outputs added while locked; drop surfaces for removed outputs.
   - On lock surface `configure(serial, width, height)`, store geometry, configure shm/scale/viewport state, acknowledge serial, and render the first frame.
   - On `finished`, destroy local surfaces/objects and re-request lock after backoff if logically locked.
   - On auth success, call `unlock()` once, destroy lock surfaces/objects, clear lock UI/auth state, and send `ui.lock` locked false to the daemon.
4. Add minimal test rendering (background color + placeholder) into lock surfaces using existing `SlotPool`/`SurfaceBuffers`/`ScaleState` patterns. Handle viewporter/fractional scale, resize, and output hotplug without panics.
5. In `bar` event handling, close transient bar surfaces and suppress new bar volume surfaces while locked; keep bar state updates running so unlock restores correctly.
6. Add pure state tests: lock request/deny/finish transitions, output add/remove during lock, unlock idempotence, stale finish vs relock.
7. Manual verification on niri: `sharkshellctl ipc call lock lock` or keybinding shows opaque lock surface on every output, blocks other surfaces, hotplug output gets covered, unlock path can be tested by temporary IPC/direct unlock or by completing Task 6. Do not remove QML until all tasks pass.
8. Verify: `cargo test lock::session`, `cargo check`.

## Task 5: Extract shared wallpaper media helpers

**Files:**
- Create `sharkshelld/src/wallpaper_media.rs` (or `sharkshelld/src/wallpaper/media.rs`; choose one and keep module wiring in `main.rs`/`wallpaper.rs`)
- Modify `sharkshelld/src/wallpaper.rs` to use shared helpers
- Tests in the new module and existing wallpaper tests

1. Move reusable pieces out of `wallpaper.rs`: media kind detection, async loading result types, static image loading/cache, animated frame sequencing, video frame child/control plumbing, current-frame access, cover geometry/draw (`draw_media`/GPU `push_media_scene` equivalent), and blur helper used by overview.
2. Expose a helper for rendering a media source into a target pixmap at requested output size with cover positioning and optional opacity; keep desktop wallpaper's overview/fade/layer-shell logic in `wallpaper.rs`.
3. Expose a Gaussian blur helper (half-resolution downsample + `image::imageops::fast_blur` or equivalent) reusable by lock background blur; keep radius clamped and handle empty/zero-size images safely.
4. Ensure desktop wallpaper behavior is unchanged and tests cover cover geometry, frame pacing, and blur dimensions.
5. Verify: `cargo test wallpaper`, `cargo check`.

## Task 6: Implement lock auth UI and session interaction

**Files:**
- Create `sharkshelld/src/bar/lock/render.rs`
- Create `sharkshelld/src/bar/lock/input.rs`
- Extend `sharkshelld/src/bar/lock/mod.rs`, `session.rs`
- Wire `auth.rs` from Task 3 into session state

1. Implement logical layout and rendering for:
   - Theme background color and lock content card (340 wide, content radius/color behavior for blur enabled/disabled).
   - Avatar circle (96 px), username, live `HH:MM` clock, password field (260 px, obscured input, focus/error border, failure text), matching spec dimensions.
   - Content show/hide animation: height 400 ms with OutCubic collapse, opacity 250 ms; 10-second inactivity timer resets on pointer motion/key/submit/typing.
   - Top controls height 30 with fade tied to content visibility (controls can be implemented in Task 7 but leave geometry hooks now).
2. Add auth session state in `session.rs`: password editing, in-progress lockout, failure flag clearing on edit, Enter submission only for non-empty text, Escape/overlay handling hooks. Keep shared password/auth state across outputs.
3. Wire keyboard input:
   - Wake guard first (key press/release consumed, calls daemon `idle.wake`/`idle.wakeRelease` and wakes lock content).
   - Printable UTF-8 characters, Backspace, Return/KP_Enter, Escape. Ignore modifier/control/alt/logo text shortcuts. No clipboard paste.
   - Focused output tracking from keyboard/pointer events.
4. Wire auth results: on success unlock as in Task 4; on failure clear password, show failure, clear in-progress, stay locked; ignore stale generations.
5. Add idle dim overlay (`1 - dim_ratio`, 350 ms) and wake-guard pointer/scroll behavior; ensure `idle.wake`/`wakeRelease` messages go to daemon and `idle` state updates drive the overlay.
6. Add pure tests: layout hit rects for field/card, content idle timer transitions, wake guard consumes first press without entering text, password/failure/in-progress state, Escape priority hooks.
7. Manual test: lock/unlock with correct and wrong password, empty submit, typing after failure, long password/UTF-8, screen dim/wake guard, 10-second hide/wake.
8. Verify: `cargo test lock::session lock::input`, `cargo check`.

## Task 7: Render lock backgrounds, blur, and liquid cover

**Files:**
- Create `sharkshelld/src/bar/lock/background.rs` or add to `bar/lock/render.rs`
- Modify `sharkshelld/src/bar/lock/mod.rs` to load/apply background sources from `wallpaper_state`, `theme`, visualizer, media state
- Modify `sharkshelld/src/gpu/` (`scene.rs`, `shader.wgsl`, whichever renderer structs need texture/pass support) for liquid cover
- Tests in lock background module

1. Implement effective lock wallpaper selection: `lock_path` if non-empty else desktop `path`; use `lock_pos_x/y` for cover positioning. Handle missing/decode-failed files by falling back to theme background without panicking.
2. Use shared `wallpaper_media` loader asynchronously with generation IDs for static/GIF/video; render cover frame onto lock output. Pause/resume lock video based on lock state/content and stop unnecessary work when locked output is not visible.
3. Add 25% black scrim when effective wallpaper path is non-empty (not when only liquid background is active, matching existing `lockWallpaper !== ""` condition).
4. Implement background blur:
   - Half-resolution blurred render using shared blur helper with `blur.radius` (0..32).
   - Animate content/blur transitions over 400 ms; cache static blurred source per output/scale/source/radius; skip blur when disabled or content hidden/not shown as current behavior dictates.
   - Keep fallback CPU rendering correct when GPU is unavailable.
5. Implement liquid cover:
   - Activate only when `visualizerFollowMusic && theme.coverPath != "" && lock_path == ""`.
   - Port `liquid.frag` sampling/math into GPU shader path; add `Command`/uniform data for current/previous cover, viewport, ratios, rotation cosines/sines, crossfade, background color, light mode. Extend texture/binding handling as required for two cover images.
   - Match 130s/90s/70s rotation, 1-second cubic crossfade, media-playing gate, and current pause behavior when content is visible.
   - Provide static/layer fallback when GPU/shader unavailable; fall back to lock wallpaper until cover is ready.
6. Add reduction/redraw deadlines for clock/wallpaper animation/liquid crossfade; avoid idle redraws.
7. Add tests for effective path selection, cover geometry, blur dimensions/radius clamp, liquid activation condition, and crossfade easing/timing.
8. Manual test: image/GIF/video wallpapers, positions, blur toggle via IPC, blur radius changes live, theme colors/transparency, music cover liquid fallback, media play/pause, crossfade on track change, CPU/GPU fallback.
9. Verify: `cargo test lock::background gpu`, `cargo check`.

## Task 8: Add top controls and lock quick settings card

**Files:**
- Extend `sharkshelld/src/bar/lock/{render.rs,input.rs,session.rs,mod.rs}`
- Reuse `sharkshelld/src/bar/control_center.rs`, `model.rs`, `icons.rs`, shared `send_daemon`/`spawn_ipc` helpers
- Tests in lock modules plus any small helper extraction in `control_center.rs` (preserve existing bar behavior)

1. Render and hit-test top controls:
   - Height 30, content fade; right-aligned layout label + quick button.
   - Layout label mapping from `state.layout_names/layout_current`; click runs `niri msg action switch-layout next` (only when niri available, matching current behavior).
   - Quick button icons: audio (`state.audio.icon()`), network (`wifi-icon` when online else `wifi-off`), battery when present (`BatteryState::icon` variants); hover colors and pill width behavior; wheel adjusts volume by ±5% (or from 50 if unknown, matching current QML).
2. Reuse `ControlCenter` with a dedicated lock instance:
   - Add a small helper if needed to render/measure a control-center card with a max height of 500 and to composite/crop it into the lock surface at `(output_width - 8 - 356, 30 + 6)` clipped below y=30.
   - Route pointer enter/motion/press/release/axis/wheel through existing `ControlCenter` hit-testing and action mapping (`ControlHit`, sliders, `ActionOutcome`, `map_action`, `PasswordKey`, etc.) with coordinate translation to lock layout.
   - Send resulting daemon ops through the existing daemon socket helper. Keep slider drag notifications through `ui.control.sliderDrags`/`outcome_messages`.
   - On open: toggle consistent with quick button, close power menu request/state, set network expanded and send scan message like lock `openMenu`; reset/open animation through existing control center state methods. On close: close card; clicking outside closes; Escape closes when no higher overlay has priority.
3. Map lock key handling while card's Wi-Fi password prompt is active using existing `password_push`/`password_backspace`/`password_key` and focus rules.
4. Add tests: top button geometry/icon selection/layout label mapping, menu placement clamp, hit translation into control-center coordinates, open/close/backdrop behavior, wheel volume message generation.
5. Manual test: open/close card on each output, toggle quick tiles, audio/network sliders, Wi-Fi list/scan/connect/password prompt, click outside/Escape, power menu mutual exclusion, live audio/network/battery icon updates.
6. Verify: `cargo test lock control_center`, `cargo check`.

## Task 9: Integrate lock volume OSD

**Files:**
- Extend `sharkshelld/src/bar/lock/{render.rs,input.rs,mod.rs}`
- Reuse `sharkshelld/src/bar/volume_osd.rs`, `bar/mod.rs` sound helper; adjust `bar/mod.rs` audio routing while locked
- Tests in lock input/volume routing

1. Give lock session its own `VolumeOsd`. On `AppEvent::Audio` while locked and content visible, call `on_audio` for changes and show OSD; map resulting `VolumeOutcome` messages to daemon ops using `outcome_messages`.
2. Render the volume card using `draw_volume_surface`/card drawing into the lock output at bottom center with 64 px bottom margin; use existing animation state (`visible`, `entering`, exit, transparency rules). Add helper to draw/measure card at a position if current function only renders a standalone surface.
3. Hit-test icon click (toggle mute), slider press/drag/release (volume), and wheel; respect existing drag threshold/slider held logic and play sound via shared helper only when not actively dragging.
4. While locked, suppress bar layer-shell volume surfaces and route audio updates to lock OSD. On unlock hide lock OSD and let normal bar OSD resume. Hide OSD when content hides.
5. Add tests: show on volume/mute change, outcome-to-op mapping, hit offset geometry, drag state transitions, hide deadlines.
6. Manual test: volume keys while locked show/hide card, drag slider, click mute icon, wheel, sound suppression during drag, unlock hides card and bar OSD works normally.
7. Verify: `cargo test lock volume_osd`, `cargo check`.

## Task 10: Implement lock power menu

**Files:**
- Create `sharkshelld/src/bar/lock/power.rs` (or section in `render.rs`/`input.rs`)
- Extend `sharkshelld/src/bar/lock/{mod.rs,session.rs}`
- Reuse daemon `ui_state` `ui.power.*` messages and existing `send_daemon`/command spawn helpers
- Tests in power module

1. Model entries exactly as current lock power menu: Lock, Hibernate, Log out, Reboot, Shutdown, Suspend. Re-read `/proc/meminfo` on open; hide Hibernate unless `SwapTotal >= MemTotal`.
2. Implement command mapping (pure function returning command/spec for testing):
   - Lock: `sharkshell ipc call lock lock` (or equivalent existing IPC command)
   - Hibernate: `systemctl hibernate`
   - Log out: same compositor-aware logout script as `config/utils/Env.qml`
   - Reboot: `systemctl reboot`
   - Shutdown: `systemctl poweroff`
   - Suspend: lock then `systemctl suspend -i`
3. Drive visibility/animation from `state.ui.power_open` and `power_close_pending` while locked and content visible: y 36 open, offscreen below top when hidden, 170 ms OutExpo/OutCubic, fade; keep during close pending.
4. Render tiles/card per spec (112 px tiles, 8 px gap, 16 px padding, extra-large radius, surface colors, icons 34 px, labels 10 px with 2 px letter spacing, active secondary-container colors). Reuse `Fonts`/`IconCache`/`Painter`.
5. Hit-test hover/click; keyboard priority when power menu open: Left/Up/Tab move backward, Right/Down move forward, Enter activates, Escape requests close, other keys wake content. Clicking outside requests close; activating force-closes and spawns the action. Opening power menu closes quick card; it should only appear while locked when daemon power state is active.
6. Use daemon close lifecycle messages (`ui.power.requestClose`, `ui.power.forceClose`, maybe `ui.power.toggle` for open from existing bindings). Ensure QML shell's non-lock power menu remains unaffected when not locked.
7. Add tests: entry filtering from fake meminfo, selection clamping/movement, command mapping, key handling priority, outside click geometry, visibility/animation states.
8. Manual test: open power menu while locked, mouse hover/click outside, keyboard navigation/Tab/Shift+Tab, Escape, activate safe entries; verify Hibernate hidden when swap insufficient; destructively test reboot/shutdown only if acceptable.
9. Verify: `cargo test lock::power`, `cargo check`.

## Task 11: Polish multi-output, scaling, and timer behavior

**Files:**
- Modify `sharkshelld/src/bar/{mod.rs,lock/*}` as needed
- Tests in lock modules

1. Verify/adjust per-output lock UI state for scale/fractional-scale, viewport destination, transform, output hotplug, lock while one output off/offline, and pointer coordinate translation.
2. Ensure redraw scheduling covers all active deadlines without busy-looping: clock second/minute changes, content show/hide, blur radius 400 ms, power 170 ms, menu/control animations, volume OSD 1800 ms/exit, liquid rotation/crossfade when active, animated/video wallpaper frames, wake guard/idle timers, auth worker completion.
3. Ensure shared auth/password state and global power/volume OSD behave coherently across multiple lock surfaces; interactive overlays route to focused output without duplicating input state.
4. Confirm lock state restoration after unlock: close lock surfaces, hide lock OSD, restore bar/dock visibility, bar volume surfaces, focus handling, and wallpaper/desktop pause state.
5. Add unit tests for deadline calculation where pure; run manual multi-output/kill/relock checks on niri.
6. Verify: `cargo test`, `cargo check`, `nix build .#default`.

## Task 12: Remove lock-exclusive QML and update packaging

**Files:**
- Modify `config/shell.qml`
- Delete `config/modules/Lock.qml`
- Delete `config/modules/LockControls.qml`
- Delete `config/modules/VolumeCard.qml`
- Delete `config/components/QsCard.qml`
- Modify `packaging.nix` only if dependency/import cleanup is verified
- Keep `config/modules/PowerMenuTiles.qml`, `config/modules/LiquidBackground.qml`, `config/shaders/liquid.frag`

1. Before deleting, run reference searches proving:
   - `Lock.qml`, `LockControls.qml`, `VolumeCard.qml`, `QsCard.qml` have no remaining consumers.
   - `PowerMenuTiles.qml`, `LiquidBackground.qml`, and `liquid.frag` remain used by `config/shell.qml`.
2. In `config/shell.qml`:
   - Remove the `Lock` loader, `lockLoaded`, lock unload timer, lock loader sync functions/connections, and `lockBlurEnabled` property.
   - Remove the `lock` IPC branches (`toggleBlur`/`setBlur`) because the native bar app now owns that state.
   - Keep `Daemon.notifSetDnd(Daemon.locked)` behavior and other non-lock shell logic.
   - Remove any now-unused imports.
3. Delete the four lock-exclusive QML files.
4. Verify no remaining QML imports `Qt5Compat`; if none, remove `qt5compat` QML import path entries from `packaging.nix` and rebuild. Keep `QtMultimedia` packaging because `WallpaperVideoProbe.qml` still uses it.
5. Verify `sharkshelld.nix` includes `linux-pam` build inputs for both dependency/app builds and `nix build .#default` succeeds.
6. Run the full verification matrix from the design spec:
   - `cargo test`
   - `cargo check`
   - `nix build .#default`
   - manual niri lock/unlock, multi-output, PAM, wallpaper/blur/liquid, quick settings, volume OSD, power menu, idle hide/wake/dim/screen-off, lock blur IPC, and post-unlock restoration checks.
7. Do not delete or rewrite shared QML files or `Daemon.qml` APIs used by the remaining shell in this task.
