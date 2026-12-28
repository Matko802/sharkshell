# Rust Native Shell Design

## Goal

Remove Quickshell and every QML module from `sharkshell` and make `sharkshelld` own the complete desktop shell: daemon state, CLI IPC, Wayland surfaces, rendering, input, lock screen, authentication, desktop icons, pickers, control center, notifications, power menu, wallpaper, and packaging.

## Non-Goals

- No visual redesign. Preserve existing layouts, animations, focus rules, hit targets, settings keys, and persisted data.
- No changes to audio/media/settings behavior already delivered in recent commits.
- No new user-facing features beyond the services required to replace Quickshell-provided APIs.

## Existing Split

Native Rust already owns:

- bar, settings menu, clock menu, volume OSD, tray, and wallpaper layer surfaces;
- daemon state and IPC for audio, media/Mpris, notifications daemon, idle, niri, apps/clipboard, settings store, theme/look, wallpaper state, performance, avatar, brightness, and desktop scanning;
- `sharkshellctl` command aliases and generated niri audio bindings.

QML still owns:

- root coordination in `config/shell.qml`: IPC handlers, bar visibility/fullscreen coupling, overlay backdrop, wake guard, power menu, control center hosting, lock loader, polkit dialog, desktop, wallpaper/liquid background;
- `config/services/Daemon.qml`: socket client, snapshots, optimistic audio/brightness state, fallback polling, notification models;
- `config/components/QsCard.qml` control center and shared QML widgets;
- `Launcher`, `EmojiPicker`, `Clipboard`, `WallpaperPicker`, `AvatarPicker`, `ColorPicker`, `PowerMenuTiles`, `ToastStack`, `Lock`, `LockControls`, `VolumeCard`, `Desktop`, `LiquidBackground`;
- Quickshell-specific services: `WlSessionLock`, `PamContext`, `PolkitAgent`, `Bluetooth`, `ToplevelManager`, icon lookup, clipboard, process execution, and QML shader compilation.

## Target Architecture

### Process Model

`sharkshelld` is the single long-running shell process. It runs daemon state threads and owns the Wayland surface manager. `sharkshell` launches `sharkshelld` and exposes native client commands. `sharkshellctl` keeps its current mapping and calls the native `sharkshell ipc call` path. No child `sharkshell-ui` process, no Qt event loop, and no QML import paths remain.

### Module Boundaries

- `sharkshelld/src/ipc.rs`: parses `target`, `action`, and arguments, maps them to existing daemon `op` messages or direct Rust state operations, returns replies for query actions, and reports errors to stderr with a non-zero exit status.
- `sharkshelld/src/ui_state.rs` plus `sharkshelld/src/shell_state.rs`: single owner of root shell state and overlay arbitration.
- `sharkshelld/src/bar/`: existing Wayland connection, layer-surface lifecycle, `Painter`, icons, and drawing helpers plus new modules for migrated surfaces.
- `sharkshelld/src/bluetooth.rs`: BlueZ state and adapter toggling over `zbus` for the control center tile.
- `sharkshelld/src/polkit.rs`: PolicyKit authentication agent over `zbus` and its dialog state.
- `sharkshelld/src/lock.rs`: session lock protocol, PAM conversation, unlock state, lock wallpaper/media, and lock UI state. Drawing code stays in `bar/lock.rs`.
- Shared Rust helpers replace QML utilities: text input/editing, clipboard write via `wl-copy` with `xclip` fallback, process launch detached, icon lookup, file listing, PPM capture decoding, and animation timing.

### Root State Ownership

Rust owns all fields currently mirrored through `Daemon.qml` and `shell.qml`:

- `bar_enabled`, computed `bar_shown`, fullscreen gating from the active niri toplevel, and overlay-open gating;
- lock state, lock blur toggle, lock surface keep-alive grace period;
- notification DND tied to lock state;
- modal/overlay open state, close-pending animation state, and mutual exclusion between launcher, emoji picker, clipboard, pickers, control center, clock, settings, power menu, and color picker;
- backdrop visibility and click-to-dismiss behavior;
- wake guard visibility and exclusive input forwarding;
- active/focused toplevel and fullscreen values feeding idle and wallpaper pause rules.

When a field moves to Rust, temporary QML consumers read the daemon snapshot and duplicate QML writers are removed so only one component mutates each field.

### Native IPC Contract

`sharkshell ipc call <target> <action> [args...]` must preserve these targets and actions:

- `bar`: `toggle`, `show`, `hide`, `menu` (section, screen, tab)
- `clock`: `toggle`, `open`, `close`
- `control`: `toggle`, `close`
- `settings`: `toggle`, `open`, `close`
- `apps`: `calculator`
- `lock`: `lock`, `toggleBlur`, `setBlur`
- `idle`: `setLock`, `setScreenOff`, `setLockedScreenOff`, `setSuspend`
- `audio`: `up`, `down`, `mute`
- `perf`: `set`, `cycle`, `get`
- `icontheme`: `set`, `cycle`, `rescan`, `state`
- `power`: `toggle`, `close`
- `launcher`: `toggle`, `close`
- `emoji`: `toggle`, `close`, `update`
- `clipboard`: `toggle`, `close`
- `wallpaper`: `toggle`, `close`, `openDesktop`, `openLock`
- `avatar`: `toggle`, `open`, `close`, `clear`
- `colorpicker`: `toggle`, `close`

Existing `sharkshell` client commands remain handled by Rust: `ipc call` maps to the router; `kill` stops the running shell; `list` prints registered targets/actions; `log` and `msg` either map to daemon log/toast operations or are removed only after confirming no caller uses them. The daemon socket JSON protocol used by snapshots stays backward compatible for any external readers.

### Surface Rules

- Reuse the existing Wayland connection and layer-shell code in `bar::mod`; extend its surface registry instead of opening new Wayland connections per subsystem.
- Preserve layer placement, anchor/margin geometry, exclusive-zone ignoring, keyboard focus mode, masks, blur regions, and per-output placement from the QML definitions.
- Rename layer namespaces from `quickshell*` to `sharkshell*` (`sharkshell`, `sharkshell-backdrop`, `sharkshell-modal`, `sharkshell-wake-guard`, `sharkshell-wallpaper`, `sharkshell-polkit`, `sharkshell-colorpicker`, lock surface).
- Surfaces must tolerate output removal, late output information, daemon disconnects, and pointer/key events while hidden without panicking or mutating hidden state.
- Shared drawing behavior lives in `bar/` helpers: cards, buttons, sliders, toggles, icon buttons, text fields with selection/clipboard, wavy lines, list scrolling, hover/press states, and open/close animations.

## Migrated Behavior

### Background, Desktop, Wake Guard, Backdrop

- Wallpaper layer keeps native video/image rendering, crossfade, pause modes, lock/overview/gaming/fullscreen rules.
- Port `config/shaders/liquid.frag` into the Rust GPU shader pipeline and keep cover crossfade, ratio handling, rotation timing, pause/play, and fallback when the shader or cover fails.
- Desktop icons use existing `desktop` snapshots and icon resolution; preserve grid layout, selection, activation, rename, context actions, drag handling, folder ordering, and launching desktop entries/scripts.
- Wake guard is a full-output exclusive-keyboard overlay while `idleWakeGuard && !locked`; press/release/wheel events forward to idle wake/wake-release operations.
- Backdrop covers every output while any dismissible overlay is open; clicking it closes all overlays, pickers, control center, clock, settings, and power menu in the same order as current behavior.

### Launcher, Emoji, Clipboard, Pickers

- Launcher uses existing `launcher` snapshots, query/search/pin/launch operations, icons, keyboard navigation, and web-search/folder/calculator rows.
- Emoji picker loads a packaged `emojis.json` asset (no runtime XHR requirement), supports search/categories/recency, and inserts through clipboard paste flow.
- Clipboard uses existing clipboard entries and thumbnails, text/image tabs, filtering, hover/preview, delete/paste operations.
- Wallpaper picker uses existing `wallpaper.list` scans and thumbnail caches, directory navigation, wallpaper/lock tabs, pan/position editing, and applies settings through existing wallpaper state.
- Avatar picker lists image files under home, shows previews, sets/clears avatar through existing avatar operations.
- Color picker captures each output with `grim` PPM output (or native screencopy if already available), displays magnified cursor sampling, copies hex on click/Enter, closes on Escape, and closes all other overlays when preparing to capture.

### Control Center and Toasts

- Port `QsCard` completely: fixed grid tiles and optional tile visibility/order editing, wifi panel, bluetooth toggle, performance, DND, dark mode, RGB, transparency, pause wallpaper, visualizer, stay awake, volume/mic/stream controls, media card, network details/password prompt/forget/scan/ethernet controls, theme/color actions, and settings/clock/power navigation.
- Preserve settings keys under the settings store; no schema migration required.
- Bluetooth adapter availability and enabled state come from BlueZ over `zbus`; toggling updates state optimistically then reconciles with BlueZ.
- Toast stack renders notification popups on each output with timeout, hover pause, dismiss, body click actions, action buttons, and clipboard copy; it consumes existing notification snapshots and popup lifecycle ops.

### Power Menu, Polkit, Lock

- Shared power tile model draws Lock, Hibernate (hidden when unsupported), Log out, Reboot, Shutdown, Suspend; supports mouse selection/activation and keyboard navigation (`Escape`, arrows/Tab, Enter) in both standalone overlay and lock screen.
- Polkit agent registers over `zbus` on the system bus, tracks authentication requests and identity selection, displays the centered dialog when unlocked, focuses password input, submits/cancels, clears password after submit, and closes when the request ends.
- Lock uses `ext-session-lock-v1` (from `wayland-protocols`, already available transitively; add direct dependency if needed) to create one lock surface per output.
- PAM authentication uses the `login` service through libpam directly or a small PAM binding; runs outside the UI thread, responds to prompts, reports success/failure, and clears/retries on failure.
- Lock screen preserves wallpaper/lock wallpaper selection, position, video playback, liquid cover, blur toggle, clock/date, user avatar, password input, lock controls (network/language/battery/volume/quick settings), volume card, embedded `QsCard`, power tiles, idle hide/show, wake behavior, and 1.5 second unload after unlock.
- Locking sets notification DND; unlocking clears it. Locking force-closes power menu state as current behavior requires.

### Shared Infrastructure Removal

- Replace Quickshell clipboard writes with `wl-copy` (fallback `xclip`), process launching with Rust `Command`, icon lookup with existing Rust icon logic, and file watching with existing desktop/settings watchers.
- Remove QML-side optimistic audio/brightness/network sequencing only after confirming Rust modules preserve them; verify against rapid repeated slider changes and key repeats.
- Remove QML niri fallback polling after confirming the Rust niri event loop publishes focused window, fullscreen, workspaces, and keyboard layouts.

## Packaging and Asset Layout

- Move non-QML runtime assets out of `config/` into top-level `assets/`: Material icon fonts, `watchshark.png`, and `emojis.json`.
- Delete `config/` after all QML, shader, and QML-only asset references are gone.
- Update `sharkshelld.nix`, `packaging.nix`, `flake.nix`, and `sharkshell.nix`: remove `qsConfig`, `qsb`, Quickshell, `sharkshell-ui`, QML/Qt environment variables and import paths, `lowmem` wrapper preload if only used by Quickshell, and the `~/.config/quickshell` symlink. Keep the Rust binary wrapper, fonts, icons, PATH tools, and renderer probe. Keep `qtengine` only if still required for non-shell Qt applications.
- Rename cache paths containing `quickshell` to `sharkshell`; stale caches may be regenerated.
- Update README and descriptions to describe the native Rust shell.

## Verification

- Unit tests cover IPC argument parsing/dispatch, root state transitions and overlay arbitration, hit testing for new surfaces, PAM/Polkit state machines, emoji parsing, color capture parsing, and settings round trips.
- Build and test commands run only after asking permission.
- Final grep outside git/build output finds no `quickshell`, `Quickshell`, `qml`, `qs.`, or QML config references in source, packaging, or active docs.
- Manual niri smoke test covers bar visibility, fullscreen/overlay interaction, every picker, control center tiles and panels, notifications, power menu, lock/unlock/PAM failure, polkit prompt, wallpaper/liquid background, and idle wake guard.
