# Rust Clock Menu Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Finish the native Rust clock menu port and remove the duplicate QML clock overlay.

**Architecture:** Add targeted `Painter` primitives and icon mappings, implement a self-contained `clock_menu.rs` model/draw/input module, then wire a `ClockSurface` and backdrop into `mod.rs` using the existing settings surface lifecycle and visualizer runtime.

**Tech Stack:** Rust 2024, tiny-skia, smithay-client-toolkit Wayland layer shell, serde_json IPC, existing GPU scene commands.

**Spec:** `docs/superpowers/specs/2026-12-27-clock-menu-rust-design.md`

## Global Constraints

- No comments in code.
- Preserve `sharkshelld/src/bar/model.rs`, `sharkshelld/src/bar/settings_menu.rs`, and `sharkshelld/src/cover.rs` WIP.
- No new GPU command kinds.
- Compile with the verified nix environment command after each task.

## Review Focus

- Missing icon glyph names should fall back to themed icons or render nothing without panicking.
- Notification/media payloads can be empty, missing fields, or larger than the card.
- Media artwork URLs can fail to decode or be absent.
- Pointer and keyboard events for closed/hidden surfaces must not mutate state or panic.
- Visualizer frames arriving when the media tab is not visible must not corrupt history or redraw stale surfaces.

---

### Task 1: Painter helpers and icons

**Files:**
- Modify: `sharkshelld/src/bar/draw.rs`
- Modify: `sharkshelld/src/bar/icons.rs`

**Interfaces:**
- Produces: `Painter::stroke_arc`, `Painter::draw_pixmap_rect`, `Painter::draw_pixmap_rect_clipped`, `Painter::draw_pixmap_rotated`, `Painter::draw_text_wrapped`, `Painter::draw_text_elided_wrapped`.
- Produces icon names: `notifications-disabled`, `coffee`, `coffee-off`, `clear_all`, `expand_more`, `brand-speedtest`, `database`, `player-skip-back`, `player-skip-forward`, `player-play`, `chevron-left`.

- [ ] Add helpers in `draw.rs` using existing commands.
- [ ] Add material codepoints in `icons.rs`.
- [ ] Run `cargo check`.
- [ ] Commit task files only.

### Task 2: Clock menu module

**Files:**
- Create: `sharkshelld/src/bar/clock_menu.rs`
- Modify: `sharkshelld/src/bar/mod.rs` (module declaration only in this task)

**Interfaces:**
- Produces: `ClockLayout`, `ClockHit`, `ClockOutcome`, `ClockMenuState`, `ClockHub`, `draw_clock_menu`.
- `ClockHub` owns state, grouping, animation timers, and turns hits/keys into daemon operations.

- [ ] Implement data/grouping/layout state and hit testing.
- [ ] Implement calendar, notifications, system, media, and top-right drawing.
- [ ] Implement pointer/key/wheel/swipe/scrub/repeat behavior.
- [ ] Run `cargo check`.
- [ ] Commit task files only.

### Task 3: Surface integration

**Files:**
- Modify: `sharkshelld/src/bar/mod.rs`

**Interfaces:**
- Consumes: Task 2 `ClockHub`/`draw_clock_menu`.
- Produces: `open_clock_menu`, `finish_close_clock_menu`, `close_clock_menu`, `redraw_clock`, `redraw_clock_backdrop`, pointer/key handlers, visualizer clock history.

- [ ] Add `ClockSurface` and `ClockBackdrop` fields and lifecycle.
- [ ] Handle `ui_state`/`bar_ui` open, close, tab updates, and daemon outcomes.
- [ ] Wire pointer, keyboard, wheel, repeat, tick, configure, closed, blur, and damage.
- [ ] Feed visualizer frames to media tab and redraw clock.
- [ ] Run `cargo check`.
- [ ] Commit task files only.

### Task 4: Remove QML clock overlay

**Files:**
- Modify: `config/modules/MenuBox.qml`
- Modify: `config/shell.qml` only if needed for the native menu.

- [ ] Remove ClockMenu rendering and clock-only layer focus/mask/blur duplication.
- [ ] Check QML references with targeted grep.
- [ ] Run final `cargo check` and `git diff --check`.
- [ ] Commit task files only.
