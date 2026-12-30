# Native Rust Lock Screen Design

Date: 2026-12-29
Status: Approved for planning; implementation not started

## Summary

Rewrite the lock screen from Quickshell QML into the native Rust shell client in `sharkshelld`. The native implementation owns the `ext-session-lock-v1` session lock, renders every locked output with the existing `tiny-skia`/`wgpu`/OpenGL drawing stack, authenticates through Linux-PAM, and reuses the native control center, volume OSD, wallpaper rendering, fonts, icons, theme, and daemon state.

After feature parity is reached, delete the lock-exclusive QML files and the lock loader in `config/shell.qml`. QML remains for the rest of the shell until those surfaces are rewritten separately.

## Goals

- Lock with the Wayland `ext_session_lock_v1` protocol across all outputs, including output hotplug while locked.
- Preserve the current lock-screen behavior and visual layout:
  - lock wallpaper fallback to desktop wallpaper, cover positioning, image/GIF/video playback
  - blurred background when lock content is shown, adjustable blur radius, live theme/transparency changes
  - liquid cover fallback when music-following cover mode is active and no lock-specific wallpaper is set
  - centered avatar, username, clock, password input, focus styling, and failure message
  - 10-second content idle hide, activity wake, wake guard, dim overlay
  - top-right keyboard layout, quick settings button, battery/audio/network indicators
  - lock quick settings card reusing the native `ControlCenter`
  - lock volume OSD reusing the native `VolumeOsd`
  - lock power menu with mouse and keyboard navigation
- Authenticate with PAM service `login` without blocking the Wayland event loop.
- Make lock state authoritative in the Rust daemon without needing QML to translate idle lock requests or idle lock synchronization.
- Remove lock-specific QML after acceptance criteria and manual verification pass.

## Non-Goals

- Replacing the remaining QML shell surfaces (bar, launcher, wallpaper picker, polkit, notification center, settings, etc.).
- Replacing the non-lock QML power menu or QML wallpaper liquid rendering yet.
- Adding new authentication mechanisms such as fingerprint, smartcard, or fido2.
- Redesigning the lock-screen UI. Layout, dimensions, labels, animation timings, and interaction behavior should match the current lock screen unless noted below.

## Current Scope and Shared Files

Lock-exclusive or lock-owned files:

- `config/modules/Lock.qml`: session lock surface, lock context/PAM, wallpaper, blur, clock, password input, idle hide, wake guard, quick menu, volume card, power menu, dim overlay.
- `config/modules/LockControls.qml`: top-right language label and quick settings button.
- `config/modules/VolumeCard.qml`: lock-screen volume card.
- `config/components/QsCard.qml`: quick settings card used by the lock screen.
- The `lockLoader` block and lock state in `config/shell.qml`.

Shared files that must not be removed as part of the lock rewrite:

- `config/modules/PowerMenuTiles.qml` is also used by the non-lock QML power menu in `config/shell.qml`.
- `config/modules/LiquidBackground.qml` and `config/shaders/liquid.frag` are also used by the QML desktop wallpaper in `config/shell.qml`.
- `config/services/Daemon.qml` is still used by the remaining QML shell.

## Target Architecture

### Process and thread ownership

The lock screen lives in the existing native Wayland client thread started by `bar::run` in `sharkshelld/src/bar/mod.rs`. That thread already has:

- a Wayland connection and registry
- `wl_output`, `wl_seat`, keyboard, pointer, `wl_shm`, viewporter, and fractional-scale handling
- live `DaemonState`, audio state, battery state, fonts, icon cache, theme, and animation ticking
- reusable `draw::Painter`, `ControlCenter`, `VolumeOsd`, `IconCache`, and `Fonts`

The lock implementation is split into new modules under `sharkshelld/src/bar/lock/`:

- `mod.rs`: lock state machine, `ext-session-lock` object handling, per-output lock surfaces, input event routing, and surface redraw scheduling.
- `session.rs`: pure logical state for password input, authentication state, content visibility, idle timeout, overlays, and transitions. This is where deterministic unit tests live.
- `render.rs`: full-output scene composition and subview rendering for auth content, top controls, quick card, volume OSD, power menu, dim overlay, and wake guard.
- `input.rs`: logical hit regions and pointer/keyboard/wheel mapping.
- `auth.rs`: Linux-PAM FFI and authentication worker thread.

`bar/mod.rs` keeps only the integration points: binding the session lock manager, delegating protocol events, routing lock-surface pointer/keyboard/configure/close events, sending daemon operations, and ticking the lock renderer.

A separate lock process is not used. Keeping the lock in the existing native client allows direct reuse of the control center and volume OSD and avoids duplicating seat/input/output management. The tradeoff is that the whole daemon process is the lock client, so lock code must avoid panics and fallible assumptions; a dead lock client leaves the session locked by protocol design.

### Wayland session lock

Use the `ext-session-lock-v1` client protocol already generated by `wayland-protocols` with the existing `client` and `staging` features. No protocol crate change is expected. Bind `ext_session_lock_manager_v1` alongside the existing globals.

State machine:

1. Daemon publishes `bar_lock.locked = true` (from IPC, keybinding, or idle timeout).
2. If no lock session exists, call `ext_session_lock_manager_v1.lock()` and enter `Requesting`.
3. Wait for `ext_session_lock_v1.locked`. Do not create lock surfaces before this event.
4. Create an `ext_session_lock_surface_v1` for every `wl_output`, plus a `wl_surface` with shm buffer state and viewport/fractional-scale state following the existing bar surface scale pattern. Rendering can begin after the lock surface `configure` event; acknowledge the configure serial and commit the first buffer.
5. While locked, create surfaces for outputs added at runtime and destroy surfaces for removed outputs.
6. On PAM success, call `unlock()` once, destroy lock surfaces and the lock object, clear lock UI state, and send `ui.lock` with `locked: false` to the daemon.
7. Handle `finished`: destroy local lock surfaces/lock object. If the daemon still considers the session logically locked, request a new lock after a short backoff instead of leaving the screen unprotected. Never report authentication success because of `finished`.

Surface details:

- Lock surfaces use logical output size from configure and render at the output's effective scale using the same viewporter/fractional-scale conventions as the bar. Pointer coordinates remain surface-local logical coordinates.
- The lock surface is opaque. Compositor background blur is not needed because the lock screen draws and blurs its own background.
- If `ext_session_lock_manager_v1` is unavailable or `lock()` fails, keep the daemon lock state consistent with reality: report/log the failure rather than claiming the screen is locked while the desktop remains visible.
- While locked, close transient bar surfaces (menus, toasts, volume layers) and suppress new bar volume layer surfaces. Lock overlays are drawn inside the lock surface; they cannot be separate layer-shell surfaces because session-lock surfaces sit above them.

### Lock state and daemon integration

The daemon must own lock state without requiring QML:

- `ui_state.rs` remains the authority for `locked`, publishing `ui_state` and `bar_lock`.
- Idle timeout in `idle.rs` must transition `ui_state.locked` directly (not only its local `Idle.locked` field). A new lock request increments `lock_request` as today.
- Every `ui.lock` state transition must synchronize `idle.locked` to the idle thread. QML currently performs this synchronization in `Daemon.qml`; the Rust daemon must do it itself.
- PAM success publishes `{"op":"ui.lock","locked":false}` from the lock client. That clears daemon lock state and resets idle timers.
- `bar` listens to `bar_lock` and drives the lock session. If daemon lock state becomes false unexpectedly, reconcile by unlocking/destroying lock surfaces and resetting lock UI rather than leaving a stale session lock.
- Keep existing IPC operations `lock.lock`, `lock.toggleBlur`, and `lock.setBlur`. The blur-enabled flag is not in daemon state today; it is held by the QML shell root. Move ownership to the native bar app and handle the daemon `ipc` broadcast for `target == "lock"` (`toggleBlur`/`setBlur`) there. Default remains enabled.

Additions to `DaemonState` / `bar/model.rs` parsing needed by the native lock:

- `wallpaper_state`: `path`, `lock_path`, `pos_x`, `pos_y`, `lock_pos_x`, `lock_pos_y`.
- `avatar`: `path`.
- `theme`: `coverPath`, `coverRatio` in addition to existing theme fields.
- `blur`: `radius`, clamped to `0..=32`.
- `idle`: `dimmed`, `dim_ratio`, `screen_is_off`, `wake_held`, `wake_guard`, `stay_awake`.
- `ui_state`: `locked`, `power_open`, `power_close_pending` (and existing UI fields).
- `ipc` broadcasts for lock blur control.
- Existing `audio`, `battery`, `visualizer.follow_music`, `media` current/isPlaying, and niri keyboard layouts are already available.

### Visual composition

Render each lock output in logical lock-screen coordinates into an output-sized pixmap, then upload it through the existing shm/buffer path. Scene layers, back to front:

1. **Background color**: effective lock background theme (`Theme.lockBg` equivalent: surface/background tinted by theme surface alpha, black when not transparent).
2. **Wallpaper layer**:
   - Effective path is `lock_path` when non-empty, otherwise desktop `path`.
   - Cover fit with lock position (`lock_pos_x`, `lock_pos_y`), matching current `LockWallpaper`.
   - Static images, animated images (frame delays), and video loops (muted) share decoding with `wallpaper.rs`.
   - If blur is enabled and lock content is visible, apply half-resolution Gaussian blur using `blur.radius` with a 400 ms radius/content transition. Cache the blurred static frame per output/scale/source/radius; pause or throttle updates for animated/video only as required by frames.
   - When blur is disabled, no background blur is applied.
3. **Liquid cover fallback**:
   - Active when music-following cover mode is enabled (`visualizerFollowMusic`), `coverPath` is non-empty, and lock-specific `lock_path` is empty.
   - Until the liquid cover is ready, fall back to the normal lock wallpaper.
   - Port `config/shaders/liquid.frag` behavior into the existing GPU renderer: layered rotated cover sampling, cover ratio, background color, light/dark mode, and 1-second crossfade between previous/current cover paths. Rotation periods and easing match the QML shader (`130s`, `90s`, `70s`; cubic crossfade ease).
   - Match current pause semantics: the liquid animation runs only while lock content is hidden and media is playing. While lock content is visible it renders its current frame; if media is paused it remains static.
   - Extend the GPU renderer with a full-screen liquid-cover command (dedicated pass or equivalent texture handling). Provide a software fallback that preserves the layered look or a static cover fallback when GPU rendering is unavailable, without failing the lock surface.
4. **Scrim**: 25% black overlay when an effective wallpaper path is non-empty.
5. **Dim overlay**: black at opacity `1 - dim_ratio` when `idle.dimmed`, animated over 350 ms.
6. **Center auth content**:
   - Outer card: width 340, centered, height content + 48, radius extra-large. When blur is disabled, fill with surface-container color at theme surface alpha; when blur is enabled, transparent.
   - Inner stacked content: avatar block (if avatar path set), clock, password block.
   - Avatar: 96x96 circle, surface-container-highest background, 2 px outline-variant border, cover-cropped image.
   - Username: `USER` (or passwd username fallback), 14 px, centered, on-surface-variant.
   - Clock: `HH:MM`, 72 pt, on-surface, updates on minute/second boundary as today (timer runs while locked).
   - Password field: 260 px wide, height text + 20 px, 10 px padding, surface-container-highest, radius small, 1 px outline; 2 px primary border when focused; error border on failure. Password characters are obscured. Text updates clear the failure message. The field is disabled while authentication is in progress. Enter submits when text is non-empty. Escape is handled by overlay logic first.
   - Failure text: `This Password is Incorrect`, 12 px, error color, centered below the field.
   - Content and top controls hide after 10 seconds without activity: height collapses over 400 ms, opacity fades over 250 ms. Activity wakes the content and restarts the timer.
7. **Top controls** (30 px tall, top edge):
   - Fade with content visibility (250 ms).
   - Right-aligned row with 8 px spacing: current keyboard layout label (12 px), quick settings pill button.
   - Layout label derives from niri keyboard layouts (exact existing mapping: names starting with `slovak` -> `sk`, `english` -> `us`, otherwise first word lowercased, fallback `?`). Clicking runs the existing layout switch (`niri msg action switch-layout next`).
   - Quick button: 4 px vertical inset, horizontal padding 14, pill radius. Shows 18 px audio icon, network/wifi-off icon, and battery icon when laptop battery is present (percent rounded, 10% buckets, charging/full variants). Hover (when menu closed) uses foreground fill with background-colored icons. Wheel adjusts volume by 5%. Click toggles lock quick card.
8. **Lock quick settings card**:
   - Reuse the native `ControlCenter` state and rendering/input logic (`control_center.rs`) rather than porting `QsCard.qml` twice.
   - Anchored below the 30 px top strip, right margin 8 px, top offset 6 px, width 356 px, height `min(content_height + 32, 500)`, clipped to the area below the top strip.
   - Opening the card closes the power menu, sets network section expanded, and triggers a network scan matching current lock behavior.
   - All card hit testing, sliders, password prompts for Wi-Fi, scroll/wheel behavior, and daemon actions reuse existing `ControlCenter` hit/action plumbing, offset into lock coordinates. Card opening/closing and layout animations use existing control-center animation behavior.
   - Clicking outside the card closes it; Escape closes it when no higher overlay is active.
9. **Volume OSD**:
   - Reuse `VolumeOsd`, `draw_volume_surface` card rendering, hit logic, animations, and sound helper with a lock-owned `VolumeOsd` instance.
   - Show when locked audio volume or mute state changes while content is visible; 380x56 card, 64 px above bottom, hide after 1800 ms, existing exit animation.
   - Clicking the icon toggles mute; slider pointer drag adjusts volume; adjusts respect slider-drag tracking; play volume sound only on non-drag changes as today.
   - Hide the OSD when content is hidden or unlocked. Suppress separate native bar volume surfaces while locked.
10. **Power menu**:
    - Driven by `ui_state.power_open` / `power_close_pending` while locked and content visible.
    - Card centered horizontally, 36 px from top when open; tile row 112 px tiles with 8 px spacing and 16 px card padding, radius extra-large, surface-container-low at surface alpha, active border. Slide/fade open/hide over 170 ms with OutExpo/OutCubic, keeping pending state during close.
    - Entries: Lock, Hibernate, Log out, Reboot, Shutdown, Suspend. Hibernate is shown only when `/proc/meminfo` `SwapTotal >= MemTotal`; re-read when opened. Commands match current behavior: lock IPC, `systemctl hibernate`, compositor-aware logout script, `systemctl reboot`, `systemctl poweroff`, and lock-then-suspend.
    - Selected/hovered tile uses secondary-container colors. Hover selects tile; keyboard Left/Up/Tab move backward, Right/Down move forward, Enter activates, Escape requests close. Any unhandled key wakes content. Clicking a tile activates it and force-closes the power menu; clicking outside requests close.
    - Use the existing daemon `ui.power.*` lifecycle so open/close state and close timeout stay shared.

### Input model

- Keyboard input goes to the focused lock surface. If `idleWakeGuard` is active (screen off or wake held), the first key press/release is consumed to call idle wake/wake release and wake lock content; it must not enter text. Pointer presses and wheel in wake guard behave the same way.
- Pointer motion over a lock surface wakes content and resets the idle timer. Clicks are routed in priority order: power menu, quick settings card/backdrop, top controls, auth content, background.
- Keyboard routing while locked: wake guard first; then power menu navigation if open; then quick settings/Wi-Fi password input if the card has an active password prompt; then lock auth field editing and overlay Escape handling.
- Lock password input accepts printable UTF-8 key events from xkb, Backspace, Return/KP_Enter, and Escape. Modifier shortcuts are not forwarded into the password text. Clipboard paste is intentionally not supported on the lock screen.
- Pointer cursor switches between default/pointer/blank to match content visibility and hover targets. Cursor icon updates go through the existing themed pointer.

### Authentication

`bar/lock/auth.rs` wraps Linux-PAM through FFI (`libpam`) in a worker thread so PAM prompts cannot block Wayland dispatch or animations.

- Service: `"login"`.
- Username: environment `USER` when non-empty, otherwise `getpwuid(getuid())`. Keep display username and PAM username consistent.
- Conversation: respond with the entered password for secret/echo-off prompts. Return conversation error for unsupported prompt types; never log prompt text or the password. Password bytes must be NUL-free and zeroized/freed after use.
- Call `pam_start`, `pam_authenticate`, and `pam_acct_mgmt` as appropriate for login, then `pam_end` on every path. Map success to unlock; any failure/cancel/error clears the input, sets failure state, clears in-progress state, and keeps the lock active.
- Only one authentication attempt may be in flight. Input is disabled while in progress. Use a monotonically increasing attempt generation so a stale worker result cannot unlock a newer lock session or overwrite newer state.
- Results return over the existing event channel to the Wayland thread; only there may `session_lock.unlock()` be called.
- Empty password submission is ignored, matching current behavior.
- Add `pkgs.linux-pam` to the `sharkshelld` Nix build inputs (and dependency build inputs as needed for linking). No new Cargo crate is required for this simple FFI surface.

### Wallpaper/media sharing

The current `wallpaper.rs` contains reusable media loading and cover rendering (`LoadedMedia`, `Media`, static/animated/video frame handling, GPU/CPU cover draw, blur helper). Extract the media decoding/rendering helpers into a shared Rust module used by both the desktop wallpaper and lock background. Keep wallpaper-specific layer-shell, overview, caching, and pause logic in `wallpaper.rs`.

The lock renderer should:

- Load media asynchronously through the shared loader using generation IDs so stale loads are ignored.
- Render the current media frame into the lock output, with cover math matching `LockWallpaper` (`scale = max(target_w/src_w, target_h/src_h)`, content offset by clamped position).
- Reuse GPU `render`/scene commands when available and `tiny-skia`/`image` fallback paths otherwise.
- Pause desktop wallpaper video while locked as the current wallpaper app already does; the lock background owns its own playback/pause state.
- Decode failure falls back to the next available background source and finally the theme background color.

### Timing and redraw

Use the existing event-loop timer pattern: calculate the next deadline from active animations, clock minute/second boundary, media frames, auth state, idle hide timer, volume OSD hide/exit, power close, menu transitions, and wake guard expiry. Redraw only when state or animation changes. Cache static wallpaper and blurred backgrounds per output/scale/path/radius; avoid per-frame CPU blur on static backgrounds. Multiple outputs may share decoded source frames, with per-output cover/blur output caches.

## Removed QML and Packaging Changes

After native parity is manually verified on niri:

- Remove `Lock.qml`, the `lockLoader` block and lock synchronization code from `config/shell.qml`, and lock-specific `lockBlurEnabled` / lock IPC handling from `shell.qml`. Keep `Daemon.notifSetDnd(Daemon.locked)` behavior while the QML shell remains.
- Delete `config/modules/Lock.qml`, `config/modules/LockControls.qml`, `config/modules/VolumeCard.qml`, and `config/components/QsCard.qml` after confirming no remaining references.
- Keep `config/modules/PowerMenuTiles.qml`, `config/modules/LiquidBackground.qml`, and `config/shaders/liquid.frag` because the remaining QML shell still uses them. Do not delete them just because the native lock has equivalent code.
- Keep `QtMultimedia` packaging because `WallpaperVideoProbe.qml` still imports it. Remove `qt5compat` QML import paths only after confirming no remaining QML imports `Qt5Compat`.
- Add `linux-pam` to `sharkshelld.nix` build inputs. `wayland-protocols` already has the needed staging feature, so `Cargo.toml`/`Cargo.lock` need not change for the protocol.
- Keep shared `Daemon.qml` and its existing public functions/properties needed by other QML surfaces; do not perform a broad QML cleanup in this change.

## Security and Failure Rules

- Never call `unlock()` except after a successful PAM result for the current lock session.
- Never mark the daemon unlocked before the compositor unlock path; never mark it locked if the Wayland lock request failed.
- Lock auth secrets are not logged, persisted, passed through shell argv, or exposed in process titles.
- Do not allow clipboard paste into the lock password field.
- Do not allow popups, notifications, or layer surfaces above the session lock; all lock UI must be drawn and hit-tested inside the lock surface.
- Failure to load wallpaper/liquid/blur degrades the background only; failure to authenticate keeps the lock active.
- `finished` and output hotplug must be handled without panics; keep retrying/recreating as required while logically locked.

## Verification

- `cargo test` and `cargo check` from `sharkshelld` using the standard local target/ld flags.
- `nix build .#default`.
- Manual niri checks (multi-output if available):
  - lock via IPC, keybinding/power menu, and idle timeout; all outputs locked, hotplug while locked, fractional scale/transform, multi-monitor layout.
  - wrong password, empty submission, correct PAM password, repeated failure, failed PAM conversation; input does not block rendering/animations.
  - theme/blur/transparency/corner live updates; lock wallpaper vs desktop fallback; position changes; static/GIF/video playback; blur on/off and radius animation; liquid cover fallback and crossfade with media playing/paused.
  - 10-second hide/wake, dim overlay, wake guard first-input consumption, screen-off/wake path.
  - keyboard layout switching, quick settings open/close/backdrop/network scan/Wi-Fi password prompt, volume OSD show/hide/drag/mute/sound, power menu keyboard/mouse and hibernate visibility.
  - lock survives daemon idle/screen-off transitions and unlock restores bar/desktop without stale overlay or extra volume surfaces.
- QML cleanup check: `grep -R` shows no lock-only QML imports/references remain; lock-exclusive files deleted; shared QML files still compile/run with remaining shell.
