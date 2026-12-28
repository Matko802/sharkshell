# Rust Native Shell Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Port all remaining Quickshell/QML UI and shell behavior into `sharkshelld` in staged commits, then remove Quickshell, QML config, and Qt/QML packaging.

**Architecture:** Move IPC/root state into Rust first, extend the existing `bar` Wayland surface manager and `Painter` library for new overlay/picker/control/lock surfaces, add small Rust service modules for BlueZ, PolicyKit, PAM, and session lock, then delete QML and packaging glue only after each surface has a native replacement.

**Tech Stack:** Rust 2024, smithay-client-toolkit layer shell, wayland-protocols session lock, tiny-skia, existing GPU shader/scene pipeline, zbus, libpam, serde_json Unix socket IPC, niri Wayland/IPC state.

**Spec:** `docs/superpowers/specs/2026-12-28-rust-native-shell-design.md`

## Global Constraints

- No comments in code.
- Ask the user for permission before running any build or test command.
- Preserve the committed audio/media/settings/volume behavior; do not revert or rewrite existing native work.
- Preserve unrelated working-tree changes; inspect `git status` before each task and commit only task files.
- Each task ends with a focused commit and a testable checkpoint.
- Keep QML modules functional until their native replacement is wired, then remove the corresponding QML file or block in the same task.
- When Rust becomes authoritative for a state field, remove the duplicate QML writer and update temporary QML consumers to read the daemon snapshot.

## Review Focus

- IPC parsing and dispatch must reject unknown targets/actions cleanly and preserve existing target/method names used by `sharkshellctl` and scripts.
- Root overlay state must not deadlock, leave stale `close_pending` flags, or open two exclusive overlays at once.
- New surfaces must handle missing outputs, output removal, hidden pointer/key events, repeated open/close, and daemon state arriving before surface configure.
- Lock and polkit flows must never block the Wayland thread on PAM or D-Bus work, and must never expose the password prompt behind a lock screen.
- Deleting QML/Qt packaging must not remove runtime fonts, icons, emojis, PATH tools, or renderer selection needed by `sharkshelld`.

---

### Task 1: Native IPC router and CLI commands

**Files:**
- Create: `sharkshelld/src/ipc.rs`
- Modify: `sharkshelld/src/main.rs`
- Modify: `sharkshelld/src/ctl.rs` only if argument parsing changes
- Modify: `config/shell.qml` and `config/modules/*.qml` to remove migrated `IpcHandler` blocks after native routing works

**Interfaces:**
- Produces: `IpcRequest`, `IpcReply`, argument parser, target/action table, and `dispatch` used by `handle_command`.
- Produces: native `sharkshell ipc call <target> <action> [args...]`, `list`, and `kill` client paths.
- Consumes: existing daemon ops (`ui.*`, `audio.*`, `perf.*`, `settings.*`, `idle.*`, `launcher.*`, `wallpaper.*`, `avatar.*`, `notifications`, `mpris`, etc.) and direct handlers in `audio`, `perf`, `look`, `idle`, `apps`, `media`, `wallpaper_state`, `avatar`.

**Steps:**
- [ ] Inventory every `IpcHandler` target/action in `config/shell.qml` and `config/modules/*.qml`; map each to an existing op or a new explicit op without changing command names.
- [ ] Add request/reply framing on the daemon socket for query commands (`perf get`, `icontheme state`) while keeping snapshot broadcasts unchanged.
- [ ] Implement `bar`, `clock`, `control`, `settings`, `apps`, `lock`, `idle`, `audio`, `perf`, `icontheme`, `power`, `launcher`, `emoji`, `clipboard`, `wallpaper`, `avatar`, and `colorpicker` handlers with argument validation and numeric parsing parity.
- [ ] Replace Quickshell CLI client routing in `main.rs` with native `ipc call`, `kill`, and `list`; audit `log` and `msg` callers and either implement minimal daemon equivalents or remove them from `CLIENT_COMMANDS`.
- [ ] Add unit tests for parser, target/method validation, argument coercion, and mapping to existing ops.
- [ ] Remove QML `IpcHandler` blocks now that the native client no longer calls Quickshell IPC; keep module logic intact.
- [ ] Request permission, run targeted tests and `cargo check`.
- [ ] Commit only task files.

### Task 2: Root shell coordinator state

**Files:**
- Create: `sharkshelld/src/shell_state.rs`
- Modify: `sharkshelld/src/ui_state.rs`
- Modify: `sharkshelld/src/main.rs`
- Modify: `sharkshelld/src/idle.rs`, `sharkshelld/src/wallpaper.rs`, or `sharkshelld/src/focus.rs` only where fullscreen/focused state is sourced
- Modify: `sharkshelld/src/notifications.rs` only for lock-to-DND coupling
- Modify: `config/shell.qml`, `config/services/Daemon.qml`, and module open-state consumers temporarily for single-writer state

**Interfaces:**
- Produces: `ShellState` with bar visibility, lock blur, lock-loaded deadline, wake-guard visibility, overlay open/close-pending states for launcher/emoji/clipboard/wallpaper/avatar/color, and backdrop visibility.
- Produces: `shell.*`/existing `ui.*` state transitions and published snapshot `shell_state` (plus enriched `ui_state`/`bar_ui`).
- Consumes: niri active/focused/fullscreen state, `UiState`, idle wake guard, notification DND ops, existing overlay ops.

**Steps:**
- [ ] Implement bar visibility formula: `bar_enabled` plus fullscreen gating plus open launcher/control/clock/settings/emoji/clipboard; resolve `bar menu` screen names to Wayland output names with first-output fallback.
- [ ] Move lock blur, lock-loaded 1.5 second unload timer, DND-on-lock, fullscreen-to-idle synchronization, and lock/overlay mutual exclusion into Rust.
- [ ] Add centralized overlay open/close/close-pending transitions and backdrop active computation; enforce current mutual exclusion rules between launcher, emoji, clipboard, color picker, control, clock, settings, and power.
- [ ] Remove duplicate QML writers (`sendBarUi`, fullscreen `setIdleFullscreenActive`, lock DND sync) and update remaining QML readers to daemon snapshots until their surfaces are ported.
- [ ] Add unit tests for bar visibility, overlay arbitration, lock grace timer state, and lock DND transitions.
- [ ] Request permission, run targeted tests and `cargo check`.
- [ ] Commit only task files.

### Task 3: Overlay infrastructure, background, desktop, wake guard

**Files:**
- Create: `sharkshelld/src/bar/overlay.rs`
- Create: `sharkshelld/src/bar/desktop.rs`
- Create: `sharkshelld/src/bar/wake_guard.rs`
- Modify: `sharkshelld/src/bar/mod.rs`
- Modify: `sharkshelld/src/bar/draw.rs` only for missing shared primitives
- Modify: `sharkshelld/src/bar/icons.rs` only for missing glyph names
- Modify: `sharkshelld/src/wallpaper.rs`
- Modify: `sharkshelld/src/gpu/*` and `sharkshelld/build.rs`
- Modify: `sharkshelld/src/main.rs` if desktop snapshot fields need extension
- Modify/remove: `config/modules/Desktop.qml`, `config/modules/LiquidBackground.qml`, `config/shell.qml` wallpaper/wake/backdrop sections

**Interfaces:**
- Produces: shared fullscreen overlay/backdrop surface helper with layer selection, keyboard focus, mask, blur region, output targeting, and damage helpers.
- Produces: native desktop rendering/input on the wallpaper surface; native wake-guard surface forwarding press/release/wheel to wake ops.
- Produces: native liquid background shader path compiled by the Rust GPU build with no QSB step.
- Consumes: `desktop` snapshots, icon resolution, existing wallpaper loader/video/crossfade, `shell_state` wake guard/backdrop/fullscreen flags.

**Steps:**
- [ ] Implement shared overlay/backdrop surface lifecycle and register it in `bar/mod.rs`, keeping it active only for migrated overlays and updating QML backdrop conditions to avoid duplicate dimming layers.
- [ ] Port liquid background shader and crossfade/ratio/pause behavior into the Rust GPU renderer; fall back to static cover/wallpaper on shader failure.
- [ ] Port desktop icon layout, selection, activation, rename, context actions, drag ordering, and folder launching using existing desktop state and icon helpers.
- [ ] Remove desktop and liquid rendering from QML shell/wallpaper components; keep native wallpaper composition above the existing Rust background layer.
- [ ] Implement wake-guard exclusive layer surface and input forwarding; remove QML wake guard loader and connections.
- [ ] Add tests for desktop layout/action mapping and wake-guard state transitions where pure Rust logic allows.
- [ ] Request permission, build, run tests, and smoke-check desktop/wallpaper/wake guard on niri.
- [ ] Commit only task files.

### Task 4: Launcher, emoji, and clipboard surfaces

**Files:**
- Create: `sharkshelld/src/bar/launcher.rs`
- Create: `sharkshelld/src/bar/emoji.rs`
- Create: `sharkshelld/src/bar/clipboard.rs`
- Modify: `sharkshelld/src/bar/mod.rs`
- Modify: `sharkshelld/src/apps.rs`, `sharkshelld/src/media.rs` only to fill missing snapshot/ops or shared clipboard helper
- Move: `config/emojis.json` to `assets/emojis.json` with build/install path updated for this phase
- Remove: `config/modules/Launcher.qml`, `config/modules/EmojiPicker.qml`, `config/modules/Clipboard.qml`, and their shell.qml references

**Interfaces:**
- Produces: native modal surfaces for launcher, emoji picker, and clipboard, wired through `shell_state` open/close and `overlay.rs` backdrop/focus.
- Produces: shared clipboard write helper backed by `wl-copy` with `xclip` fallback.
- Consumes: `launcher` snapshots/actions, clipboard entries/thumbs/paste/delete ops, emoji JSON packaged as an asset, existing icons/thumbnails.

**Steps:**
- [ ] Implement launcher query/result list, pinned/search/action rows, keyboard/pointer navigation, icon rendering, and launch/pin/search ops.
- [ ] Implement emoji data loading/parsing tests, category/search UI, recency persistence if present in QML, and paste through clipboard helper.
- [ ] Implement clipboard text/image tabs, filter, previews, delete, and paste via existing media pipewire/daemon clipboard flow.
- [ ] Wire overlay open/close mutual exclusion through `shell_state`; remove QML timers/connections that previously mutated open state.
- [ ] Remove the three QML modules and shell.qml loaders/connections.
- [ ] Add tests for emoji parsing/search and clipboard filtering.
- [ ] Request permission, build, run tests, and smoke-check each modal and backdrop dismissal.
- [ ] Commit only task files.

### Task 5: Wallpaper, avatar, and color pickers

**Files:**
- Create: `sharkshelld/src/bar/wallpaper_picker.rs`
- Create: `sharkshelld/src/bar/avatar_picker.rs`
- Create: `sharkshelld/src/bar/color_picker.rs`
- Modify: `sharkshelld/src/bar/mod.rs`
- Modify: `sharkshelld/src/media.rs` only for wallpaper list/thumb/delete gaps
- Modify: `sharkshelld/src/avatar.rs` only for avatar ops/state gaps
- Remove: `config/modules/WallpaperPicker.qml`, `config/modules/AvatarPicker.qml`, `config/modules/ColorPicker.qml`, `config/modules/WallpaperVideoProbe.qml`, and their shell.qml references

**Interfaces:**
- Produces: native modal picker surfaces using shared overlay/widget drawing and `shell_state` open/close.
- Produces: PPM capture parser and per-output color picker overlay; clipboard hex write through shared helper.
- Consumes: `wallpaper.*` scan/navigation/list/apply/position ops, avatar set/clear/list ops, `grim` capture outputs, Wayland output names/sizes.

**Steps:**
- [ ] Implement wallpaper picker tabs, directory navigation, breadcrumb/path input, list/grid modes, thumbnail previews, pan drag/position editing, apply/close controls, and waypaper-compatible initial directory handling where current QML provides it.
- [ ] Implement avatar picker directory listing, image previews, selection, filter, set, clear, and close behavior.
- [ ] Implement color picker capture preparation (close other overlays), `grim -t ppm` per output, PPM decoding, magnifier/cursor sampling, click/Enter copy, Escape cancel, and cleanup.
- [ ] Update shell/overlay state to include picker phases and ensure backdrop/blur regions match current behavior.
- [ ] Remove the QML picker modules and shell.qml direct references.
- [ ] Add tests for PPM parsing and picker selection/navigation invariants.
- [ ] Request permission, build, run tests, and smoke-check all three pickers.
- [ ] Commit only task files.

### Task 6: Bluetooth service, control center, and toast stack

**Files:**
- Create: `sharkshelld/src/bluetooth.rs`
- Create: `sharkshelld/src/bar/control_center.rs`
- Create: `sharkshelld/src/bar/toast.rs`
- Modify: `sharkshelld/src/bar/mod.rs`
- Modify: `sharkshelld/src/main.rs` to own Bluetooth service lifecycle/route ops
- Modify: `sharkshelld/src/settings.rs` only if tile visibility/order schema needs matching helpers
- Remove: `config/components/QsCard.qml`, `config/modules/ToastStack.qml`, and control-center/toast sections of `config/shell.qml`

**Interfaces:**
- Produces: BlueZ adapter state/toggle ops via `zbus` and published Bluetooth snapshot.
- Produces: native control center surface matching `QsCard` tile grid, edit mode, panels, sliders, and actions; native notification toast surfaces with timeout/hover/actions/copy.
- Consumes: settings store tile schema, system/audio/media/network/theme/idle/perf/notification snapshots and ops, shell/overlay state for open/close/focus and backdrop.

**Steps:**
- [ ] Implement BlueZ discovery/state/watch and adapter toggle with optimistic state plus reconcile; handle missing BlueZ service cleanly.
- [ ] Port control center tile grid and optional tile ordering/editing, wifi tile/panel, bluetooth tile, performance, DND, dark mode, RGB, transparency, wallpaper pause, visualizer, stay-awake, audio/mic/stream controls, media card, theme/settings/clock/power navigation, and network detail flows.
- [ ] Port notification toast stack with popup lifecycle, timeout, hover pause, dismiss, body click, actions, and clipboard copy.
- [ ] Wire control center open/close/figure focus/backdrop and toast surfaces through `shell_state` and `overlay.rs`; remove QML loaders and connections.
- [ ] Delete `QsCard.qml` and `ToastStack.qml`; remove now-unused QML components once grep confirms no references.
- [ ] Add tests for tile visibility/order logic and toast timeout/action state.
- [ ] Request permission, build, run tests, and smoke-check every control center tile/panel plus notifications.
- [ ] Commit only task files.

### Task 7: Power menu and PolicyKit agent

**Files:**
- Create: `sharkshelld/src/bar/power_menu.rs`
- Create: `sharkshelld/src/bar/polkit_dialog.rs`
- Create: `sharkshelld/src/polkit.rs`
- Modify: `sharkshelld/src/bar/mod.rs`
- Modify: `sharkshelld/src/main.rs` to start polkit agent
- Modify: `sharkshelld/Cargo.toml` only if an additional direct dependency is needed for polkit D-Bus object serving
- Remove: `config/modules/PowerMenuTiles.qml`, power/polkit components in `config/shell.qml`

**Interfaces:**
- Produces: shared power-menu model/hit-testing rendered as standalone overlay and reusable tile strip for lock.
- Produces: `PolicyKitAgent` state machine and dialog surface with identities, prompts, response visibility, error/supplementary text, submit/cancel/focus, request expiration, and lock suppression.
- Consumes: `ui.power.*` state, `shell_state`, systemd/power commands from current tiles, existing icon/theme/widget helpers.

**Steps:**
- [ ] Implement power tile entries including hibernate capability detection, lock/logout/reboot/shutdown/suspend commands, keyboard/pointer navigation, open/close animation state, and calls through Rust lock/IPC paths instead of spawning QML IPC when possible.
- [ ] Implement `zbus` PolicyKit authentication agent registration, request/identity state handling, and authenticated response submission; keep all D-Bus work off the Wayland thread.
- [ ] Implement polkit dialog drawing/input, password focus, Escape cancel, Enter submit, and close on flow end/lock.
- [ ] Wire standalone power overlay and polkit surface through `overlay.rs`/`shell_state`; remove QML power and polkit components/imports.
- [ ] Add tests for power tile ordering/keyboard movement and polkit state transitions.
- [ ] Request permission, build, run tests, and smoke-check power keys/mouse and a polkit-gated action.
- [ ] Commit only task files.

### Task 8: Lock screen, PAM, and session lock

**Files:**
- Create: `sharkshelld/src/lock.rs`
- Create: `sharkshelld/src/bar/lock.rs`
- Modify: `sharkshelld/src/bar/mod.rs`
- Modify: `sharkshelld/src/main.rs`
- Modify: `sharkshelld/Cargo.toml` and `sharkshelld.nix` if `wayland-protocols` session-lock and libpam/linking need direct declarations
- Modify: `sharkshelld/src/idle.rs` only for lock/idle coordination gaps
- Remove: `config/modules/Lock.qml`, `config/modules/LockControls.qml`, `config/modules/VolumeCard.qml`, and lock-loader components in `config/shell.qml`

**Interfaces:**
- Produces: `SessionLock` using `ext-session-lock-v1`, per-output lock surface lifecycle, lock state/unlock/keyboard grab integration.
- Produces: non-blocking PAM authentication worker for the `login` service with prompt/failure/success states.
- Produces: native lock UI drawing/input for background wallpaper/video/liquid, blur, clock/date/user/avatar, password entry, lock controls, volume card, quick settings (`QsCard`), power tiles, idle hide/wake, and failure feedback.
- Consumes: `shell_state` lock state/blur/grace timer, wallpaper/lock wallpaper settings, audio/media/network/theme/idle snapshots, control center drawing and power-menu model.

**Steps:**
- [ ] Add direct session-lock protocol/bindings and implement lock surface acquisition, output mapping, configure handling, keyboard focus, and unlock release.
- [ ] Implement PAM worker and tests around success/failure/cancel/prompt handling without blocking the UI.
- [ ] Port lock rendering, wallpaper/video/liquid background behavior, clock/date/user/avatar, password input focus and masking, failure feedback, and wake/idle hide behavior.
- [ ] Embed lock controls, volume card, quick settings panel, and shared power tiles using migrated Rust components; preserve lock-specific sizing/placement and lockout of normal shell overlays while locked.
- [ ] Wire lock/unlock into notification DND, power force-close, overlay suppression, and 1.5 second unload cleanup; remove QML lock modules and loaders.
- [ ] Add unit tests for PAM/lock state and lock-friendly overlay suppression.
- [ ] Request permission, build, run tests, and smoke-test lock/unlock, wrong password, PAM prompt, lock menu, power menu on lock, and multi-output locking if available.
- [ ] Commit only task files.

### Task 9: Remove QML, Quickshell runtime, and packaging glue

**Files:**
- Delete: remaining `config/` QML, shader, and migrated asset files; move retained assets (`fonts/`, `watchshark.png`, `emojis.json`) into top-level `assets/`
- Modify: `sharkshelld/src/main.rs` to remove `sharkshell-ui` spawning/exec paths, Quickshell process matching, `~/.config/quickshell` config default, and obsolete Quickshell env handling
- Modify: `sharkshelld/src/*.rs` for remaining `quickshell` cache/state path names and stale references
- Modify: `sharkshelld.nix`, `packaging.nix`, `flake.nix`, `sharkshell.nix`
- Modify: `README.md`

**Interfaces:**
- Produces: single-process native shell startup: `sharkshell` launches/owns `sharkshelld` surfaces with no child UI process.
- Produces: packaging without Quickshell, Qt QML wrappers, `qsb`, `qsConfig`, `sharkshell-config`, or `~/.config/quickshell` symlink.
- Consumes: all migrated Rust surfaces/services and retained assets.

**Steps:**
- [ ] Replace `launch_shell`/`serve` child-UI path with direct daemon+surface startup; remove `shell_executable`, `spawn_shell`, `exec_shell`, `spawn_guard` options that only existed for Quickshell, and Quickshell process-name checks.
- [ ] Move retained non-QML assets to `assets/` and update Rust include/embed paths plus `sharkshelld.nix` install/copy rules.
- [ ] Rewrite `packaging.nix` to build only `sharkshelld` outputs and the `sharkshell` wrapper; drop `qsConfig`, `qsb`, Quickshell, `sharkshell-ui`, Qt/QML plugin/import env, `lowmem` preload if unused, and Quickshell cache env.
- [ ] Update `flake.nix` and `sharkshell.nix`: remove Quickshell devShell package, `sharkshell-config` outputs, `~/.config/quickshell` tmpfiles link; retain `matugenConfig`, `sharkColorsBin`, fonts/assets env, and `qtengine` only if still required for non-shell Qt applications.
- [ ] Remove the old `.config/quickshell` default/config references and rename cache directories from `quickshell` to `sharkshell`.
- [ ] Delete the remaining `config/` directory and verify no source/packaging references remain.
- [ ] Update README/descriptions to describe the native Rust shell.
- [ ] Request permission, run full cargo build/tests, `nix build` for package outputs, `git diff --check`, and final smoke test.
- [ ] Commit only task files.
