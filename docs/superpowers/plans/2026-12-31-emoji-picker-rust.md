# Native Rust Emoji Picker Implementation Plan

> Execute tasks in order. Ask for explicit permission before running any build, test, or Nix command. Preserve unrelated working-tree changes, especially existing edits in `sharkshelld/src/bar/mod.rs` and `sharkshelld/src/bar/launcher/render.rs`.

**Goal:** Replace the QML emoji picker with a native Rust picker owned by `sharkshelld`, preserving the old picker's geometry, search behavior, keyboard/mouse interaction, copy-and-paste selection, data reload/update action, and IPC surface while removing `EmojiPicker.qml`.

**Architecture:** Add a daemon data/search module and daemon-owned overlay lifecycle (`ui_state` + IPC), then a native `bar/emoji` runtime that renders and handles input on a fullscreen layer-shell overlay. Load emoji metadata from `config/emojis.json`, render color emoji glyphs from a system/Nix Noto Color Emoji font, and keep clipboard QML as a temporary consumer using daemon state for mutual exclusion.

**Reference behavior:** `config/modules/EmojiPicker.qml`, `config/shell.qml`, `config/services/Daemon.qml`.

**Tech stack:** Rust 2024, existing `bar` layer-shell/SHM/Painter code, `tiny-skia`, `serde_json`, `image`, existing `wl-copy`/`wtype` helpers, `ttf-parser`, `rustybuzz`, Nix packaging.

---

## Global constraints

- Do not run builds or tests until the user grants permission.
- Add no code comments.
- Preserve existing public IPC names: `emoji toggle`, `emoji close`, `emoji update`, and the `emojipicker` symlink.
- Keep `config/emojis.json` and all existing non-emoji QML modules functional.
- Remove QML picker references only after the native picker is wired and testable.

---

## Task 0: Confirm baseline and protect unrelated work

**Files to inspect only:** `git status --short`, `sharkshelld/src/bar/mod.rs`, `sharkshelld/src/bar/launcher/render.rs`, `sharkshelld/src/idle.rs`, `sharkshelld/src/keyboard_backlight.rs`.

1. Run `git status --short` and note all pre-existing modified files. Do not revert or overwrite them.
2. Confirm `config/modules/EmojiPicker.qml`, `config/emojis.json`, `sharkshelld/src/ui_state.rs`, `sharkshelld/src/ipc.rs`, and `sharkshelld/src/bar/mod.rs` are the current behavior sources.
3. Record the baseline test count when test permission is granted. Do not mix unrelated fixes into this work.

---

## Task 1: Add emoji data, parsing, search, and update storage

**Files:**
- Create `sharkshelld/src/emoji.rs`
- Modify `sharkshelld/src/main.rs` to declare `mod emoji;`
- Tests in `sharkshelld/src/emoji.rs`

Implement this public interface:

```rust
#[derive(Clone, Debug, PartialEq)]
pub struct EmojiEntry {
    pub emoji: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub tags: Vec<String>,
    pub search: String,
}

pub fn parse_rows_json(text: &str) -> Result<Vec<EmojiEntry>, String>;
pub fn parse_gemoji_json(text: &str) -> Result<Vec<EmojiEntry>, String>;
pub fn slim_json(entries: &[EmojiEntry]) -> String;
pub fn search_indices(entries: &[EmojiEntry], query: &str, limit: usize) -> Vec<usize>;
pub fn load_entries() -> Result<Vec<EmojiEntry>, String>;
pub fn load_entries_from(bundled: Option<&Path>, override_path: &Path) -> Result<Vec<EmojiEntry>, String>;
pub fn install_gemoji_text(text: &str) -> Result<usize, String>;
pub fn update() -> Result<usize, String>;
```

1. Parse the bundled format: a JSON array of rows shaped `[emoji, description, aliases, tags]`. Build `search` exactly as the old picker did: `name + " " + aliases.join(" ") + " " + tags.join(" ")`, lowercased with Unicode lowercase.
2. Parse the gemoji update format: a JSON array of objects with `emoji`, `description`, `aliases`, and `tags` fields. Default missing fields to empty strings/lists. Reject non-array input and invalid rows with an error instead of panicking.
3. Implement `search_indices` with exact old matching semantics:
   - Query is trimmed and Unicode-lowercased.
   - Empty query returns indices in source order up to `limit`.
   - A match succeeds when the search text contains the query, OR the first character of each non-empty ASCII-space-separated word forms an initials string containing the query, OR the query is a subsequence of the search text.
   - Stop at `limit`; callers use `200`.
4. Resolve data paths:
   - Explicit override for tests and debugging: `SHARKSHELL_EMOJI_DATA` if set and non-empty.
   - Bundled path: `${QS_CONFIG_PATH}/emojis.json` when `QS_CONFIG_PATH` is set; otherwise fallback to `config/emojis.json` if it exists relative to the current directory.
   - Writable update path: `${XDG_DATA_HOME:-$HOME/.local/share}/sharkshell/emojis.json`.
5. `load_entries_from` must prefer the override path when it exists, otherwise load the bundled path. Empty/missing data returns an error; callers render an empty picker rather than crashing.
6. `update()` runs without shell interpolation:
   - `curl --fail --location --silent --show-error --max-time 30 https://raw.githubusercontent.com/github/gemoji/master/db/emoji.json`
   - Validate and convert the response with `parse_gemoji_json`.
   - Write `slim_json` to a unique temporary file in the override directory, then atomically rename it over the override path.
   - Return the number of entries; do not overwrite existing data on fetch/parse/write failure.
7. Add tests for:
   - Parsing rows and gemoji objects, missing fields, malformed JSON, and non-array input.
   - Search parity: substring, initials, subsequence, case-insensitivity, whitespace trimming, empty query, and limit 200.
   - Override precedence over bundled data using temporary directories.
   - `install_gemoji_text` validating before replacing and leaving old data intact on failure.
   - `slim_json` round-tripping through `parse_rows_json`.

**Verify after permission:** `cargo test --manifest-path sharkshelld/Cargo.toml emoji`.

---

## Task 2: Add daemon-owned emoji overlay state and IPC

**Files:**
- Modify `sharkshelld/src/ui_state.rs`
- Modify `sharkshelld/src/ipc.rs`
- Modify `sharkshelld/src/bar/model.rs`
- Modify `sharkshelld/src/main.rs` for the `emoji.update` command path
- Tests in `sharkshelld/src/ui_state.rs`, `sharkshelld/src/ipc.rs`, `sharkshelld/src/bar/model.rs`

1. Extend daemon UI state with:
   - `emoji_open: bool`
   - `emoji_close_pending: bool`
   - `emoji_seq: u64`
2. Add operations to `ui_state::handle`:
   - `ui.emoji.open`: increments sequence, sets open true, clears pending.
   - `ui.emoji.toggle`: if open, start close-pending with a 240 ms timer; if closed or close-pending, open fresh and clear pending.
   - `ui.emoji.close`: request close with 240 ms pending timer; repeated calls are idempotent.
   - `ui.emoji.forceClose`: cancel pending, clear open immediately, increment sequence.
   - The 240 ms timer clears `emoji_close_pending` only when the sequence still matches.
3. Include `emoji_open` and `emoji_close_pending` in both `ui_state` and `bar_ui` snapshots, matching the existing launcher fields. Include emoji in `notif_panels_open`.
4. Preserve mutual exclusion in daemon state:
   - Opening emoji requests close of the native launcher (animated close pending), and opening/toggling-open launcher requests close of emoji.
   - Do not create a timer loop or overwrite a newer open sequence.
5. Change `ipc.rs`:
   - `emoji toggle` maps to `{"op":"ui.emoji.toggle"}`.
   - `emoji close` maps to `{"op":"ui.emoji.forceClose"}` to match old `forceClose()` behavior.
   - `emoji update` maps to `{"op":"emoji.update"}`.
   - Remove the bridge mapping for target `emoji`; keep target/action names unchanged.
6. In `main.rs::handle_command`, handle `emoji.update` by spawning a work thread that calls `emoji::update()`, then publishes `{"type":"emoji_data","ok":bool,"revision":u64,"error":string}`. Use a monotonic revision or timestamp; never block the socket handler on network I/O.
7. In `bar/model.rs`, add `emoji_open` and `emoji_close_pending` to the bar UI state and parse them in the same snapshot handlers that parse `launcher_open` and `launcher_close_pending`. Add tests for partial updates and defaults.
8. Tests:
   - Open, toggle, close-pending, timer expiry, force-close, reopen during close-pending, and stale timer rejection.
   - Snapshot assertions for `ui_state` and `bar_ui`.
   - Launcher/emoji mutual exclusion in both directions.
   - IPC mappings for toggle/close/update and argument validation.
   - `bar/model.rs` parsing tests.

**Verify after permission:** `cargo test --manifest-path sharkshelld/Cargo.toml ui_state ipc bar::model`.

---

## Task 3: Implement emoji picker state, layout math, and input

**Files:**
- Create `sharkshelld/src/bar/emoji/mod.rs`
- Create `sharkshelld/src/bar/emoji/state.rs`
- Modify `sharkshelld/src/bar/mod.rs` to declare `mod emoji;`
- Tests in `state.rs` and `emoji/mod.rs`

Use the old QML constants exactly:

```rust
pub const COLS: usize = 10;
pub const CELL: f32 = 44.0;
pub const VISIBLE_ROWS: usize = 5;
pub const CARD_WIDTH: f32 = 460.0;
pub const CARD_MARGIN: f32 = 8.0;
pub const SECTION_GAP: f32 = 8.0;
pub const SEARCH_HEIGHT: f32 = 28.0;
pub const NAME_HEIGHT: f32 = 18.0;
pub const SEARCH_FONT_SIZE: f32 = 12.0;
pub const NAME_FONT_SIZE: f32 = 13.333;
pub const EMOJI_SIZE: f32 = 22.0;
pub const MAX_RESULTS: usize = 200;
pub const OPEN_ANIM_MS: u64 = 220;
pub const CLOSE_PENDING_MS: u64 = 240;
pub const GRID_ANIM_MS: u64 = 70;
pub const HIGHLIGHT_ANIM_MS: u64 = 160;
```

1. Implement `EmojiState`:
   - `entries: Vec<EmojiEntry>`
   - `query: String`
   - `results: Vec<usize>`
   - `selected: usize`
   - `hover: Option<usize>`
   - `scroll: f32`
   - grid-height and selection-highlight animation state.
2. Initialization/open behavior:
   - On fresh open, clear query, selected index, hover, scroll, and animations.
   - Query edits recompute `results = emoji::search_indices(&entries, &query, MAX_RESULTS)` and reset `selected = 0`, `hover = None`, and scroll to 0.
   - When entries reload, recompute results using the current query and clamp selected/hover/scroll to the new list.
3. Implement layout math independent of font metrics:
   - `grid_height(count) = 0` when count is 0, otherwise `min(ceil(count / 10), 5) * 44`.
   - `card_height(count) = 16 + 28 + (if count == 0 { 0 } else { 8 + grid_height + 8 + 18 })`.
   - Card width is snapped to device scale, centered in the logical output rect.
   - Search rect is card inset by 8 px, height 28.
   - Grid starts 8 px below search and spans card inner width; cell rects are 44 x 44, 10 per row, clipped to visible rows.
   - Name rect is 18 px high, 8 px below the visible grid.
   - Visible cell indices are derived from `scroll`, and hit testing returns `OutsideCard`, `InsideCard`, `Search`, or `Cell(index)`.
4. Input handling:
   - Escape requests close.
   - Enter/KP Enter picks the selected emoji.
   - Left/right move selection by one, clamped `0..results.len()`.
   - Up/down move selection by 10, clamped to the result range.
   - Printable UTF-8 appends to query; Backspace removes one UTF-8 character; Delete removes the next character.
   - Keep query editing UTF-8 safe; rejecting control characters matches the launcher behavior.
   - Mouse hover updates `hover`; clicking a cell picks it; clicking outside the card requests close; clicking inside the card other than a cell does nothing.
   - Mouse wheel changes scroll by notches, clamped to `max_scroll = max(0, grid_height - visible_grid_height)`.
   - Changing selection auto-scrolls the selected row into view using the old QML rule: row top enters view; row bottom enters view; clamp to `max_scroll`.
5. Implement runtime animation helpers:
   - `EmojiRuntime` owns `EmojiState`, card progress, close state, data revision, and active animations.
   - Card open/close progress uses OutCubic over 220 ms; initial card is 0 until the surface is configured and ready.
   - Grid height animates over 70 ms OutCubic.
   - Selection highlight interpolates between old and new selected cell rects over 160 ms.
   - `tick(now)` returns redraw/deadline information and never schedules a deadline when closed and idle.
6. Tests:
   - Card height for 0, 1, 10, 11, 50, and 51+ results.
   - Layout rects at 1x and 2x scale, including centered card and cell hit bounds.
   - All keyboard movements and clamps, UTF-8 backspace/delete, empty results.
   - Scroll clamping and selected-row auto-scroll for grid rows.
   - Hit testing outside, search, card padding, and cells before/after scroll.
   - Animation deadlines and completion for open, close, list resize, and highlight.

**Verify after permission:** `cargo test --manifest-path sharkshelld/Cargo.toml bar::emoji`.

---

## Task 4: Rasterize color emoji glyphs

**Files:**
- Create `sharkshelld/src/bar/emoji/glyphs.rs`
- Modify `sharkshelld/Cargo.toml` to add direct `ttf-parser` and `rustybuzz` dependencies
- Update `sharkshelld/Cargo.lock`
- Tests in `glyphs.rs`

1. Implement `EmojiGlyphs::new()`:
   - Load font path from `SHARKSHELL_EMOJI_FONT` when set and readable.
   - Otherwise run `fc-match -f %{file} "Noto Color Emoji"` and use the result when it exists.
   - Store font bytes and a cache keyed by `(emoji_string, pixel_size)`; cap cache size at 512 entries and clear when full.
   - On missing/invalid font, remain usable and return `None` for glyph lookups.
2. Implement `pixmap(&mut self, emoji: &str, px: u32) -> Option<Rc<Pixmap>>`:
   - Shape the complete emoji string with `rustybuzz` so ZWJ sequences, flags, skin tones, and keycaps map to the correct glyph.
   - Obtain the glyph ID from the shaped buffer.
   - Use `ttf_parser::Face::glyph_raster_image(glyph_id, px as u16)` to fetch the embedded bitmap/PNG strike.
   - Decode PNG data with `image::load_from_memory`, resize to fit `px` x `px` preserving aspect ratio, and convert RGBA into a `tiny_skia::Pixmap`.
   - Return `None` for unsupported raster formats or decode failures; never panic on malformed font data.
3. Do not draw emoji using the normal text font fallback, because the text font does not contain color emoji glyphs. If no color glyph is available, skip drawing that cell rather than rendering tofu.
4. Wire rendering through existing `Painter::draw_pixmap_centered`; no shader changes are required.
5. Tests:
   - Invalid/empty font bytes leave the glyph cache disabled and return `None`.
   - A synthetic PNG decode/resize helper preserves aspect ratio and produces the requested bounding size.
   - Cache reuse returns the same pixmap for the same `(emoji, px)` and invalidates when size changes.
   - A font-dependent test may run only when `SHARKSHELL_EMOJI_FONT` or `fc-match` resolves a font, and must skip cleanly otherwise.

**Verify after permission:** `cargo test --manifest-path sharkshelld/Cargo.toml bar::emoji::glyphs`.

---

## Task 5: Render the picker card and return hit-test layout

**Files:**
- Create `sharkshelld/src/bar/emoji/render.rs`
- Modify `sharkshelld/src/bar/emoji/mod.rs` to expose `render`
- Tests in `render.rs`

Use the old QML visual behavior:

1. Implement `EmojiLayout` containing:
   - card rect, search rect, search text rect, grid rect, name rect
   - visible cell rects with result indices
   - selected index, hover index, and card animation progress.
2. Implement `draw_emoji(state, theme, fonts, icons, glyphs, width, height, scale, now, progress, focused, reuse) -> (Pixmap, EmojiLayout)`.
3. Draw the fullscreen transparent surface, card centered at the logical output center:
   - Card width 460 logical px, height from Task 3, snapped to scale.
   - Fill `surface_container_low` with `theme.surface_alpha()`, border `theme.primary` at `1 / scale` hairline, radius `theme.shape_extra_large()`.
   - During open/close scale the card and its contents around the center using the 220 ms OutCubic progress; opacity matches QML behavior.
   - Apply card clipping with physical-pixel rectangles (`coord * scale`) to avoid the previous launcher clip bug.
4. Draw search:
   - 28 px rounded field with opaque `surface_container_highest` (matching QML, which does not wrap this color in `M3.overlay`), full radius, `primary` border when focused else `outline`.
   - 16 px search icon, 12 px placeholder `Search`, 12 px input text, clipped text area, caret, horizontal scroll to keep the caret visible when the query is wider than the field.
5. Draw results grid:
   - Grid height from Task 3 with 70 ms animation.
   - Selected cell background `secondary_container`, radius `shape_medium`.
   - Highlight rect interpolates between old/new cells over 160 ms.
   - Hover-only cell background `on_surface` at 0.08 alpha.
   - Draw emoji pixmap centered in each 44 px cell at 22 logical px, scaled 1.12 when selected or hovered.
   - Clip grid to its logical rect converted to physical pixels; use the selection highlight only inside the visible grid.
6. Draw the selected emoji name below the grid at 13.333 px, `on_surface`, elided to card inner width, only when results are non-empty.
7. Implement `emoji_blur(theme_transparent, locked, progress, layout, card_radius) -> Option<EmojiBlur>` matching the old blur tracker: scaled rounded card rect, inset by 1 px, radius `max(0, card_radius - 1)`, disabled when locked/not transparent/progress is zero.
8. Keep drawing safe for zero-sized pixmaps, missing glyphs, empty results, and scale changes. Tests:
   - Layout dimensions and rects match QML metrics for 0/1/10/50 results.
   - Card height collapses to 44 for empty results.
   - Selection highlight moves and clips inside the grid.
   - Scale 1 and 2 clip regions cover the full search field and grid row without cutting content.
   - Rendering with missing emoji glyphs and no icon/font data does not panic.
   - Blur rect is absent for non-transparent/locked/zero progress and matches rounded scaled rect otherwise.

**Verify after permission:** `cargo test --manifest-path sharkshelld/Cargo.toml bar::emoji::render`.

---

## Task 6: Integrate the picker surface into the Wayland bar

**Files:**
- Modify `sharkshelld/src/bar/mod.rs`
- Modify `sharkshelld/src/bar/emoji/mod.rs`
- Modify `sharkshelld/src/bar/model.rs` if an additional UI field is needed
- Tests in `sharkshelld/src/bar/mod.rs` and `emoji/mod.rs`

1. Add `EmojiSurface` beside `LauncherSurface`:
   - `output`, layer surface, background effect, blur state, slot pool, buffers/dirty rects, width/height, scale state, configured flag.
   - `layout`, `card_cache`, pointer position, hover hit, keyboard focus flag, applied input region.
   - `EmojiRuntime`, `EmojiGlyphs`, and data revision.
2. Add fields to `App`: `emoji: emoji::EmojiRuntime`, `emoji_surface: Option<EmojiSurface>`, `emoji_glyphs: emoji::glyphs::EmojiGlyphs`, and `pending.emoji`.
3. Create the surface with:
   - output from `pick_settings_output(None)`
   - layer `Overlay`, namespace `"quickshell-modal"` to match the old picker/niri rules
   - anchors on all edges, exclusive keyboard interactivity, exclusive zone `-1`, size 0 x 0
   - existing `ScaleState`, viewporter/fractional scale, SHM pool, and background-effect setup.
4. Implement lifecycle functions modeled on the launcher:
   - `sync_emoji(qh)` creates a surface when daemon state has open/pending, closes other native popup surfaces when opening, forces close when locked, and destroys immediately when neither open nor pending.
   - `finish_close_emoji`, `force_close_emoji_for_panel`, `emoji_input_open`, `emoji_keyboard_active`.
   - On open, initialize the runtime fresh; on first configured frame start the 220 ms entry animation.
   - On close-pending, animate card progress to 0 while keeping the surface until daemon pending clears; force close destroys immediately.
5. Implement `redraw_emoji`:
   - Acquire SHM buffer at full physical surface size.
   - Draw via `draw_emoji`, update blur only when transparent/unlocked/progress > 0, and copy/blit the pixmap into SHM.
   - Apply viewport destination or buffer scale, update input region to full logical surface, compute card damage, attach, damage, and commit.
   - Use `pending.emoji` from daemon/theme/data changes and animation deadlines.
6. Implement `tick_emoji(qh, now)`:
   - Call `sync_emoji` when state requires it.
   - Advance runtime animations and redraw when active.
   - Return the earliest animation deadline and add it to the main loop's next-deadline calculation.
   - Ensure a surface with no active animation and no pending state schedules no timer.
7. Integrate events:
   - In `handle_event`, detect old/new `emoji_open` and `emoji_close_pending` from `bar_ui`/`ui_state`; call `sync_emoji`; force close on lock transition and when `state.locked`.
   - On theme change, mark `pending.emoji`; on `emoji_data` message, reload entries and mark redraw.
   - In the main tick loop, call `tick_emoji` and merge its animating/deadline flags.
   - On output removal remove the emoji surface if it targets that output, clear runtime/focus, and recreate from daemon state if still open.
   - In `LayerShellHandler::closed`, if the closed layer is the emoji surface, finish it and send `ui.emoji.forceClose`.
   - Add pointer routing for emoji surface before normal bar/tray routing: Enter/Motion hover and cursor, Leave clears hover, Press selects cell/search/outside, Release updates hover, Axis scrolls grid.
   - Add keyboard routing after lock input handling and before launcher routing for emoji active surfaces; handle repeat and release safely.
   - Implement key outcomes: Escape sends `ui.emoji.close`; Enter/click sends a pick action; text edits redraw locally.
8. Ensure only one exclusive overlay is active: opening emoji closes clock/control/settings/power/tray/toast surfaces and requests QML clipboard close through the daemon snapshot; opening launcher already closes native panels and must also close emoji via daemon state.
9. Tests:
   - Scale/fractional-scale sizing and blur shape calculations where pure.
   - Surface state transitions for open, close-pending, force close, reopen, and lock.
   - Pointer hit routing conversions for logical coordinates.
   - Blur disabled when locked/non-transparent and enabled when transparent open.
   - `cargo test` must compile all feature modules after `bar/mod.rs` wiring.

**Verify after permission:** `cargo test --manifest-path sharkshelld/Cargo.toml bar` and `cargo check --manifest-path sharkshelld/Cargo.toml`.

---

## Task 7: Copy and paste selected emoji, and reload updated data

**Files:**
- Modify `sharkshelld/src/bar/emoji/mod.rs`
- Modify `sharkshelld/src/bar/mod.rs`
- Modify `sharkshelld/src/main.rs` if not already wired for `emoji.update`
- Tests in `bar/emoji/mod.rs`, `bar/mod.rs`, and `emoji.rs`

1. Add a pick outcome containing the selected emoji string. On pick:
   - Immediately force-close the picker surface locally and send `ui.emoji.forceClose` to daemon.
   - Spawn a worker thread; no shell interpolation:
     1. Wait about 100 ms for the overlay to disappear and focus to return.
     2. Spawn `wl-copy` with piped stdin, write the emoji bytes, close stdin, and wait.
     3. Wait about 150 ms.
     4. Spawn `wtype -M ctrl v -m ctrl`.
   - Log spawn failures to stderr but never block the Wayland event loop.
2. Ensure only one pick/paste is scheduled per pick; repeated Enter key repeat must not launch duplicate paste workers.
3. Handle the `emoji_data` daemon message in `bar/mod.rs`:
   - On `ok: true`, call `emoji::load_entries()`, replace runtime entries, recompute results for the current query, clamp selection/scroll, and redraw if the surface exists.
   - On `ok: false`, log the error and leave current entries untouched.
   - If the picker is closed, mark data stale so the next open reloads from disk.
4. Confirm `sharkshellctl emoji update`:
   - Goes through IPC mapping -> `emoji.update` -> background `emoji::update()`.
   - Writes the override file only after validation.
   - Does not require the picker to be open.
5. Tests:
   - Pick outcome is emitted once for a selected emoji; empty results do not pick.
   - Data reload preserves query when possible and clamps selection to the new result count.
   - Update failure message does not clear existing entries.
   - Verify `printf`/shell quoting is absent from the worker path; the emoji is passed as bytes to stdin.

**Verify after permission:** `cargo test --manifest-path sharkshelld/Cargo.toml bar::emoji emoji`.

---

## Task 8: Remove QML emoji picker and update remaining QML consumers

**Files:**
- Delete `config/modules/EmojiPicker.qml`
- Modify `config/shell.qml`
- Modify `config/services/Daemon.qml`

1. Search for every `emojiPicker` and `emoji` reference before editing. Do not remove `config/emojis.json` or the `emojipicker` launcher symlink.
2. In `config/services/Daemon.qml`:
   - Add `property bool emojiOpen: false` beside `launcherOpen`.
   - Read `msg.emoji_open` from the same `ui_state` and `bar_ui` message handlers that read `launcher_open`.
3. In `config/shell.qml`:
   - Change `barShown` to use `Daemon.emojiOpen` instead of `emojiPicker.open`.
   - Remove `emojiPicker` from the `onLauncherOpenChanged` close calls; keep closing clipboard there.
   - Remove the `target === "emoji"` IPC branch; daemon now handles these actions.
   - Remove the `Connections { target: emojiPicker ... }` block and the `EmojiPicker` object.
   - Remove `emojiPicker.open || emojiPicker.closePending` from `backdropLoader.active`; the native surface owns its own backdrop click.
   - Replace backdrop click `emojiPicker.requestClose()` with `Daemon.send({ op: "ui.emoji.close" })`.
   - In `Clipboard.onOpenChanged`, replace `emojiPicker.requestClose()` with `Daemon.send({ op: "ui.emoji.forceClose" })`.
   - In `ColorPicker.onPreparing`, replace `emojiPicker.forceClose()` with `Daemon.send({ op: "ui.emoji.forceClose" })`.
   - Add a daemon connection for `emojiOpen` changes: when native emoji opens, request-close the QML clipboard picker (`clipboard.requestClose()`), preserving old mutual exclusion.
   - Keep wallpaper/avatar/color-picker/launcher behavior intact.
4. Delete `config/modules/EmojiPicker.qml`.
5. Run static searches and confirm no remaining QML reference to `emojiPicker` exists under `config/`. Confirm no QML tries to send direct `emoji toggle` callbacks after IPC bridge removal; native controls own the state.
6. Keep `config/modules/Clipboard.qml` otherwise unchanged.

**Verify after permission:** `rg -n "emojiPicker|target === \"emoji\"|emoji_open" config`; build after packaging task.

---

## Task 9: Update packaging, dependencies, and final verification

**Files:**
- Modify `sharkshelld/Cargo.toml` and `sharkshelld/Cargo.lock` for Task 4 dependencies
- Modify `flake.nix` dev shell packages: add `curl` and `noto-fonts-color-emoji`
- Modify `packaging.nix` runtime wrapper
- Modify `sharkshelld.nix` only if test/font paths are needed
- Tests: full existing suite plus new tests

1. In `packaging.nix`, wrapper for `sharkshelld`:
   - Set `SHARKSHELL_EMOJI_FONT` to `${pkgs.noto-fonts-color-emoji}/share/fonts/noto/NotoColorEmoji.ttf`.
   - Add `${pkgs.curl}/bin` to `PATH` for the update action.
   - Do not remove `qsConfig`, `config/emojis.json`, `emojipicker` symlink, or existing font/icon environment variables.
2. Add `curl` and `noto-fonts-color-emoji` to the devShell so development matches runtime dependencies.
3. If the font-dependent glyph test needs a deterministic font in checks, set `SHARKSHELL_EMOJI_FONT` in `sharkshelld.nix` `preCheck`; otherwise leave the test conditional and skip cleanly.
4. Update `Cargo.lock` after adding `ttf-parser` and `rustybuzz`; keep existing dependency versions intact.
5. Run the full verification matrix only after permission:
   - `cargo test --manifest-path sharkshelld/Cargo.toml`
   - `cargo check --manifest-path sharkshelld/Cargo.toml`
   - `nix build .#default` if Nix build permission is granted.
6. Manual verification on niri:
   - `sharkshellctl emoji toggle` opens centered 460 px card with 10-column grid, search focused, color emoji visible.
   - Query matching: substring, initials, subsequence, case-insensitive, clear query restores first results.
   - Keyboard: arrows, Enter picks, Escape closes, Backspace/Delete/UTF-8 search edits, scrolling follows selection.
   - Mouse: hover cell highlight, click cell picks, wheel scrolls, click outside closes, clicking card padding does nothing.
   - Picking copies emoji and pastes into a focused text field after the overlay closes; emoji sequences render and paste correctly.
   - Open/close animation timing; reopen during close-pending; force close; lock screen closes picker.
   - Mutually exclusive with launcher, clipboard, and other native overlays; backdrop close and bar visibility work.
   - Toggle transparency: blur follows scaled rounded card; no blur when opaque/locked.
   - `sharkshellctl emoji update` updates the override data file, reloads open picker, and keeps old data on failure.
   - Multiple outputs, scale factor 1/2/fractional, output removal, and re-open after output changes.
