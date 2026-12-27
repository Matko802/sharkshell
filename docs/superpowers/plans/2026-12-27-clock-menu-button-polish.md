# Clock Menu Button Polish Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give the native Rust clock menu animated button feedback, a correct Do Not Disturb icon, a working outlined Stay Awake icon, and immediate toggle response.

**Architecture:** Extend the existing `clock_menu.rs` state with the same clipped ripple mechanism used by `settings_menu.rs`, apply it at each button draw site, add the outlined Material font beside the filled font in `icons.rs`/`draw.rs`, and optimistically update toggle state before sending the daemon command.

**Tech Stack:** Rust, tiny-skia, fontdue, serde_json, Nix packaging.

**Spec:** `docs/superpowers/specs/2026-12-27-clock-menu-button-polish-design.md`

## Constraints

- No code comments.
- No new GPU shader command kinds.
- Do not change the settings menu.
- Package `material-icons-outlined.otf` in `sharkshelld.nix`.

## Review Focus

- Clicking Stay Awake or DND updates immediately before daemon confirmation and stays in sync after the daemon snapshot.
- Ripples stay clipped inside circular, pill, and segmented button bounds.
- Rapid clicks and releases without a matching pointer-up expire ripples without leaking animation state.
- Missing outlined font falls back to the bundled OTF and still renders `coffee-off`.
- DND active state matches quick settings colours and uses `do-not-disturb-on` both on and off.

---

### Task 1: Outlined Material Icons and DND Mapping

**Files:** `sharkshelld/src/bar/icons.rs`, `sharkshelld/src/bar/draw.rs`, `sharkshelld.nix`

- [ ] Add bundled outlined font loading, glyph cache slot for outlined glyphs, `material_icon_outlined` helper, and `"do-not-disturb-on" => 0xE644` mapping.
- [ ] Route `draw_material_icon` through the outlined glyph slot for outlined names.
- [ ] Copy `material-icons-outlined.otf` into the packaged `appSrc` fonts directory.
- [ ] Add tests for DND codepoint, outlined classification, and outlined coffee glyph rasterization; run cargo tests.

### Task 2: Optimistic Toggles

**Files:** `sharkshelld/src/bar/clock_menu.rs`, `sharkshelld/src/bar/mod.rs`

- [ ] Change `handle_pointer_release`/`activate_hit` to take `&mut DaemonState`; flip DND and Stay Awake locally and send the new value.
- [ ] Update the clock pointer release call in `mod.rs` to pass `&mut self.state`.
- [ ] Add tests that activating DND and Stay Awake flips local state immediately; run cargo tests.

### Task 3: Clock Menu Ripples and Hover Animations

**Files:** `sharkshelld/src/bar/clock_menu.rs`

- [ ] Add `RippleAnim`, `ripple_end_radius`, `start_ripple`, `ripple`, hit-to-key mapping, and include active ripples in `animating`; clear ripples on open/close.
- [ ] Start ripples on pointer press for top buttons, tabs, calendar controls, Clear All, and media transport buttons.
- [ ] Draw ripples and animated hover fades on all clock menu buttons; make top toggles use the primary/on-primary active look and DND always use `do-not-disturb-on`.
- [ ] Add ripple lifecycle and hit-key tests; run cargo tests.
